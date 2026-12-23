//! Client ACP (Agent Client Protocol, JSON-RPC sur stdio) pour parler au vrai goose.
//!
//! On lance `goose acp` en sous-processus et on échange :
//!   → initialize, session/new, session/prompt, session/cancel
//!   ← session/update (agent_message_chunk, agent_thought_chunk, tool_call,
//!     tool_call_update, usage_update, available_commands_update, session_info_update)
//!   ← session/request_permission (requête serveur → on répond optionId)
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};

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
        /// (optionId, name, kind)
        options: Vec<(String, String, String)>,
    },
    Error(String),
}

pub enum AcpCmd {
    Prompt(String),
    Permission { id: Value, option_id: String },
    Cancel,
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
            let _ = ev_tx.send(AcpEvent::ToolCall {
                id,
                title,
                ext,
                tool,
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

        // --- reader : stdout -> AcpEvent ---
        {
            let ev_tx = ev_tx.clone();
            let session_id = Arc::clone(&session_id);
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
                                    options,
                                });
                            }
                            _ => {}
                        }
                        continue;
                    }
                    // réponse à une de nos requêtes
                    if let Some(id) = v.get("id") {
                        if let Some(err) = v.get("error") {
                            let _ = ev_tx.send(AcpEvent::Error(format!("ACP error: {err}")));
                            continue;
                        }
                        let Some(result) = v.get("result") else { continue };
                        if result.get("sessionId").is_some() {
                            let info = parse_session_new(result);
                            *session_id.lock().unwrap() = Some(info.session_id.clone());
                            let _ = ev_tx.send(AcpEvent::Ready(info));
                        } else if let Some(stop) = result.get("stopReason").and_then(|x| x.as_str()) {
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
                        } else if let Some(errors) = result.get("errors") {
                            let _ = ev_tx.send(AcpEvent::Error(format!("ACP: {errors}")));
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
        let mut pending_prompts: VecDeque<u64> = VecDeque::new();
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                AcpCmd::Prompt(text) => {
                    let sid = session_id.lock().unwrap().clone();
                    let Some(sid) = sid else { continue };
                    write_json(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0", "id": next_id, "method": "session/prompt",
                            "params": {"sessionId": sid, "prompt": [{"type": "text", "text": text}]}
                        }),
                    );
                    pending_prompts.push_back(next_id);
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
