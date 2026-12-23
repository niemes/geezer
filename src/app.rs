//! État de l'app + source de données simulée ("demo").
//!
//! Dans le fork goose, ce module est remplacé par un adaptateur qui consomme
//! le flux `AgentEvent` (oi_kit_agent::events::AgentEvent) du vrai agent.
use std::collections::VecDeque;

use std::collections::HashMap;
use std::sync::mpsc::Sender;

use serde_json::Value;

use crate::acp::{AcpCmd, AcpEvent};
use crate::git::{self, GitInfo};
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DotStyle {
    /// Défaut : charts (sparklines) en braille + gauges/loadings en densité.
    Mix,
    Blocks,
    Braille,
    Stipple,
    Density,
}

impl DotStyle {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mix" => Some(Self::Mix),
            "blocks" => Some(Self::Blocks),
            "braille" => Some(Self::Braille),
            "stipple" => Some(Self::Stipple),
            "density" => Some(Self::Density),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
}

#[derive(Clone)]
pub struct ToolInfo {
    pub ext: String,
    pub name: String,
    pub args: String,
    pub output: Vec<String>,
    pub status: ToolStatus,
    pub started_tick: u64,
    pub eta_ticks: u64,
    pub duration_ms: u64,
}

#[derive(Clone)]
pub struct Msg {
    pub role: Role,
    pub text: String,
    pub tool: Option<ToolInfo>,
    pub streaming: bool,
}

#[derive(Clone, Copy)]
pub enum Accent {
    Aqua,
    Yellow,
    Orange,
    Green,
    Purple,
    Red,
    Text,
    Subtext,
}

#[derive(Clone)]
pub struct Activity {
    pub tick: u64,
    pub glyph: &'static str,
    pub accent: Accent,
    pub text: String,
}

#[derive(Clone, Copy)]
pub struct Extension {
    pub name: &'static str,
    pub enabled: bool,
}

#[derive(Clone, Copy)]
pub struct Todo {
    pub text: &'static str,
    pub done: bool,
}

const DEMO_PROMPTS: [&str; 3] = [
    "Compile le crate et vérifie le rendu.",
    "Ajoute une animation de pulse sur la bordure du header.",
    "Branche le flux AgentEvent sur le transcript.",
];

const REPLIES: [&str; 3] = [
    "Je lance le build en mode `release` et je surveille la sortie :\n\n## Étapes en cours\n- compilation des widgets ratatui (layout, gauges, sparkline)\n- branchement du flux `AgentEvent` sur le transcript\n- animation du header : gradient + pulse de bordure\n\nLe binaire fait ~2 Mo une fois strippé, on reste très loin des 200 Mo du CLI complet. Je te tiens au jus dès que la compilation passe.",
    "Bonne idée. Je modifie la bordure du cartouche header pour qu'elle pulse entre `aqua` et `yellow` :\n\n## Changement\n- interpolation sinusoïdale dans la palette gruvbox\n- période de 48 ticks (~1,6 s à 30 fps)\n- le titre reste lisible pendant toute l'animation\n\nJe relance le crate pour vérifier le rendu en headless avec le `TestBackend`.",
    "Je branche le flux d'événements du cœur goose sur le transcript :\n\n## Mapping\n- `AgentEvent::Message` → messages user / assistant\n- `AgentEvent::MessageUsage` → compteurs tokens + coût\n- `AgentEvent::Usage` → sparkline de débit\n- `McpNotification` → boîtes d'outils encadrées\n\nLe moteur ne change pas d'une ligne : seule la couche de rendu est remplacée.",
];

/// Débit simulé (tok/s) en fonction du tick.
pub fn demo_rate(t: i64) -> u64 {
    let x = t as f64;
    let v = 36.0 + 15.0 * (x / 7.0).sin() + 8.0 * (x / 2.3).sin();
    v.clamp(6.0, 72.0) as u64
}

pub struct PendingPermission {
    pub id: Value,
    pub title: String,
    /// (optionId, name, kind)
    pub options: Vec<(String, String, String)>,
}

pub struct App {
    pub theme: Theme,
    pub style: DotStyle,
    pub tick: u64,
    pub msgs: Vec<Msg>,
    pub input: String,
    pub follow: bool,
    pub scroll_back: usize,
    pub live: bool,
    pub demo: bool,

