//! Client ACP (Agent Client Protocol, JSON-RPC) pour parler au vrai goose.
//!
//! Par défaut le moteur goose est **embarqué** dans geezer : le serveur ACP de
//! goose tourne dans notre processus (runtime tokio) et on lui parle via une
//! paire de sockets Unix avec le même JSON-RPC que `goose acp`.
//! `GEEZER_EXTERNAL_GOOSE=1` force l'ancien mode sous-processus `goose acp`.
//!
//! Messages échangés :
//!   → initialize, session/new, session/prompt, session/cancel
//!   ← session/update (agent_message_chunk, agent_thought_chunk, tool_call,
//!     tool_call_update, usage_update, available_commands_update, session_info_update)
//!   ← session/request_permission (requête serveur → on répond optionId)
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use std::thread;

use serde_json::{Value, json};

/// Version du moteur goose embarqué (doit correspondre au tag dans Cargo.toml).
pub const GOOSE_VERSION: &str = "1.64.0";

#[derive(Clone, Default)]
pub struct ConfigState {
    pub mode_current: String,
    pub modes: Vec<String>,
    pub provider_current: String,
    pub provider_options: Vec<(String, String)>,
    pub model_current: String,
    pub model_options: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct SessionEntry {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub updated: String,
    pub messages: u64,
}

#[derive(Clone)]
pub struct SessionInfo {
    pub session_id: String,
    pub model: String,
    pub provider: String,
    pub mode: String,
}

pub enum AcpEvent {
    Ready(SessionInfo),
    Thought(String),
    Text(String),
    ToolCall {
        id: String,
        title: String,
        ext: String,
        tool: String,
        command: Option<String>,
        /// present pour les outils `write` / `edit` (modification de fichier)
        file: Option<FileChange>,
    },
    ToolUpdate {
        id: String,
        status: String,
        output: Vec<String>,
        live: Vec<String>,
        /// id de session du sous-agent, fourni par goose sur la réponse `delegate`
        subagent: Option<String>,
    },
    /// Notification de statut goose (custom notification) : « Running subagent … »,
    /// « Subagent … completed », etc. Toujours transmise, même si la session
    /// émettrice n'est pas celle qui est affichée.
    Notice {
        session: String,
        text: String,
    },
    Usage {
        used: u64,
        size: u64,
        cost: Option<f64>,
    },
    Title(String),
    Commands(Vec<(String, String)>),
    PromptDone {
        stop_reason: String,
        input: u64,
        output: u64,
    },
    Permission {
        id: Value,
        title: String,
        tool_call_id: String,
        /// commande / arguments complets si fournis par goose
        command: Option<String>,
        /// (optionId, name, kind)
        options: Vec<(String, String, String)>,
        /// session qui demande la permission (la session parente pour un sous-agent)
        session: String,
    },
    Error(String),
    UserText(String),
    Config(ConfigState),
    Sessions(Vec<SessionEntry>),
    SessionDeleted(String),
    ReplayDone,
}

pub enum AcpCmd {
    Prompt(String),
    Permission { id: Value, option_id: String },
    Cancel,
    /// Annule une session précise (utilisé pour arrêter le tour parent d'un sous-agent).
    CancelSession(String),
    NewSession,
    ListSessions,
    LoadSession { session_id: String, cwd: String },
    SetMode(String),
    SetConfig { config_id: String, value: String },
    DeleteSession(String),
}

/// Lit provider + modèle depuis ~/.config/goose/config.yaml (fallback).
fn read_goose_config() -> (String, String) {
    let mut provider = "unknown".to_string();
    let mut model = "unknown".to_string();
    if let Ok(home) = std::env::var("HOME") {
        if let Ok(text) = std::fs::read_to_string(format!("{home}/.config/goose/config.yaml")) {
            for line in text.lines() {
                let t = line.trim();
                if let Some(v) = t.strip_prefix("active_provider:") {
                    provider = v.trim().trim_matches('"').to_string();
                } else if model == "unknown" && t.starts_with("model:") {
                    if let Some(v) = t.strip_prefix("model:") {
                        model = v.trim().trim_matches('"').to_string();
                    }
                }
            }
        }
    }
    (provider, model)
}

fn write_json(stdin: &mut impl Write, v: &Value) {
    if let Ok(path) = std::env::var("GEEZER_ACP_TRACE") {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let line = v.to_string();
            let _ = writeln!(f, "C> {}", &line[..line.len().min(400)]);
        }
    }
    let _ = writeln!(stdin, "{v}");
    let _ = stdin.flush();
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// Modification de fichier produite par les outils `write` / `edit` du
/// developer : goose envoie `path` + `content` (write) ou `path` +
/// `before`/`after` (edit) dans `rawInput`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    /// bloc remplacé (`edit`) ; vide pour `write`
    pub before: String,
    /// nouveau contenu (`write`) ou bloc de remplacement (`edit`)
    pub after: String,
    /// true = écriture complète du fichier (`write`), false = édition ciblée
    pub write: bool,
}

