//! Client ACP (Agent Client Protocol, JSON-RPC sur stdio) pour parler au vrai goose.
//!
//! On lance `goose acp` en sous-processus et on échange :
//!   → initialize, session/new, session/prompt, session/cancel
//!   ← session/update (agent_message_chunk, agent_thought_chunk, tool_call,
//!     tool_call_update, usage_update, available_commands_update, session_info_update)
//!   ← session/request_permission (requête serveur → on répond optionId)
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use std::thread;

use serde_json::{Value, json};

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
    },
    ToolUpdate {
        id: String,
        status: String,
        output: Vec<String>,
        live: Vec<String>,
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
    let _ = writeln!(stdin, "{v}");
    let _ = stdin.flush();
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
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
            let command = update
                .pointer("/rawInput/command")
                .and_then(|c| c.as_str())
                .map(|c| c.to_string())
                .or_else(|| {
                    update.get("rawInput").and_then(|r| {
                        if r.is_null() || r.as_object().map(|o| o.is_empty()).unwrap_or(false) {
                            None
                        } else {
                            Some(r.to_string())
                        }
                    })
                });
            let _ = ev_tx.send(AcpEvent::ToolCall {
                id,
                title,
                ext,
                tool,
                command,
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
            let _ = ev_tx.send(AcpEvent::ToolUpdate {
                id,
                status,
                output,
                live,
            });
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
                if t.is_empty() { "(sans titre)".to_string() } else { t }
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

/// Démarre `goose acp` et renvoie (commandes → serveur, événements ← serveur).
pub fn start(cwd: &str) -> (Sender<AcpCmd>, Receiver<AcpEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<AcpCmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<AcpEvent>();

    let cwd = cwd.to_string();
    thread::spawn(move || {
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
                    "impossible de lancer `goose acp` : {e} (goose est-il dans le PATH ?)"
                )));
                return;
            }
        };
        let mut stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let session_id: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        // id de requête → méthode (pour router les réponses)
        let pending: Arc<Mutex<HashMap<u64, String>>> = Arc::new(Mutex::new(HashMap::new()));

        // --- reader : stdout -> AcpEvent ---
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
                    if let Some(method) = v.get("method").and_then(|m| m.as_str()) {
                        match method {
                            "session/update" => {
                                if let Some(update) = v.pointer("/params/update") {
                                    parse_update(update, &ev_tx);
                                }
                            }
                            "session/request_permission" => {
                                let req_id = v.get("id").cloned().unwrap_or(Value::Null);
                                let title = v
                                    .pointer("/params/toolCall/title")
                                    .and_then(|t| t.as_str())
                                    .unwrap_or("outil")
                                    .to_string();
                                let tool_call_id = v
                                    .pointer("/params/toolCall/toolCallId")
                                    .and_then(|t| t.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let command = v
                                    .pointer("/params/toolCall/rawInput/command")
                                    .and_then(|c| c.as_str())
                                    .map(|c| c.to_string())
                                    .or_else(|| {
                                        v.pointer("/params/toolCall/rawInput").and_then(|r| {
                                            if r.is_null() {
                                                None
                                            } else {
                                                Some(r.to_string())
                                            }
                                        })
                                    });
                                let mut options = Vec::new();
                                if let Some(arr) =
                                    v.pointer("/params/options").and_then(|o| o.as_array())
                                {
                                    for o in arr {
                                        options.push((
                                            s(o, "optionId"),
                                            s(o, "name"),
                                            s(o, "kind"),
                                        ));
                                    }
                                }
                                let _ = ev_tx.send(AcpEvent::Permission {
                                    id: req_id,
                                    title,
                                    tool_call_id,
                                    command,
                                    options,
                                });
                            }
                            _ => {}
                        }
                        continue;
                    }
                    // réponse à une de nos requêtes
                    if let Some(id) = v.get("id") {
                        let idn = id.as_u64().unwrap_or(0);
                        let method = pending.lock().unwrap().remove(&idn).unwrap_or_default();
                        if let Some(err) = v.get("error") {
                            let _ = ev_tx.send(AcpEvent::Error(format!("ACP error: {err}")));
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
                                } else if let Some(stop) = result.get("stopReason").and_then(|x| x.as_str()) {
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
                let _ = ev_tx.send(AcpEvent::Error("goose acp s'est arrêté".to_string()));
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
                        "terminal": false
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

        // --- writer : AcpCmd -> stdin ---
        let mut next_id: u64 = 10;
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                AcpCmd::Prompt(text) => {
                    let sid = session_id.lock().unwrap().clone();
                    let Some(sid) = sid else { continue };
                    pending.lock().unwrap().insert(next_id, "session/prompt".into());
                    write_json(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0", "id": next_id, "method": "session/prompt",
                            "params": {"sessionId": sid, "prompt": [{"type": "text", "text": text}]}
                        }),
                    );
                    next_id += 1;
                }
                AcpCmd::ListSessions => {
                    pending.lock().unwrap().insert(next_id, "session/list".into());
                    write_json(
                        &mut stdin,
                        &json!({"jsonrpc": "2.0", "id": next_id, "method": "session/list", "params": {}}),
                    );
                    next_id += 1;
                }
                AcpCmd::LoadSession { session_id: sid_req, cwd } => {
                    *session_id.lock().unwrap() = Some(sid_req.clone());
                    pending.lock().unwrap().insert(next_id, "session/load".into());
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
                    pending.lock().unwrap().insert(next_id, "session/set_mode".into());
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
                    pending.lock().unwrap().insert(next_id, "session/delete".into());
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
                    pending.lock().unwrap().insert(next_id, "session/set_config_option".into());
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
            }
        }
        let _ = child.kill();
    });

    (cmd_tx, ev_rx)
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

    // trouve le(s) goose acp enfants de geezer
    let geese: Vec<u32> = procs
        .iter()
        .filter(|p| p.ppid == me && (p.cmd.contains("goose") || p.cmd.contains("acp")))
        .map(|p| p.pid)
        .collect();
    if geese.is_empty() {
        return 0;
    }

    // descendants de goose acp (BFS)
    let mut desc: Vec<&ProcInfo> = Vec::new();
    let mut frontier: Vec<u32> = geese.clone();
    while let Some(pid) = frontier.pop() {
        for p in procs.iter().filter(|p| p.ppid == pid) {
            if p.pid != pid && p.pid != me && !geese.contains(&p.pid) {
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