    pub stream_idx: Option<usize>,
    pub stream_queue: VecDeque<String>,
    pub tool_idx: Option<usize>,
    pub reply_cycle: usize,
    pub demo_step: usize,
    pub demo_wait: u64,

    pub activity: Vec<Activity>,
    pub tok_hist: Vec<u64>,
    pub tok_now: u64,

    pub session: String,
    pub provider: String,
    pub model: String,
    pub cwd: String,
    pub context_used: u64,
    pub context_limit: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost_usd: f64,
    pub extensions: Vec<Extension>,
    pub todos: Vec<Todo>,
    pub started_tick: u64,

    // Infos "modèle / session / environnement"
    pub effort: u8, // 0..=5
    pub effort_label: &'static str,
    pub thinking_tokens: u64,
    pub thinking_enabled: bool,
    pub turns: u64,
    pub cache_hit: u8,
    pub mode: String,
    pub git: GitInfo,

    // Mode "réel" : backend ACP (goose acp)
    pub real: bool,
    pub prompt_in_flight: bool,
    pub acp_tx: Option<Sender<AcpCmd>>,
    pub pending_permission: Option<PendingPermission>,
    pub tool_index: HashMap<String, usize>,
    pub recent: Vec<(u64, u64)>,
    pub commands: Vec<(String, String)>,
    pub session_title: String,
}

impl App {
    pub fn new(theme: Theme, demo: bool, live: bool, style: DotStyle) -> Self {
        let mut app = Self {
            theme,
            style,
            tick: 0,
            msgs: Vec::new(),
            input: String::new(),
            follow: true,
            scroll_back: 0,
            live,
            demo,
            stream_idx: None,
            stream_queue: VecDeque::new(),
            tool_idx: None,
            reply_cycle: 0,
            demo_step: 0,
            demo_wait: 0,
            activity: Vec::new(),
            tok_hist: (0..40).map(|i| demo_rate(-(40 - i))).collect(),
            tok_now: 40,
            session: if demo { "a3f9c2".into() } else { "…".into() },
            provider: if demo { "ollama_cloud".into() } else { "…".into() },
            model: if demo { "deepseek-v4.1-flash".into() } else { "…".into() },
            cwd: "~/Projects/geezer".into(),
            context_used: if demo { 12_430 } else { 0 },
            context_limit: if demo { 32_768 } else { 1_048_576 },
            tokens_in: if demo { 4_812 } else { 0 },
            tokens_out: if demo { 1_204 } else { 0 },
            cost_usd: if demo { 0.0031 } else { 0.0 },
            extensions: vec![
                Extension { name: "developer", enabled: true },
                Extension { name: "analyze", enabled: true },
                Extension { name: "apps", enabled: true },
                Extension { name: "tom", enabled: true },
                Extension { name: "scheduler", enabled: true },
                Extension { name: "extensionmanager", enabled: true },
                Extension { name: "todo", enabled: false },
                Extension { name: "chatrecall", enabled: false },
                Extension { name: "summarize", enabled: false },
                Extension { name: "code_execution", enabled: false },
            ],
            todos: vec![
                Todo { text: "Layout ratatui", done: true },
                Todo { text: "Sidebar + header animé", done: true },
                Todo { text: "Brancher goose via ACP", done: true },
                Todo { text: "Installer le binaire ~/.local/bin", done: true },
            ],
            started_tick: 0,
            effort: 4,
            effort_label: "high",
            thinking_tokens: 0,
            thinking_enabled: true,
            turns: 0,
            cache_hit: 42,
            mode: if demo { "smart_approve".into() } else { "…".into() },
            git: git::detect(),
            real: !demo,
            prompt_in_flight: false,
            acp_tx: None,
            pending_permission: None,
            tool_index: HashMap::new(),
            recent: Vec::new(),
            commands: Vec::new(),
            session_title: String::new(),
        };
        if demo {
            app.seed_transcript();
            app.seed_activity();
            app.start_reply(DEMO_PROMPTS[0]);
        } else {
            app.activity.push(Activity {
                tick: 0,
                glyph: "◆",
                accent: Accent::Aqua,
                text: "connexion à `goose acp`…".into(),
            });
        }
        app
    }