pub fn file_change_from_tool(tool: &str, raw: &Value) -> Option<FileChange> {
    let obj = raw.as_object()?;
    let base = tool.rsplit("__").next().unwrap_or(tool);
    let path = obj.get("path")?.as_str()?.to_string();
    match base {
        "write" => {
            let content = obj.get("content")?.as_str()?.to_string();
            Some(FileChange {
                path,
                before: String::new(),
                after: content,
                write: true,
            })
        }
        "edit" => {
            let before = obj.get("before")?.as_str()?.to_string();
            let after = obj.get("after")?.as_str()?.to_string();
            Some(FileChange {
                path,
                before,
                after,
                write: false,
            })
        }
        _ => None,
    }
}

/// Transforme le `rawInput` d'un tool_call en texte lisible pour le transcript :
/// - `{"command": "..."}` → la commande seule
/// - `{"summary": "..."}` (final_output des sous-agents) → le résumé, sans JSON
/// - autre objet → `clé: valeur` par ligne, chaînes déballées
/// - vide / nul → `None`
fn pretty_raw_input(raw: &Value) -> Option<String> {
    match raw {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::String(s) => Some(s.clone()),
        Value::Object(map) if map.is_empty() => None,
        Value::Object(map) => {
            if let Some(c) = map.get("command").and_then(|v| v.as_str()) {
                return Some(c.to_string());
            }
            if map.len() == 1 {
                if let Some(s) = map.get("summary").and_then(|v| v.as_str()) {
                    return Some(s.to_string());
                }
            }
            let mut lines = Vec::new();
            for (k, v) in map {
                let val = match v {
                    Value::Null => continue,
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                lines.push(format!("{k}: {val}"));
            }
            if lines.is_empty() {
                None
            } else {
                Some(lines.join("\n"))
            }
        }
        other => Some(other.to_string()),
    }
}

fn parse_update(update: &Value, ev_tx: &Sender<AcpEvent>) {
    let kind = s(update, "sessionUpdate");
    match kind.as_str() {
        "user_message_chunk" => {
            if let Some(text) = update
                .get("content")
                .and_then(|c| c.get("text"))
                .and_then(|t| t.as_str())
            {
                let _ = ev_tx.send(AcpEvent::UserText(text.to_string()));
            }
        }
        "config_option_update" => {
            let _ = ev_tx.send(AcpEvent::Config(parse_config(update)));
        }
        "agent_message_chunk" => {
            if let Some(text) = update
                .get("content")
                .and_then(|c| c.get("text"))
                .and_then(|t| t.as_str())
            {
                let _ = ev_tx.send(AcpEvent::Text(text.to_string()));
            }
        }
        "agent_thought_chunk" => {
            if let Some(text) = update
                .get("content")
                .and_then(|c| c.get("text"))
                .and_then(|t| t.as_str())
            {
                let _ = ev_tx.send(AcpEvent::Thought(text.to_string()));
            }
        }
        "tool_call" => {
            let id = s(update, "toolCallId");
            let title = s(update, "title");
            let goose = update.pointer("/_meta/goose/toolCall");
            let ext = goose
                .and_then(|g| g.get("extensionName"))
                .and_then(|x| x.as_str())
                .unwrap_or("tool")
                .to_string();
            let tool = goose
                .and_then(|g| g.get("toolName"))
                .and_then(|x| x.as_str())
                .unwrap_or("call")
                .to_string();
            let raw_input = update.get("rawInput").unwrap_or(&Value::Null);
            let command = pretty_raw_input(raw_input);
            let file = file_change_from_tool(&tool, raw_input);
            let _ = ev_tx.send(AcpEvent::ToolCall {
                id,
                title,
                ext,
                tool,
                command,
                file,
            });
        }
        "tool_call_update" => {
            let id = s(update, "toolCallId");
            let status = s(update, "status");
            // sortie finale : content[].content.text
            let mut output: Vec<String> = Vec::new();
            if let Some(arr) = update.get("content").and_then(|c| c.as_array()) {
                for item in arr {
                    if let Some(text) = item
                        .pointer("/content/text")
                        .and_then(|t| t.as_str())
                    {
                        for line in text.lines() {
                            if !line.trim().is_empty() {
                                output.push(line.to_string());
                            }
                        }
                    }
                }
            }
            if output.is_empty() {
                if let Some(stderr) = update
                    .pointer("/rawOutput/stderr")
                    .and_then(|t| t.as_str())
                {
                    for line in stderr.lines() {
                        if !line.trim().is_empty() {
                            output.push(line.to_string());
                        }
                    }
                }
            }
            // live_output : _meta.toolNotification.params.chunks[].output
            let mut live: Vec<String> = Vec::new();
            if let Some(chunks) = update
                .pointer("/_meta/toolNotification/params/chunks")
                .and_then(|c| c.as_array())
            {
                for ch in chunks {
                    if let Some(out) = ch.get("output").and_then(|o| o.as_str()) {
                        for line in out.lines() {
                            if !line.trim().is_empty() {
                                live.push(line.to_string());
                            }
                        }
                    }
                }
            }
            let subagent = update
                .pointer("/_meta/goose/subagentSessionId")
                .and_then(|x| x.as_str())
                .filter(|x| !x.is_empty())
                .map(|x| x.to_string());
            let _ = ev_tx.send(AcpEvent::ToolUpdate {
                id,
                status,
                output,
                live,
                subagent,
            });
        }
        "status_message" => {
            if let Some(text) = update
                .pointer("/status/message")
                .and_then(|x| x.as_str())
            {
                let _ = ev_tx.send(AcpEvent::Notice {
                    session: String::new(),
                    text: text.to_string(),
                });
            }
        }
        "usage_update" => {
            let used = update.get("used").and_then(|x| x.as_u64()).unwrap_or(0);
            let size = update.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
            let cost = update
                .pointer("/cost/amount")
                .and_then(|x| x.as_f64());
            let _ = ev_tx.send(AcpEvent::Usage { used, size, cost });
        }
        "session_info_update" => {
            if let Some(title) = update.get("title").and_then(|x| x.as_str()) {
                if !title.is_empty() {
                    let _ = ev_tx.send(AcpEvent::Title(title.to_string()));
                }
            }
        }
        "available_commands_update" => {
            let mut cmds = Vec::new();
            if let Some(arr) = update.get("availableCommands").and_then(|c| c.as_array()) {
                for c in arr {
                    let name = s(c, "name");
                    let desc = s(c, "description");
                    if !name.is_empty() {
                        cmds.push((name, desc));
                    }
                }
            }
            let _ = ev_tx.send(AcpEvent::Commands(cmds));
        }
        _ => {}
    }
}

fn parse_session_new(result: &Value) -> SessionInfo {
    let session_id = s(result, "sessionId");
    let mode = result
        .pointer("/modes/currentModeId")
        .and_then(|x| x.as_str())
        .unwrap_or("auto")
        .to_string();
    let (mut provider, mut model) = read_goose_config();
    if let Some(opts) = result.get("configOptions").and_then(|c| c.as_array()) {
        for o in opts {
            let id = s(o, "id");
            let val = o
                .get("currentValue")
                .and_then(|v| v.as_str())
                .map(|x| x.to_string());
            match (id.as_str(), val) {
                ("provider", Some(v)) => provider = v,
                ("model", Some(v)) => model = v,
                _ => {}
            }
        }
    }
    SessionInfo {
        session_id,
        model,
        provider,
        mode,
    }
}

fn parse_config(v: &Value) -> ConfigState {
    let mut cfg = ConfigState::default();
    if let Some(modes) = v.get("modes") {
        if let Some(cur) = modes.get("currentModeId").and_then(|x| x.as_str()) {
            cfg.mode_current = cur.to_string();
        }
        if let Some(arr) = modes.get("availableModes").and_then(|x| x.as_array()) {
            for m in arr {
                let id = s(m, "id");
                if !id.is_empty() {
                    cfg.modes.push(id);
                }
            }
        }
    }
    if let Some(opts) = v.get("configOptions").and_then(|x| x.as_array()) {
        for o in opts {
            let id = s(o, "id");
            let cur = o
                .get("currentValue")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let mut options: Vec<(String, String)> = Vec::new();
            if let Some(arr) = o.get("options").and_then(|x| x.as_array()) {
                for opt in arr {
                    let value = s(opt, "value");
                    let name = {
                        let n = s(opt, "name");
                        if n.is_empty() { value.clone() } else { n }
                    };
                    if !value.is_empty() {
                        options.push((value, name));
                    }
                }
            }
            match id.as_str() {
                "provider" => {
                    cfg.provider_current = cur;
                    cfg.provider_options = options;
                }
                "model" => {
                    cfg.model_current = cur;
                    cfg.model_options = options;
                }
                _ => {}
            }
        }
    }
    cfg
}

fn parse_sessions(result: &Value) -> Vec<SessionEntry> {
    let mut out = Vec::new();
    if let Some(arr) = result.get("sessions").and_then(|x| x.as_array()) {
        for s_ in arr {
            let id = s(s_, "sessionId");
            if id.is_empty() {
                continue;
            }
            let title = {
                let t = s(s_, "title");
                if t.is_empty() { "(untitled)".to_string() } else { t }
            };
            out.push(SessionEntry {
                id,
                title,
                cwd: s(s_, "cwd"),
                updated: s(s_, "updatedAt"),
                messages: s_.pointer("/_meta/messageCount").and_then(|x| x.as_u64()).unwrap_or(0),
            });
        }
    }
    out
}

/// Vrai si le moteur goose embarqué est utilisé (défaut). `GEEZER_EXTERNAL_GOOSE=1`
/// force l'ancien mode : sous-processus `goose acp`.
pub fn embedded() -> bool {
    std::env::var("GEEZER_EXTERNAL_GOOSE").ok().as_deref() != Some("1")
}

/// Démarre le moteur goose et renvoie (commandes → moteur, événements ← moteur).
pub fn start(cwd: &str) -> (Sender<AcpCmd>, Receiver<AcpEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<AcpCmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<AcpEvent>();

    let cwd = cwd.to_string();
    thread::spawn(move || {
        if embedded() {
            run_embedded(cwd, cmd_rx, ev_tx);
        } else {
            run_external(cwd, cmd_rx, ev_tx);
        }
    });

    (cmd_tx, ev_rx)
}

/// Mode historique : lance `goose acp` en sous-processus.
fn run_external(cwd: String, cmd_rx: Receiver<AcpCmd>, ev_tx: Sender<AcpEvent>) {
    let mut child = match Command::new("goose")
        .arg("acp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = ev_tx.send(AcpEvent::Error(format!(
                "failed to launch `goose acp`: {e} (is goose in the PATH?)"
            )));
            return;
        }
    };
    let stdin = Box::new(child.stdin.take().expect("stdin")) as Box<dyn Write + Send>;
    let stdout = Box::new(child.stdout.take().expect("stdout")) as Box<dyn Read + Send>;
    protocol_loop(cwd, stdin, stdout, cmd_rx, ev_tx, Some(child));
}

/// Mode harness : le serveur ACP de goose (le même que `goose acp`) tourne
/// dans le processus de geezer, sur un runtime tokio, et on lui parle via une
/// paire de sockets Unix avec exactement le même JSON-RPC.
fn run_embedded(cwd: String, cmd_rx: Receiver<AcpCmd>, ev_tx: Sender<AcpEvent>) {
    let (client, server) = match std::os::unix::net::UnixStream::pair() {
        Ok(p) => p,
        Err(e) => {
            let _ = ev_tx.send(AcpEvent::Error(format!("internal socket: {e}")));
            return;
        }
    };
    let writer = match client.try_clone() {
        Ok(w) => w,
        Err(e) => {
            let _ = ev_tx.send(AcpEvent::Error(format!("internal socket: {e}")));
            return;
        }
    };
    spawn_embedded_goose(server, ev_tx.clone());
    let stdin = Box::new(writer) as Box<dyn Write + Send>;
    let stdout = Box::new(client) as Box<dyn Read + Send>;
    protocol_loop(cwd, stdin, stdout, cmd_rx, ev_tx, None);
}

/// Démarre le serveur ACP de goose embarqué (thread dédié + runtime tokio).
fn spawn_embedded_goose(server: std::os::unix::net::UnixStream, ev_tx: Sender<AcpEvent>) {
    let ev_tx_err = ev_tx.clone();
    let spawned = thread::Builder::new()
        .name("goose-embedded".into())
        .spawn(move || {
            use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = ev_tx.send(AcpEvent::Error(format!("goose runtime: {e}")));
                    return;
                }
            };
            rt.block_on(async move {
                if let Err(e) = server.set_nonblocking(true) {
                    let _ = ev_tx.send(AcpEvent::Error(format!("embedded goose: {e}")));
                    return;
                }
                let stream = match tokio::net::UnixStream::from_std(server) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ev_tx.send(AcpEvent::Error(format!("embedded goose: {e}")));
                        return;
                    }
                };
                let (r, w) = stream.into_split();
                let srv = goose::acp::server_factory::AcpServer::new(
                    goose::acp::server_factory::AcpServerFactoryConfig {
                        builtins: goose::acp::server::AcpBuiltinSelection::from_requested(Vec::new()),
                        config_dir: goose::config::paths::Paths::config_dir(),
                        goose_platform: goose::agents::GoosePlatform::GooseCli,
                        additional_source_roots: Vec::new(),
                        session_cwd: None,
                        enable_scheduler: true,
                    },
                );
                match srv.create_connection().await {
                    Ok(conn) => {
                        let _ = goose::acp::server::serve(conn, r.compat(), w.compat_write()).await;
                    }
                    Err(e) => {
                        let _ = ev_tx.send(AcpEvent::Error(format!("embedded goose: {e}")));
                    }
                }
            });
        });
    if let Err(e) = spawned {
        let _ = ev_tx_err.send(AcpEvent::Error(format!("embedded goose thread: {e}")));
    }
}