    fn seed_transcript(&mut self) {
        self.msgs.push(Msg {
            role: Role::System,
            text: "session #a3f9c2 démarrée · provider ollama_cloud · modèle deepseek-v4.1-flash".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::User,
            text: "Salut Goose ! Montre-moi ce que tu vaux visuellement.".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Assistant,
            text: "## POC hybride — Claude Code × SuperSeedr\n\nJe remplace le REPL inline par un **TUI ratatui** plein écran :\n- transcript qui défile vers le haut, ancré en bas\n- sidebar session / contexte / extensions\n- cartouche header animé (gradient, pulse, sparkline)\n- input en bas + popup `/commandes`\n\nLe tout dans un seul binaire Rust (~30 fps).".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolInfo {
                ext: "developer".into(),
                name: "shell".into(),
                args: "$ ls -la ~/Projects/geezer".into(),
                output: vec![
                    "total 24".into(),
                    "Cargo.toml   src/   target/   README.md".into(),
                ],
                status: ToolStatus::Done,
                started_tick: 0,
                eta_ticks: 12,
                duration_ms: 430,
            }),
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Assistant,
            text: "Le squelette est en place. Je lance le build release pour vérifier que tout tient :".into(),
            tool: None,
            streaming: false,
        });
    }

    fn seed_activity(&mut self) {
        self.activity.push(Activity {
            tick: 0,
            glyph: "◆",
            accent: Accent::Aqua,
            text: "session #a3f9c2 démarrée".into(),
        });
        self.activity.push(Activity {
            tick: 1,
            glyph: "●",
            accent: Accent::Green,
            text: "extension developer chargée".into(),
        });
        self.activity.push(Activity {
            tick: 2,
            glyph: "●",
            accent: Accent::Green,
            text: "extension analyze chargée".into(),
        });
    }

    pub fn is_busy(&self) -> bool {
        self.stream_idx.is_some() || self.tool_idx.is_some() || self.prompt_in_flight
    }

    /// Phase courante de l'agent : "perm" | "tool" | "stream" | "thinking" | "idle".
    pub fn phase(&self) -> &'static str {
        if self.pending_permission.is_some() {
            "perm"
        } else if self.tool_idx.is_some() {
            "tool"
        } else if self.stream_idx.is_some() {
            "stream"
        } else if self.prompt_in_flight {
            "thinking"
        } else {
            "idle"
        }
    }

    pub fn start_reply(&mut self, prompt: &str) {
        self.turns += 1;
        self.thinking_tokens = 0;
        self.msgs.push(Msg {
            role: Role::User,
            text: prompt.to_string(),
            tool: None,
            streaming: false,
        });
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "✉",
            accent: Accent::Orange,
            text: format!("user: {}", truncate(prompt, 48)),
        });

        let reply = REPLIES[self.reply_cycle % REPLIES.len()];
        self.reply_cycle += 1;

        let queue: VecDeque<String> = reply.split_inclusive(' ').map(|s| s.to_string()).collect();
        self.msgs.push(Msg {
            role: Role::Assistant,
            text: String::new(),
            tool: None,
            streaming: true,
        });
        self.stream_idx = Some(self.msgs.len() - 1);
        self.stream_queue = queue;

        self.msgs.push(Msg {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolInfo {
                ext: "developer".into(),
                name: "shell".into(),
                args: "$ cargo build --release -p geezer".into(),
                output: vec![
                    "   Compiling ratatui v0.30.2".into(),
                    "   Compiling geezer v0.1.0".into(),
                ],
                status: ToolStatus::Running,
                started_tick: self.tick,
                eta_ticks: 220,
                duration_ms: 0,
            }),
            streaming: false,
        });
        self.tool_idx = Some(self.msgs.len() - 1);
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "→",
            accent: Accent::Yellow,
            text: "tool developer.shell: cargo build --release".into(),
        });
        self.follow = true;
        self.scroll_back = 0;
    }

    // ------------------------------------------------------------------
    // Mode réel : ACP (goose acp)
    // ------------------------------------------------------------------

    fn note_tokens(&mut self, chunk: &str) {
        let est = ((chunk.len() as f64) / 4.0).ceil().max(1.0) as u64;
        self.recent.push((self.tick, est));
    }

    pub fn begin_prompt(&mut self, text: String) {
        if self.busy_sending() {
            return;
        }
        self.turns += 1;
        self.thinking_tokens = 0;
        self.prompt_in_flight = true;
        self.msgs.push(Msg {
            role: Role::User,
            text: text.clone(),
            tool: None,
            streaming: false,
        });
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "✉",
            accent: Accent::Orange,
            text: format!("user: {}", truncate(&text, 48)),
        });
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::Prompt(text));
        }
        self.follow = true;
        self.scroll_back = 0;
    }

    fn busy_sending(&self) -> bool {
        self.prompt_in_flight
    }

    pub fn cancel_prompt(&mut self) {
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::Cancel);
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "■",
            accent: Accent::Red,
            text: "annulation demandée".into(),
        });
    }

    /// Répond à une demande de permission (touche y / a / n).
    pub fn answer_permission(&mut self, key: char) {
        let Some(p) = self.pending_permission.take() else {
            return;
        };
        let pick = p
            .options
            .iter()
            .find(|(id, name, kind)| {
                let hay = format!("{id} {name} {kind}").to_lowercase();
                match key {
                    'y' => hay.contains("allow_once") || (hay.contains("allow") && !hay.contains("always")),
                    'a' => hay.contains("always"),
                    _ => hay.contains("reject") || hay.contains("deny"),
                }
            })
            .or_else(|| p.options.first())
            .cloned();
        if let Some((option_id, name, _)) = pick {
            if let Some(tx) = &self.acp_tx {
                let _ = tx.send(AcpCmd::Permission {
                    id: p.id,
                    option_id,
                });
            }
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "✋",
                accent: Accent::Yellow,
                text: format!("permission → {}", truncate(&name, 40)),
            });
        }
    }

    pub fn handle_acp(&mut self, ev: AcpEvent) {
        match ev {
            AcpEvent::Ready(info) => {
                self.session = info.session_id;
                self.model = info.model;
                self.provider = info.provider;
                self.mode = info.mode;
                let txt = format!("connecté à goose · {} · {}", self.provider, self.model);
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "◆",
                    accent: Accent::Aqua,
                    text: txt,
                });
            }
            AcpEvent::Title(t) => {
                self.session_title = t;
            }
            AcpEvent::Commands(cmds) => {
                self.commands = cmds;
            }
            AcpEvent::Thought(t) => {
                self.note_tokens(&t);
                self.thinking_tokens += ((t.len() as f64) / 4.0).ceil().max(1.0) as u64;
            }
            AcpEvent::Text(t) => {
                self.note_tokens(&t);
                match self.stream_idx {
                    Some(idx) => self.msgs[idx].text.push_str(&t),
                    None => {
                        self.msgs.push(Msg {
                            role: Role::Assistant,
                            text: t,
                            tool: None,
                            streaming: true,
                        });
                        self.stream_idx = Some(self.msgs.len() - 1);
                    }
                }
            }
            AcpEvent::ToolCall { id, title, ext, tool } => {
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                self.msgs.push(Msg {
                    role: Role::Tool,
                    text: String::new(),
                    tool: Some(ToolInfo {
                        ext,
                        name: tool,
                        args: title.clone(),
                        output: Vec::new(),
                        status: ToolStatus::Running,
                        started_tick: self.tick,
                        eta_ticks: 0,
                        duration_ms: 0,
                    }),
                    streaming: false,
                });
                let idx = self.msgs.len() - 1;
                self.tool_index.insert(id, idx);
                self.tool_idx = Some(idx);
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "→",
                    accent: Accent::Yellow,
                    text: format!("tool {}", truncate(&title, 44)),
                });
            }
            AcpEvent::ToolUpdate { id, status, output, live } => {
                if let Some(&idx) = self.tool_index.get(&id) {
                    if let Some(t) = self.msgs[idx].tool.as_mut() {
                        for line in live {
                            t.output.push(line);
                        }
                        match status.as_str() {
                            "completed" => {
                                if !output.is_empty() {
                                    t.output = output;
                                }
                                if t.output.len() > 4 {
                                    let start = t.output.len() - 4;
                                    t.output = t.output[start..].to_vec();
                                }
                                t.status = ToolStatus::Done;
                                t.duration_ms = (self.tick.saturating_sub(t.started_tick)) * 33;
                                self.tool_idx = None;
                            }
                            "failed" | "error" => {
                                if !output.is_empty() {
                                    t.output = output;
                                }
                                t.status = ToolStatus::Error;
                                self.tool_idx = None;
                            }
                            _ => {
                                if t.output.len() > 4 {
                                    let start = t.output.len() - 4;
                                    t.output = t.output[start..].to_vec();
                                }
                            }
                        }
                    }
                    if status == "completed" || status == "failed" || status == "error" {
                        let ok = status == "completed";
                        self.activity.push(Activity {
                            tick: self.tick,
                            glyph: if ok { "✓" } else { "✗" },
                            accent: if ok { Accent::Green } else { Accent::Red },
                            text: if ok { "tool terminé".into() } else { "tool en échec".into() },
                        });
                    }
                }
            }
            AcpEvent::Usage { used, size, cost } => {
                self.context_used = used;
                if size > 0 {
                    self.context_limit = size;
                }
                if let Some(c) = cost {
                    self.cost_usd = c;
                }
            }
            AcpEvent::PromptDone { stop_reason, input, output } => {
                self.prompt_in_flight = false;
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                self.tokens_in += input;
                self.tokens_out += output;
                let txt = if stop_reason == "cancelled" {
                    "tour annulé".to_string()
                } else {
                    format!("fin du tour · {output} tok out")
                };
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "✦",
                    accent: Accent::Purple,
                    text: txt,
                });
            }
            AcpEvent::Permission { id, title, options } => {
                self.pending_permission = Some(PendingPermission {
                    id,
                    title,
                    options,
                });
            }
            AcpEvent::Error(e) => {
                self.prompt_in_flight = false;
                self.msgs.push(Msg {
                    role: Role::System,
                    text: format!("⚠ {e}"),
                    tool: None,
                    streaming: false,
                });
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "✗",
                    accent: Accent::Red,
                    text: truncate(&e, 44),
                });
            }
        }
    }

    pub fn advance(&mut self) {
        self.tick += 1;

        // Streaming mot par mot (1 mot tous les 2 ticks) — uniquement en démo.
        if self.demo && self.tick % 2 == 0 {
            if let Some(idx) = self.stream_idx {
                if let Some(chunk) = self.stream_queue.pop_front() {
                    let m = &mut self.msgs[idx];
                    m.text.push_str(&chunk);
                    let words = chunk.matches(' ').count() as u64 + 1;
                    self.tokens_out += words * 2;
                    self.thinking_tokens += 7;
                    self.context_used = (self.context_used + words * 3).min(self.context_limit);
                    self.cost_usd += 0.00001;
                } else {
                    self.msgs[idx].streaming = false;
                    self.stream_idx = None;
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✦",
                        accent: Accent::Purple,
                        text: "réponse terminée".into(),
                    });
                }
            }
        }

        // Fin du tool simulé (démo uniquement : les tools réels ont eta_ticks == 0).
        if self.demo {
        if let Some(idx) = self.tool_idx {
            let done = {
                let t = self.msgs[idx].tool.as_ref().unwrap();
                self.tick >= t.started_tick + t.eta_ticks
            };
            if done {
                if let Some(t) = self.msgs[idx].tool.as_mut() {
                    t.status = ToolStatus::Done;
                    t.duration_ms = t.eta_ticks * 33;
                    t.output
                        .push("Finished `release` profile [optimized] target(s) in 7.3s".into());
                    let dur = t.duration_ms;
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✓",
                        accent: Accent::Green,
                        text: format!("tool shell terminé en {:.1}s", dur as f32 / 1000.0),
                    });
                }
                self.tool_idx = None;
            }
        }
        }

        // Débit instantané + historique.
        if self.demo {
            self.tok_now = if self.is_busy() { demo_rate(self.tick as i64) } else { 0 };
        } else {
            self.recent.retain(|(t, _)| *t + 30 > self.tick);
            self.tok_now = self.recent.iter().map(|(_, n)| *n).sum::<u64>() * 2;
        }
        if self.tick % 4 == 0 {
            self.tok_hist.push(self.tok_now);
            if self.tok_hist.len() > 48 {
                self.tok_hist.remove(0);
            }
        }

        // Boucle de démo : enchaîne les prompts scriptés quand l'agent est idle.
        if self.demo && !self.is_busy() {
            self.demo_wait += 1;
            if self.demo_wait > 75 {
                self.demo_wait = 0;
                self.demo_step += 1;
                let prompt = DEMO_PROMPTS[self.demo_step % DEMO_PROMPTS.len()];
                self.start_reply(prompt);
            }
        } else {
            self.demo_wait = 0;
        }
    }
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