/// Requête en attente de réponse : méthode + session active au moment de l'envoi
/// (permet d'ignorer les réponses/notifications d'une session abandonnée).
#[derive(Default)]
struct PendingReq {
    method: String,
    sid: Option<String>,
    prev_sid: Option<String>,
}

/// Boucle du client ACP : handshake, reader (serveur → événements), writer (commandes → serveur).
fn protocol_loop(
    cwd: String,
    mut stdin: Box<dyn Write + Send>,
    stdout: Box<dyn Read + Send>,
    cmd_rx: Receiver<AcpCmd>,
    ev_tx: Sender<AcpEvent>,
    child: Option<std::process::Child>,
) {
    let session_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    // id de requête → méthode (pour router les réponses)
    let pending: Arc<Mutex<HashMap<u64, PendingReq>>> = Arc::new(Mutex::new(HashMap::new()));

    // --- reader : sortie serveur -> AcpEvent ---
    {
        let ev_tx = ev_tx.clone();
        let session_id = Arc::clone(&session_id);
        let pending = Arc::clone(&pending);
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(v) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if let Ok(path) = std::env::var("GEEZER_ACP_TRACE") {
                    use std::io::Write as _;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = writeln!(f, "S> {}", &line[..line.len().min(400)]);
                    }
                }
                if let Some(method) = v.get("method").and_then(|m| m.as_str()) {
                    match method {
                        "session/update" => {
                            // ignore les événements d'une session qu'on vient de quitter
                            let upd_sid = v
                                .pointer("/params/sessionId")
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            let active = session_id.lock().unwrap().clone().unwrap_or_default();
                            if !upd_sid.is_empty() && !active.is_empty() && upd_sid != active {
                                continue;
                            }
                            if let Some(update) = v.pointer("/params/update") {
                                parse_update(update, &ev_tx);
                            }
                        }
                        "_goose/unstable/session/update" => {
                            // notifications custom goose (statuts, notices de sous-agents…)
                            // transmises même si la session émettrice n'est pas affichée
                            let sid = v
                                .pointer("/params/sessionId")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            if let Some(update) = v.pointer("/params/update") {
                                if update
                                    .get("sessionUpdate")
                                    .and_then(|x| x.as_str())
                                    .is_some_and(|k| k == "status_message")
                                {
                                    if let Some(text) = update
                                        .pointer("/status/message")
                                        .and_then(|x| x.as_str())
                                    {
                                        let _ = ev_tx.send(AcpEvent::Notice {
                                            session: sid.clone(),
                                            text: text.to_string(),
                                        });
                                    }
                                }
                            }
                        }
                        "session/request_permission" => {
                            let req_id = v.get("id").cloned().unwrap_or(Value::Null);
                            let perm_session = v
                                .pointer("/params/sessionId")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            let title = v
                                .pointer("/params/toolCall/title")
                                .and_then(|t| t.as_str())
                                .unwrap_or("tool")
                                .to_string();
                            let tool_call_id = v
                                .pointer("/params/toolCall/toolCallId")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string();
                            let command = v
                                .pointer("/params/toolCall/rawInput")
                                .and_then(pretty_raw_input);
                            let mut options = Vec::new();
                            if let Some(arr) =
                                v.pointer("/params/options").and_then(|o| o.as_array())
                            {
                                for o in arr {
                                    options.push((s(o, "optionId"), s(o, "name"), s(o, "kind")));
                                }
                            }
                            let _ = ev_tx.send(AcpEvent::Permission {
                                id: req_id,
                                title,
                                tool_call_id,
                                command,
                                options,
                                session: perm_session,
                            });
                        }
                        _ => {}
                    }
                    continue;
                }
                // réponse à une de nos requêtes
                if let Some(id) = v.get("id") {
                    let idn = id.as_u64().unwrap_or(0);
                    let req = pending.lock().unwrap().remove(&idn).unwrap_or_default();
                    let method = req.method.clone();
                    let cur = session_id.lock().unwrap().clone();
                    // réponse tardive d'une session abandonnée (changement de session) ?
                    let stale = req.sid.is_some() && req.sid != cur;
                    if let Some(err) = v.get("error") {
                        if method == "session/load" && !stale {
                            // le chargement a échoué : on remet l'ancienne session active
                            if let Some(prev) = req.prev_sid.clone() {
                                *session_id.lock().unwrap() = Some(prev);
                            }
                            let _ = ev_tx.send(AcpEvent::Error(format!("ACP error: {err}")));
                        } else if !stale {
                            let _ = ev_tx.send(AcpEvent::Error(format!("ACP error: {err}")));
                        }
                        continue;
                    }
                    if stale {
                        continue;
                    }
                    let Some(result) = v.get("result") else { continue };
                    match method.as_str() {
                        "session/new" => {
                            let info = parse_session_new(result);
                            *session_id.lock().unwrap() = Some(info.session_id.clone());
                            let _ = ev_tx.send(AcpEvent::Ready(info));
                            let _ = ev_tx.send(AcpEvent::Config(parse_config(result)));
                        }
                        "session/load" => {
                            let _ = ev_tx.send(AcpEvent::Config(parse_config(result)));
                            let _ = ev_tx.send(AcpEvent::ReplayDone);
                        }
                        "session/list" => {
                            let _ = ev_tx.send(AcpEvent::Sessions(parse_sessions(result)));
                        }
                        "session/delete" => {
                            let _ = ev_tx.send(AcpEvent::SessionDeleted(String::new()));
                        }
                        "session/set_config_option" => {
                            let _ = ev_tx.send(AcpEvent::Config(parse_config(result)));
                        }
                        "session/prompt" => {
                            let stop = result
                                .get("stopReason")
                                .and_then(|x| x.as_str())
                                .unwrap_or("end_turn");
                            let input = result
                                .pointer("/usage/inputTokens")
                                .and_then(|x| x.as_u64())
                                .unwrap_or(0);
                            let output = result
                                .pointer("/usage/outputTokens")
                                .and_then(|x| x.as_u64())
                                .unwrap_or(0);
                            let _ = ev_tx.send(AcpEvent::PromptDone {
                                stop_reason: stop.to_string(),
                                input,
                                output,
                            });
                        }
                        _ => {
                            if result.get("sessionId").is_some() {
                                let info = parse_session_new(result);
                                *session_id.lock().unwrap() = Some(info.session_id.clone());
                                let _ = ev_tx.send(AcpEvent::Ready(info));
                                let _ = ev_tx.send(AcpEvent::Config(parse_config(result)));
                            } else if let Some(stop) =
                                result.get("stopReason").and_then(|x| x.as_str())
                            {
                                let _ = ev_tx.send(AcpEvent::PromptDone {
                                    stop_reason: stop.to_string(),
                                    input: 0,
                                    output: 0,
                                });
                            } else if let Some(errors) = result.get("errors") {
                                let _ = ev_tx.send(AcpEvent::Error(format!("ACP: {errors}")));
                            }
                        }
                    }
                    let _ = id;
                }
            }
            let _ = ev_tx.send(AcpEvent::Error("goose acp exited".to_string()));
        });
    }

    // --- handshake ---
    write_json(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "_meta": {"goose": {"customNotifications": true}}
                }
            }
        }),
    );
    write_json(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0", "id": 2, "method": "session/new",
            "params": {"cwd": cwd, "mcpServers": []}
        }),
    );

    // --- writer : AcpCmd -> serveur ---
    let mut next_id: u64 = 10;
    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            AcpCmd::Prompt(text) => {
                let sid = session_id.lock().unwrap().clone();
                let Some(sid) = sid else { continue };
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/prompt".into(),
                        sid: Some(sid.clone()),
                        prev_sid: None,
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/prompt",
                        "params": {"sessionId": sid, "prompt": [{"type": "text", "text": text}]}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::NewSession => {
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/new".into(),
                        ..Default::default()
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/new",
                        "params": {"cwd": cwd, "mcpServers": []}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::ListSessions => {
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/list".into(),
                        ..Default::default()
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({"jsonrpc": "2.0", "id": next_id, "method": "session/list", "params": {}}),
                );
                next_id += 1;
            }
            AcpCmd::LoadSession { session_id: sid_req, cwd } => {
                let prev = session_id.lock().unwrap().replace(sid_req.clone());
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/load".into(),
                        sid: Some(sid_req.clone()),
                        prev_sid: prev,
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/load",
                        "params": {"sessionId": sid_req, "cwd": cwd, "mcpServers": []}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::SetMode(mode_id) => {
                let sid = session_id.lock().unwrap().clone();
                let Some(sid) = sid else { continue };
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/set_mode".into(),
                        sid: Some(sid.clone()),
                        prev_sid: None,
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/set_mode",
                        "params": {"sessionId": sid, "modeId": mode_id}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::DeleteSession(sid_del) => {
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/delete".into(),
                        ..Default::default()
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/delete",
                        "params": {"sessionId": sid_del}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::SetConfig { config_id, value } => {
                let sid = session_id.lock().unwrap().clone();
                let Some(sid) = sid else { continue };
                pending.lock().unwrap().insert(
                    next_id,
                    PendingReq {
                        method: "session/set_config_option".into(),
                        sid: Some(sid.clone()),
                        prev_sid: None,
                    },
                );
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": next_id, "method": "session/set_config_option",
                        "params": {"sessionId": sid, "configId": config_id, "value": value}
                    }),
                );
                next_id += 1;
            }
            AcpCmd::Permission { id, option_id } => {
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "id": id,
                        "result": {"outcome": {"outcome": "selected", "optionId": option_id}}
                    }),
                );
            }
            AcpCmd::Cancel => {
                let sid = session_id.lock().unwrap().clone();
                if let Some(sid) = sid {
                    write_json(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0", "method": "session/cancel",
                            "params": {"sessionId": sid}
                        }),
                    );
                }
            }
            AcpCmd::CancelSession(sid) => {
                write_json(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0", "method": "session/cancel",
                        "params": {"sessionId": sid}
                    }),
                );
            }
        }
    }
    if let Some(mut child) = child {
        let _ = child.kill();
    }
}


// ---------------------------------------------------------------------------
// Processus enfants (shells) : tuer le shell d'un outil en cours
// ---------------------------------------------------------------------------

struct ProcInfo {
    pid: u32,
    ppid: u32,
    cmd: String,
}

fn scan_procs() -> Vec<ProcInfo> {
    use std::fs;
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else { continue };
        // format : pid (comm) state ppid ...
        let Some(rparen) = stat.rfind(')') else { continue };
        let rest = &stat[rparen + 1..];
        let mut it = rest.split_whitespace();
        let _state = it.next();
        let Some(ppid) = it.next().and_then(|x| x.parse::<u32>().ok()) else { continue };
        let cmd = fs::read(format!("/proc/{pid}/cmdline"))
            .map(|b| {
                b.split(|c| *c == 0)
                    .filter(|s| !s.is_empty())
                    .map(|s| String::from_utf8_lossy(s).to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        out.push(ProcInfo { pid, ppid, cmd });
    }
    out
}

/// Tue le processus shell d'un outil en cours : cherche les descendants du
/// `goose acp` lancé par geezer et envoie SIGTERM (puis SIGKILL) à celui/ceux
/// dont la ligne de commande correspond à `command`.
/// Renvoie le nombre de processus tués.
pub fn kill_shell_processes(command: &str) -> usize {
    let procs = scan_procs();
    let me = std::process::id();

    // racines de la chasse : geezer lui-même si goose est embarqué (les shells
    // sont ses descendants directs), sinon les enfants `goose acp` de geezer.
    let geese: Vec<u32> = if embedded() {
        vec![me]
    } else {
        procs
            .iter()
            .filter(|p| p.ppid == me && (p.cmd.contains("goose") || p.cmd.contains("acp")))
            .map(|p| p.pid)
            .collect()
    };
    if geese.is_empty() {
        return 0;
    }

    // descendants de goose acp (BFS)
    let mut desc: Vec<&ProcInfo> = Vec::new();
    let mut frontier: Vec<u32> = geese.clone();
    while let Some(pid) = frontier.pop() {
        for p in procs.iter().filter(|p| p.ppid == pid) {
            if p.pid != pid
                && p.pid != me
                && !geese.contains(&p.pid)
                && !(p.cmd.contains("goose acp") || p.cmd.contains("/goose "))
            {
                desc.push(p);
                frontier.push(p.pid);
            }
        }
    }
    if desc.is_empty() {
        return 0;
    }

    // mots-clés distinctifs de la commande (>= 3 caractères alphanumériques)
    let words: Vec<String> = command
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-' && c != '/' && c != '.')
        .filter(|w| w.len() >= 3)
        .map(|w| w.to_string())
        .collect();

    let mcp_like = |cmd: &str| {
        let c = cmd.to_lowercase();
        c.contains("npx") || c.contains("uvx") || c.contains("mcp") || c.contains("node ")
            || c.contains("python -m") || cmd.trim().is_empty()
    };

    let mut targets: Vec<u32> = desc
        .iter()
        .filter(|p| !mcp_like(&p.cmd) && words.iter().any(|w| p.cmd.contains(w.as_str())))
        .map(|p| p.pid)
        .collect();
    if targets.is_empty() {
        // fallback : enfants directs de goose acp non-MCP
        targets = procs
            .iter()
            .filter(|p| geese.contains(&p.ppid) && !mcp_like(&p.cmd))
            .map(|p| p.pid)
            .collect();
    }
    if targets.is_empty() {
        return 0;
    }

    let mut killed = 0usize;
    for pid in &targets {
        // SIGTERM à toute la descendance du processus ciblé
        let mut to_kill: Vec<u32> = vec![*pid];
        let mut i = 0;
        while i < to_kill.len() {
            let cur = to_kill[i];
            for p in procs.iter().filter(|p| p.ppid == cur) {
                if !to_kill.contains(&p.pid) {
                    to_kill.push(p.pid);
                }
            }
            i += 1;
        }
        for p in &to_kill {
            let _ = std::process::Command::new("kill")
                .arg("-TERM")
                .arg(p.to_string())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            killed += 1;
        }
        // SIGKILL si toujours vivant après un court délai
        let pids: Vec<String> = to_kill.iter().map(|p| p.to_string()).collect();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            for p in pids {
                let alive = std::path::Path::new(&format!("/proc/{p}")).exists();
                if alive {
                    let _ = std::process::Command::new("kill")
                        .arg("-KILL")
                        .arg(&p)
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                }
            }
        });
    }
    killed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pretty_raw_input_is_human_readable() {
        assert_eq!(
            pretty_raw_input(&json!({"command": "sleep 180", "timeout_secs": 200})).as_deref(),
            Some("sleep 180")
        );
        assert_eq!(
            pretty_raw_input(&json!({"summary": "sous-agent réveillé et prêt"})).as_deref(),
            Some("sous-agent réveillé et prêt")
        );
        assert_eq!(
            pretty_raw_input(&json!({"path": "src/ui.rs", "limit": 20})).as_deref(),
            Some("path: src/ui.rs\nlimit: 20")
        );
        assert_eq!(pretty_raw_input(&json!(null)), None);
        assert_eq!(pretty_raw_input(&json!({})), None);
    }
}

#[cfg(test)]
mod file_change_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn write_and_edit_expose_a_file_change() {
        let w = file_change_from_tool(
            "write",
            &json!({"path": "/p/src/a.rs", "content": "line1\nline2"}),
        )
        .unwrap();
        assert!(w.write);
        assert_eq!(w.path, "/p/src/a.rs");
        assert_eq!(w.after, "line1\nline2");

        let e = file_change_from_tool(
            "developer__edit",
            &json!({"path": "/p/src/a.rs", "before": "old", "after": "new"}),
        )
        .unwrap();
        assert!(!e.write);
        assert_eq!(e.before, "old");
        assert_eq!(e.after, "new");

        assert!(file_change_from_tool("shell", &json!({"command": "ls"})).is_none());
        assert!(file_change_from_tool("edit", &json!({"path": "/p"})).is_none());
    }
}
