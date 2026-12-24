//! État de l'app + source de données simulée ("demo").
//!
//! Dans le fork goose, ce module est remplacé par un adaptateur qui consomme
//! le flux `AgentEvent` (oi_kit_agent::events::AgentEvent) du vrai agent.
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::sync::mpsc::Sender;

use ratatui::layout::Rect;

use serde_json::Value;

use crate::acp::{self, AcpCmd, AcpEvent, ConfigState, SessionEntry};
use crate::git::{self, GitInfo};
use crate::theme::Theme;

/// Liste des raccourcis clavier (affichée par `/shortcut` et `/help`).
const SHORTCUTS_HELP: &str = "Enter send · Shift+Enter/Ctrl+J new line · Tab complete / · ↑↓ history · Shift+Tab mode · Alt+↑↓ or Alt+←→ switch session (or click in the SESSION panel) · Alt+B hide/show sidebar · PgUp/PgDn or wheel scroll · drag mouse = select/copy · click tool box or Ctrl+O = full detail (↑↓ scroll, x kill tool, s stop turn) · PROCESSES panel = running shells/sub-agents (click a sub-agent to focus it and message it directly; click « main » or press Esc to return to the main session; click a shell for its detail) · Ctrl+X stop · Ctrl+Y copy reply · Ctrl+C cancel / quit";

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
    pub id: String,
    pub ext: String,
    pub name: String,
    pub args: String,
    pub output: Vec<String>,
    pub status: ToolStatus,
    pub started_tick: u64,
    pub eta_ticks: u64,
    pub duration_ms: u64,
    /// Modification de fichier (outils `write` / `edit`) : rendue en diff compact.
    pub file: Option<crate::acp::FileChange>,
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
    "Compile the crate and check the rendering.",
    "Add a pulse animation to the header border.",
    "Wire the AgentEvent stream into the transcript.",
];

const REPLIES: [&str; 3] = [
    "I'm kicking off the `release` build and watching the output:\n\n## Current steps\n- compiling the ratatui widgets (layout, gauges, sparkline)\n- wiring the `AgentEvent` stream into the transcript\n- header animation: gradient + border pulse\n\nThe binary is ~2 MB once stripped, far below the 200 MB of the full CLI. I'll let you know as soon as the build passes.",
    "Good idea. I'll change the header cartouche border so it pulses between `aqua` and `yellow`:\n\n## Change\n- sinusoidal interpolation in the gruvbox palette\n- 48-tick period (~1.6 s at 30 fps)\n- the title stays readable throughout the animation\n\nI'll rebuild the crate to check the headless rendering with the `TestBackend`.",
    "I'm wiring the goose core event stream into the transcript:\n\n## Mapping\n- `AgentEvent::Message` → user / assistant messages\n- `AgentEvent::MessageUsage` → token counters + cost\n- `AgentEvent::Usage` → throughput sparkline\n- `McpNotification` → framed tool boxes\n\nThe engine doesn't change by a single line: only the rendering layer is replaced.",
];

/// Débit simulé (tok/s) en fonction du tick.
pub fn demo_rate(t: i64) -> u64 {
    let x = t as f64;
    let v = 36.0 + 15.0 * (x / 7.0).sin() + 8.0 * (x / 2.3).sin();
    v.clamp(6.0, 72.0) as u64
}

#[derive(Clone, Copy)]
pub struct Selection {
    /// coordonnées écran (col, row) de l'ancre et du curseur
    pub anchor: (u16, u16),
    pub cursor: (u16, u16),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Resume,
    Model,
    Provider,
}

pub struct Picker {
    pub kind: PickerKind,
    pub sel: usize,
}

#[derive(Clone)]
pub struct PendingPermission {
    pub id: Value,
    pub title: String,
    pub tool_call_id: String,
    pub command: Option<String>,
    /// (optionId, name, kind)
    pub options: Vec<(String, String, String)>,
}

pub struct ToolView {
    pub msg_idx: usize,
    pub scroll: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SubAgentStatus {
    Running,
    Done,
    Failed,
}

/// Sous-agent délégué par goose (session `subagent` liée à la session parente).
#[derive(Clone)]
pub struct SubAgent {
    /// id de session du sous-agent
    pub id: String,
    /// tâche courte affichée dans PROCESSES
    pub task: String,
    /// tool call `delegate` d'origine
    pub tool_id: String,
    /// working directory du sous-agent (transmis au session/load)
    pub cwd: String,
    pub started_tick: u64,
    pub finished_tick: Option<u64>,
    pub status: SubAgentStatus,
}

/// Focus courant sur un sous-agent : le panneau principal affiche sa session,
/// l'input lui est adressé. L'état de la session principale est mis de côté.
pub struct SubAgentFocus {
    pub id: String,
    pub task: String,
    pub parent_input: String,
    pub parent_cursor: usize,
    pub parent_queue: VecDeque<String>,
    pub parent_permissions: VecDeque<PendingPermission>,
    pub parent_prompt_in_flight: bool,
    pub parent_follow: bool,
    pub parent_scroll_back: usize,
}

/// Cible cliquable du panneau PROCESSES.
#[derive(Clone)]
pub enum ProcTarget {
    Tool(usize),
    SubAgent(String),
    Main,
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
    pub pending_permissions: VecDeque<PendingPermission>,
    pub tool_view: Option<ToolView>,
    pub chat_row_msg: Vec<Option<usize>>,
    pub tool_index: HashMap<String, usize>,
    pub recent: Vec<(u64, u64)>,
    pub commands: Vec<(String, String)>,
    pub session_title: String,

    // UX : édition de l'input, historique, file d'attente, sélection souris
    pub cursor: usize,
    pub history: Vec<String>,
    pub history_idx: Option<usize>,
    pub queue: VecDeque<String>,
    pub sel: Option<Selection>,
    pub chat_inner: Rect,
    pub chat_view: Vec<String>,
    /// Compteur de position du transcript (« 42 / 120 lines »), affiché à
    /// droite de la bordure haute de l'input par `draw_input`.
    pub chat_counter: Option<String>,
    pub slash_sel: usize,

    // ACP : modes, modèles/providers, reprise de session
    pub modes: Vec<String>,
    pub model_options: Vec<(String, String)>,
    pub provider_options: Vec<(String, String)>,
    pub sessions: Vec<SessionEntry>,
    pub picker: Option<Picker>,
    pub replaying: bool,
    /// État courant mis de côté pendant un `session/load` (restauré si le chargement échoue).
    pub session_before_load: Option<(String, String, Vec<Msg>)>,
    // navigation : sessions (sidebar) & processus (panneau droit)
    pub want_resume_picker: bool,
    pub pending_delete: Option<String>,
    /// Zones cliquables des lignes de session : (ligne, x début, x fin, index).
    pub sessions_hit: Vec<(u16, u16, u16, usize)>,
    pub proc_hit: Vec<(u16, ProcTarget)>,
    /// Alt+B : sidebar droite masquée (la conversation occupe toute la largeur).
    pub sidebar_hidden: bool,

    // Sous-agents (summon.delegate) : PROCESSES -> focus -> input direct
    pub subagents: Vec<SubAgent>,
    pub subagent_focus: Option<SubAgentFocus>,
    /// zone cliquable « ← main » dans l'en-tête de la conversation
    pub subagent_back_hit: Option<(u16, u16, u16)>,
    /// rechargement périodique de la session du sous-agent pendant qu'il tourne
    pub refreshing_subagent: bool,
    pub refresh_backup: Vec<Msg>,
    /// rafraîchissement final en attente (overlay outil ouvert pendant la fin)
    pub pending_subagent_refresh: bool,
    pub subagent_refresh_due: u64,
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
            tok_hist: if demo {
                (0..40).map(|i| demo_rate(-(40 - i))).collect()
            } else {
                vec![0; 40]
            },
            tok_now: if demo { 40 } else { 0 },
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
                Todo { text: "Sidebar + animated header", done: true },
                Todo { text: "Wire goose through ACP", done: true },
                Todo { text: "Install the ~/.local/bin binary", done: true },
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
            pending_permissions: VecDeque::new(),
            tool_view: None,
            chat_row_msg: Vec::new(),
            tool_index: HashMap::new(),
            recent: Vec::new(),
            commands: Vec::new(),
            session_title: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_idx: None,
            queue: VecDeque::new(),
            sel: None,
            chat_inner: Rect::default(),
            chat_view: Vec::new(),
            chat_counter: None,
            slash_sel: 0,
            modes: Vec::new(),
            model_options: Vec::new(),
            provider_options: Vec::new(),
            sessions: Vec::new(),
            picker: None,
            replaying: false,
            session_before_load: None,
            want_resume_picker: false,
            pending_delete: None,
            sessions_hit: Vec::new(),
            proc_hit: Vec::new(),
            sidebar_hidden: false,
            subagents: Vec::new(),
            subagent_focus: None,
            subagent_back_hit: None,
            refreshing_subagent: false,
            refresh_backup: Vec::new(),
            pending_subagent_refresh: false,
            subagent_refresh_due: 0,
        };
        if demo {
            app.seed_transcript();
            app.seed_activity();
            app.start_reply(DEMO_PROMPTS[0]);
        } else {
            let txt = if acp::embedded() {
                format!("connecting to the embedded goose engine v{}…", acp::GOOSE_VERSION)
            } else {
                "connecting to `goose acp` (external)…".into()
            };
            app.activity.push(Activity {
                tick: 0,
                glyph: "◆",
                accent: Accent::Aqua,
                text: txt,
            });
        }
        app
    }

    fn seed_transcript(&mut self) {
        self.msgs.push(Msg {
            role: Role::System,
            text: "session #a3f9c2 started · provider ollama_cloud · model deepseek-v4.1-flash".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::User,
            text: "Hey Goose! Show me what you've got visually.".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Assistant,
            text: "## geezer — custom goose TUI\n\nA full-screen **ratatui TUI** for goose:\n- transcript scrolling up, anchored at the bottom\n- session / processes / activity sidebar\n- animated header cartouche (gradient, pulse, sparkline)\n- input at the bottom + `/commands` popup\n\nAll in a single Rust binary (~30 fps).".into(),
            tool: None,
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Tool,
            text: String::new(),
            tool: Some(ToolInfo {
                id: "demo-1".into(),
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
                file: None,
            }),
            streaming: false,
        });
        self.msgs.push(Msg {
            role: Role::Assistant,
            text: "The skeleton is in place. Starting the release build to make sure everything holds together:".into(),
            tool: None,
            streaming: false,
        });
    }

    fn seed_activity(&mut self) {
        self.activity.push(Activity {
            tick: 0,
            glyph: "◆",
            accent: Accent::Aqua,
            text: "session #a3f9c2 started".into(),
        });
        self.activity.push(Activity {
            tick: 1,
            glyph: "●",
            accent: Accent::Green,
            text: "extension developer loaded".into(),
        });
        self.activity.push(Activity {
            tick: 2,
            glyph: "●",
            accent: Accent::Green,
            text: "extension analyze loaded".into(),
        });
    }

    pub fn is_busy(&self) -> bool {
        self.stream_idx.is_some()
            || self.tool_idx.is_some()
            || self.prompt_in_flight
            || self.focused_subagent()
                .is_some_and(|a| a.status == SubAgentStatus::Running)
    }

    /// Sous-agent actuellement affiché dans le panneau principal.
    pub fn focused_subagent(&self) -> Option<&SubAgent> {
        let f = self.subagent_focus.as_ref()?;
        self.subagents.iter().find(|a| a.id == f.id)
    }

    /// Phase courante de l'agent : "perm" | "tool" | "stream" | "thinking" | "idle".
    pub fn phase(&self) -> &'static str {
        if !self.pending_permissions.is_empty() {
            "perm"
        } else if self.tool_idx.is_some() {
            "tool"
        } else if self.stream_idx.is_some() {
            "stream"
        } else if self.prompt_in_flight {
            "thinking"
        } else if self.replaying {
            "replay"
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
                id: "demo-shell".into(),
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
                file: None,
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
    // Édition de l'input (curseur = offset en octets, toujours sur un char)
    // ------------------------------------------------------------------

    pub fn input_insert(&mut self, text: &str) {
        let at = self.cursor.min(self.input.len());
        self.input.insert_str(at, text);
        self.cursor = at + text.len();
        self.history_idx = None;
        self.slash_sel = 0;
    }

    fn prev_boundary(&self, at: usize) -> usize {
        let mut i = at.min(self.input.len());
        if i == 0 {
            return 0;
        }
        i -= 1;
        while i > 0 && !self.input.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    pub fn input_backspace(&mut self) {
        let at = self.cursor.min(self.input.len());
        if at == 0 {
            return;
        }
        let p = self.prev_boundary(at);
        self.input.replace_range(p..at, "");
        self.cursor = p;
        self.history_idx = None;
    }

    pub fn input_delete(&mut self) {
        let at = self.cursor.min(self.input.len());
        if at >= self.input.len() {
            return;
        }
        let mut n = at + 1;
        while n < self.input.len() && !self.input.is_char_boundary(n) {
            n += 1;
        }
        self.input.replace_range(at..n, "");
        self.history_idx = None;
    }

    pub fn input_left(&mut self) {
        self.cursor = self.prev_boundary(self.cursor);
    }

    pub fn input_right(&mut self) {
        let at = self.cursor.min(self.input.len());
        if at >= self.input.len() {
            return;
        }
        let mut n = at + 1;
        while n < self.input.len() && !self.input.is_char_boundary(n) {
            n += 1;
        }
        self.cursor = n;
    }

    pub fn input_home(&mut self) {
        self.cursor = 0;
    }

    pub fn input_end(&mut self) {
        self.cursor = self.input.len();
    }

    /// Ctrl+U : efface du début jusqu'au curseur.
    pub fn input_kill_to_start(&mut self) {
        let at = self.cursor.min(self.input.len());
        self.input.replace_range(..at, "");
        self.cursor = 0;
        self.history_idx = None;
    }

    /// Ctrl+K : efface du curseur jusqu'à la fin de la ligne.
    pub fn input_kill_to_end(&mut self) {
        let at = self.cursor.min(self.input.len());
        let rest = &self.input[at..];
        let cut = rest.find('\n').map(|i| at + i).unwrap_or(self.input.len());
        self.input.replace_range(at..cut, "");
        self.history_idx = None;
    }

    /// Ctrl+W / Alt+Backspace : efface le mot précédent.
    pub fn input_kill_word(&mut self) {
        let at = self.cursor.min(self.input.len());
        if at == 0 {
            return;
        }
        let bytes = self.input.as_bytes();
        let mut i = at;
        while i > 0 && bytes[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        while i > 0 && !bytes[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        self.input.replace_range(i..at, "");
        self.cursor = i;
        self.history_idx = None;
    }

    pub fn input_set(&mut self, text: String) {
        self.cursor = text.len();
        self.input = text;
    }

    pub fn input_clear(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.history_idx = None;
        self.slash_sel = 0;
    }

    /// Flèche haut : entrée précédente de l'historique.
    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let next = match self.history_idx {
            None => self.history.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next);
        let txt = self.history[next].clone();
        self.input_set(txt);
    }

    /// Flèche bas : entrée suivante (ou vide après la dernière).
    pub fn history_next(&mut self) {
        let Some(i) = self.history_idx else {
            return;
        };
        if i + 1 < self.history.len() {
            self.history_idx = Some(i + 1);
            let txt = self.history[i + 1].clone();
            self.input_set(txt);
        } else {
            self.history_idx = None;
            self.input_clear();
        }
    }

    pub fn push_history(&mut self, text: &str) {
        if !text.trim().is_empty() && self.history.last().map(|s| s.as_str()) != Some(text) {
            self.history.push(text.to_string());
            if self.history.len() > 200 {
                self.history.remove(0);
            }
        }
        self.history_idx = None;
    }

    /// Commandes slash : celles fournies par goose + locales à geezer.
    pub fn slash_candidates(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .commands
            .iter()
            .map(|(name, desc)| {
                let cmd = if name.starts_with('/') {
                    name.clone()
                } else {
                    format!("/{name}")
                };
                (cmd, desc.clone())
            })
            .collect();
        let local = [
            ("/resume", "Resume a previous goose session"),
            ("/sessions", "Browse sessions (list)"),
            ("/model", "Change model"),
            ("/provider", "Change provider"),
            ("/clear", "Clear the conversation"),
            ("/new", "New session (welcome screen)"),
            ("/copy", "Copy the last reply to the clipboard"),
            ("/shortcut", "Show keyboard shortcuts"),
            ("/help", "Help and shortcuts"),
            ("/quit", "Quit geezer"),
        ];
        for (c, d) in local {
            if !out.iter().any(|(n, _)| n == c) {
                out.push((c.to_string(), d.to_string()));
            }
        }
        out
    }

    pub fn slash_matches(&self) -> Vec<(String, String)> {
        let typed = self.input.trim_start();
        self.slash_candidates()
            .into_iter()
            .filter(|(cmd, _)| cmd.starts_with(typed) || typed == "/")
            .collect()
    }

    pub fn handle_submit(&mut self, text: String) -> bool {
        // renvoie true si geezer doit quitter
        let t = text.trim().to_string();
        if t.is_empty() {
            return false;
        }
        self.push_history(&t);
        match t.as_str() {
            "/quit" | "/exit" | "/q" => return true,
            "/clear" => {
                self.msgs.clear();
                self.tool_view = None;
                self.stream_idx = None;
                self.tool_idx = None;
                self.tool_index.clear();
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "✦",
                    accent: Accent::Aqua,
                    text: "conversation cleared".into(),
                });
                return false;
            }
            "/copy" => {
                self.copy_last_reply();
                return false;
            }
            "/new" => {
                self.new_session();
                return false;
            }
            "/resume" | "/sessions" => {
                if self.real {
                    self.request_sessions(true);
                }
                return false;
            }
            "/model" => {
                if self.model_options.is_empty() {
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✗",
                        accent: Accent::Red,
                        text: "no models available (not connected?)".into(),
                    });
                } else {
                    let cur = self
                        .model_options
                        .iter()
                        .position(|(v, _)| v == &self.model)
                        .unwrap_or(0);
                    self.picker = Some(Picker { kind: PickerKind::Model, sel: cur });
                }
                return false;
            }
            "/provider" => {
                if self.provider_options.is_empty() {
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✗",
                        accent: Accent::Red,
                        text: "no providers available (not connected?)".into(),
                    });
                } else {
                    let cur = self
                        .provider_options
                        .iter()
                        .position(|(v, _)| v == &self.provider)
                        .unwrap_or(0);
                    self.picker = Some(Picker { kind: PickerKind::Provider, sel: cur });
                }
                return false;
            }
            "/shortcut" | "/help" => {
                self.msgs.push(Msg {
                    role: Role::System,
                    text: SHORTCUTS_HELP.into(),
                    tool: None,
                    streaming: false,
                });
                self.follow = true;
                self.scroll_back = 0;
                return false;
            }
            _ => {}
        }
        if self.real {
            self.begin_prompt(t);
        } else {
            self.start_reply(&t);
        }
        false
    }

    fn apply_config(&mut self, cfg: ConfigState) {
        if !cfg.modes.is_empty() {
            self.modes = cfg.modes;
        }
        if !cfg.mode_current.is_empty() {
            self.mode = cfg.mode_current;
        }
        if !cfg.provider_options.is_empty() {
            let changed = !cfg.provider_current.is_empty() && cfg.provider_current != self.provider;
            if !cfg.provider_current.is_empty() {
                self.provider = cfg.provider_current;
            }
            self.provider_options = cfg.provider_options;
            if changed {
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "◆",
                    accent: Accent::Aqua,
                    text: format!("provider → {}", self.provider),
                });
            }
        }
        if !cfg.model_options.is_empty() {
            let changed = !cfg.model_current.is_empty() && cfg.model_current != self.model;
            if !cfg.model_current.is_empty() {
                self.model = cfg.model_current;
            }
            self.model_options = cfg.model_options;
            if changed {
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "◆",
                    accent: Accent::Aqua,
                    text: format!("model → {}", self.model),
                });
            }
        }
    }

    /// Maj+Tab : cycle auto → approve → smart_approve.
    pub fn cycle_mode(&mut self) {
        let list: Vec<String> = if self.modes.is_empty() {
            vec!["auto".into(), "approve".into(), "smart_approve".into()]
        } else {
            self.modes.clone()
        };
        if list.is_empty() {
            return;
        }
        let cur = list.iter().position(|m| m == &self.mode).unwrap_or(0);
        let next = list[(cur + 1) % list.len()].clone();
        self.mode = next.clone();
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::SetMode(next.clone()));
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "⇥",
            accent: Accent::Aqua,
            text: format!("mode → {next}"),
        });
    }

    /// `/new` : abandonne la session courante et repart sur une session vierge
    /// (l'écran d'accueil est réaffiché tant que la conversation est vide).
    pub fn new_session(&mut self) {
        if let Some(f) = self.restore_parent_draft() {
            let sub_running = self
                .subagents
                .iter()
                .any(|a| a.status == SubAgentStatus::Running);
            if (f.parent_prompt_in_flight || sub_running) && !self.replaying {
                if let Some(tx) = &self.acp_tx {
                    let _ = tx.send(AcpCmd::CancelSession(self.session.clone()));
                }
            }
            self.replaying = false;
            self.refreshing_subagent = false;
            self.pending_subagent_refresh = false;
            self.refresh_backup.clear();
        }
        self.subagents.clear();
        self.session_before_load = None;
        let was_busy = self.is_busy() || !self.pending_permissions.is_empty();
        if was_busy {
            self.deny_all_permissions();
            self.queue.clear();
            if let Some(tx) = &self.acp_tx {
                let _ = tx.send(AcpCmd::Cancel);
            }
        }
        self.msgs.clear();
        self.tool_view = None;
        self.pending_permissions.clear();
        self.stream_idx = None;
        self.tool_idx = None;
        self.tool_index.clear();
        self.queue.clear();
        self.prompt_in_flight = false;
        self.replaying = false;
        self.session_before_load = None;
        self.session_title.clear();
        self.session = "…".into();
        self.turns = 0;
        self.thinking_tokens = 0;
        self.sel = None;
        self.follow = true;
        self.scroll_back = 0;
        if self.real {
            if let Some(tx) = &self.acp_tx {
                let _ = tx.send(AcpCmd::NewSession);
            }
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "✦",
            accent: Accent::Aqua,
            text: if was_busy {
                "turn cancelled — new session".into()
            } else {
                "new session".into()
            },
        });
    }

    pub fn request_sessions(&mut self, open_picker: bool) {
        self.want_resume_picker = open_picker;
        if !self.real {
            return;
        }
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::ListSessions);
        }
        if open_picker {
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "⌛",
                accent: Accent::Aqua,
                text: "loading goose sessions…".into(),
            });
        }
    }

    /// Ouvre directement le picker des sessions (clic sur l'en-tête de la carte SESSION).
    pub fn open_resume_picker(&mut self) {
        if self.sessions.is_empty() {
            self.request_sessions(true);
            return;
        }
        let cur = self
            .sessions
            .iter()
            .position(|s| s.id == self.session)
            .unwrap_or(0);
        self.picker = Some(Picker { kind: PickerKind::Resume, sel: cur });
    }

    /// Liste affichée dans la sidebar : sessions récentes, session courante en tête.
    pub fn sidebar_sessions(&self, max: usize) -> Vec<(bool, String, String)> {
        let mut out: Vec<(bool, String, String)> = Vec::new();
        let cur_in_list = self.sessions.iter().any(|s| s.id == self.session);
        if !cur_in_list && self.session != "…" {
            let t = if self.session_title.is_empty() {
                format!("session #{}", self.session)
            } else {
                self.session_title.clone()
            };
            out.push((true, t, self.session.clone()));
        }
        for s in &self.sessions {
            if out.len() >= max {
                break;
            }
            let is_cur = s.id == self.session;
            let title = if s.title.is_empty() { s.id.clone() } else { s.title.clone() };
            out.push((is_cur, title, s.id.clone()));
        }
        out
    }

    /// Outils en cours d'exécution (shells, sous-agents…) ou en attente de permission.
    pub fn running_tools(&self) -> Vec<(usize, &ToolInfo)> {
        self.msgs
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let t = m.tool.as_ref()?;
                // le `final_output` d'un sous-agent est instantané et sans intérêt
                // dans PROCESSES (son résultat est déjà la réponse du sous-agent)
                if t.name == "final_output" {
                    return None;
                }
                let pending = self.tool_pending_permission(&t.id);
                if t.status == ToolStatus::Running || pending {
                    Some((i, t))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Chemin de fichier raccourci pour l'affichage : relatif au cwd de la
    /// session affichée (sous-agent focalisé ou session principale), sinon `~/…`.
    fn shorten_tool_path(&self, path: &str) -> String {
        let cwd = match &self.subagent_focus {
            Some(f) => self
                .subagents
                .iter()
                .find(|a| a.id == f.id)
                .map(|a| a.cwd.clone())
                .unwrap_or_default(),
            None => self.main_cwd(),
        };
        shorten_path(path, &cwd)
    }

    /// Working directory de la session principale.
    fn main_cwd(&self) -> String {
        self.sessions
            .iter()
            .find(|s| s.id == self.session)
            .map(|s| s.cwd.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| self.cwd.clone())
    }

    fn reset_for_load(&mut self) {
        self.msgs.clear();
        self.tool_view = None;
        self.stream_idx = None;
        self.tool_idx = None;
        self.tool_index.clear();
        self.sel = None;
    }

    /// Quitte le focus sous-agent en récupérant le brouillon / la file / les
    /// permissions mis de côté pour la session principale.
    fn restore_parent_draft(&mut self) -> Option<SubAgentFocus> {
        let f = self.subagent_focus.take()?;
        self.input = f.parent_input.clone();
        self.cursor = f.parent_cursor.min(self.input.len());
        self.queue = f.parent_queue.clone();
        self.pending_permissions = f.parent_permissions.clone();
        self.history_idx = None;
        Some(f)
    }

    /// Clic sur un sous-agent dans PROCESSES : sa session remplace le panneau
    /// principal et l'input lui est adressé.
    pub fn focus_subagent(&mut self, id: &str) {
        let Some(sub) = self.subagents.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        if self.subagent_focus.as_ref().is_some_and(|f| f.id == id) {
            return;
        }
        let (parent_input, parent_cursor, parent_queue, parent_permissions, parent_prompt_in_flight, parent_follow, parent_scroll_back) =
            if let Some(f) = self.subagent_focus.take() {
                (
                    f.parent_input,
                    f.parent_cursor,
                    f.parent_queue,
                    f.parent_permissions,
                    f.parent_prompt_in_flight,
                    f.parent_follow,
                    f.parent_scroll_back,
                )
            } else {
                (
                    std::mem::take(&mut self.input),
                    self.cursor,
                    std::mem::take(&mut self.queue),
                    std::mem::take(&mut self.pending_permissions),
                    self.prompt_in_flight,
                    self.follow,
                    self.scroll_back,
                )
            };
        self.subagent_focus = Some(SubAgentFocus {
            id: id.to_string(),
            task: sub.task.clone(),
            parent_input,
            parent_cursor,
            parent_queue,
            parent_permissions,
            parent_prompt_in_flight,
            parent_follow,
            parent_scroll_back,
        });
        self.input_clear();
        self.history_idx = None;
        self.reset_for_load();
        self.replaying = true;
        self.refreshing_subagent = false;
        self.pending_subagent_refresh = false;
        self.prompt_in_flight = false;
        self.follow = true;
        self.scroll_back = 0;
        let cwd = sub.cwd.clone();
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::LoadSession {
                session_id: id.to_string(),
                cwd,
            });
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "↳",
            accent: Accent::Yellow,
            text: format!("sub-agent #{} · {}", id, truncate(&sub.task, 34)),
        });
    }

    /// Retour au process principal : recharge la session principale et restitue
    /// brouillon, file d'attente et permissions.
    pub fn return_to_main(&mut self) {
        // les permissions demandées pendant la vue sous-agent ne doivent pas être perdues
        let child_permissions: VecDeque<PendingPermission> =
            std::mem::take(&mut self.pending_permissions);
        let Some(f) = self.restore_parent_draft() else {
            self.pending_permissions = child_permissions;
            return;
        };
        for p in child_permissions {
            self.pending_permissions.push_back(p);
        }
        self.reset_for_load();
        self.replaying = true;
        self.refreshing_subagent = false;
        self.pending_subagent_refresh = false;
        self.prompt_in_flight = false;
        self.follow = f.parent_follow;
        self.scroll_back = f.parent_scroll_back;
        let cwd = self.main_cwd();
        let main = self.session.clone();
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::LoadSession {
                session_id: main,
                cwd,
            });
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "↩",
            accent: Accent::Aqua,
            text: "back to main session".into(),
        });
    }

    /// Recharge la session du sous-agent affiché (snapshot live pendant qu'il tourne).
    /// Renvoie true si le rechargement a été lancé.
    fn start_refresh_subagent(&mut self) -> bool {
        let Some(f) = &self.subagent_focus else {
            return false;
        };
        let sid = f.id.clone();
        if self.replaying || self.prompt_in_flight || self.tool_view.is_some() {
            return false;
        }
        self.pending_subagent_refresh = false;
        self.refresh_backup = std::mem::take(&mut self.msgs);
        self.reset_for_load();
        self.replaying = true;
        self.refreshing_subagent = true;
        let cwd = self
            .subagents
            .iter()
            .find(|a| a.id == sid)
            .map(|a| a.cwd.clone())
            .unwrap_or_else(|| self.main_cwd());
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::LoadSession {
                session_id: sid,
                cwd,
            });
        }
        true
    }

    /// Un sous-agent encore « Running » quand le tour parent se termine a été
    /// annulé (goose n'envoie pas de notice de fin pour une annulation).
    fn fail_running_subagents(&mut self) {
        let now = self.tick;
        let mut changed = false;
        for a in self.subagents.iter_mut() {
            if a.status == SubAgentStatus::Running {
                a.status = SubAgentStatus::Failed;
                a.finished_tick = Some(now);
                changed = true;
            }
        }
        if changed {
            self.activity.push(Activity {
                tick: now,
                glyph: "✗",
                accent: Accent::Red,
                text: "sub-agent stopped".into(),
            });
            if self.subagent_focus.is_some() {
                // laisse goose enregistrer l'état annulé, puis rafraîchit la vue
                self.pending_subagent_refresh = true;
                self.subagent_refresh_due = now + 30;
            }
        }
    }

    fn task_from_tool(t: &ToolInfo) -> String {
        if let Ok(v) = serde_json::from_str::<Value>(&t.args) {
            for key in ["instructions", "source", "resume"] {
                if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                    let s = s.trim();
                    if !s.is_empty() {
                        let first = s.lines().next().unwrap_or(s).trim();
                        return truncate(first, 44);
                    }
                }
            }
        }
        let a = t.args.trim();
        if a.is_empty() {
            "sub-agent".into()
        } else {
            truncate(a, 44)
        }
    }

    fn subagent_cwd_from_tool(args: &str, main_cwd: &str) -> String {
        if let Ok(v) = serde_json::from_str::<Value>(args) {
            if let Some(wd) = v.get("working_dir").and_then(|x| x.as_str()) {
                let p = if std::path::Path::new(wd).is_absolute() {
                    std::path::PathBuf::from(wd)
                } else {
                    std::path::Path::new(main_cwd).join(wd)
                };
                if let Ok(c) = std::fs::canonicalize(&p) {
                    return c.to_string_lossy().to_string();
                }
                return p.to_string_lossy().to_string();
            }
        }
        main_cwd.to_string()
    }

    /// Enregistre un sous-agent à partir du `_meta.goose.subagentSessionId`
    /// reçu sur la réponse de l'outil `delegate`.
    fn note_subagent_from_tool(&mut self, tool_id: &str, sid: &str) {
        let info = self
            .tool_index
            .get(tool_id)
            .and_then(|&idx| self.msgs.get(idx))
            .and_then(|m| m.tool.clone());
        if self.subagents.iter().any(|a| a.id == sid) {
            return;
        }
        let main_cwd = self.main_cwd();
        let task = info
            .as_ref()
            .map(Self::task_from_tool)
            .unwrap_or_else(|| "sub-agent".into());
        let cwd = info
            .as_ref()
            .map(|t| Self::subagent_cwd_from_tool(&t.args, &main_cwd))
            .unwrap_or_else(|| main_cwd.clone());
        let status = if self.replaying || !self.prompt_in_flight {
            // rejeu / session reprise : on ne sait pas s'il tourne encore
            SubAgentStatus::Done
        } else {
            SubAgentStatus::Running
        };
        self.subagents.push(SubAgent {
            id: sid.to_string(),
            task: task.clone(),
            tool_id: tool_id.to_string(),
            cwd,
            started_tick: self.tick,
            finished_tick: if status == SubAgentStatus::Running {
                None
            } else {
                Some(self.tick)
            },
            status,
        });
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "↳",
            accent: Accent::Yellow,
            text: format!("sub-agent #{} · {}", sid, truncate(&task, 32)),
        });
    }

    /// Notices goose « Running subagent … » / « Subagent … completed/failed ».
    fn handle_subagent_notice(&mut self, text: &str) {
        let text = text.trim();
        let (mut status, rest, mut task): (SubAgentStatus, &str, Option<String>) =
            if let Some(r) = text
                .strip_prefix("Running subagent ")
                .or_else(|| text.strip_prefix("Resuming subagent "))
            {
                (SubAgentStatus::Running, r, None)
            } else if let Some(r) = text.strip_prefix("Subagent ") {
                (SubAgentStatus::Done, r, None)
            } else {
                return;
            };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let id = parts.next().unwrap_or("").trim();
        if id.is_empty() {
            return;
        }
        let tail = parts.next().unwrap_or("").trim();
        if status == SubAgentStatus::Done {
            if tail.starts_with("failed") {
                status = SubAgentStatus::Failed;
            } else if !tail.starts_with("completed") {
                return;
            }
        } else if let Some(t) = tail
            .strip_prefix('(')
            .and_then(|t| t.strip_suffix(')'))
        {
            let t = t.trim();
            if !t.is_empty() {
                task = Some(truncate(t, 44));
            }
        }
        let focused = self.subagent_focus.as_ref().is_some_and(|f| f.id == id);
        let mut changed = false;
        if let Some(a) = self.subagents.iter_mut().find(|a| a.id == id) {
            if a.status != status {
                a.status = status;
                changed = true;
            }
            if status == SubAgentStatus::Running {
                a.started_tick = self.tick;
                a.finished_tick = None;
            } else if a.finished_tick.is_none() {
                a.finished_tick = Some(self.tick);
            }
            if let Some(t) = &task {
                if a.task.is_empty() || a.task == "sub-agent" || status == SubAgentStatus::Running {
                    a.task = t.clone();
                }
            }
        } else {
            let cwd = self.main_cwd();
            self.subagents.push(SubAgent {
                id: id.to_string(),
                task: task.clone().unwrap_or_else(|| "sub-agent".into()),
                tool_id: String::new(),
                cwd,
                started_tick: self.tick,
                finished_tick: if status == SubAgentStatus::Running {
                    None
                } else {
                    Some(self.tick)
                },
                status,
            });
            changed = true;
        }
        if focused {
            if let (Some(f), Some(t)) = (self.subagent_focus.as_mut(), &task) {
                if !t.is_empty() {
                    f.task = t.clone();
                }
            }
        }
        if changed {
            let text = match status {
                SubAgentStatus::Running => {
                    let label = self
                        .subagents
                        .iter()
                        .find(|a| a.id == id)
                        .map(|a| a.task.clone())
                        .unwrap_or_default();
                    format!("sub-agent #{} started · {}", id, truncate(&label, 30))
                }
                SubAgentStatus::Done => format!("sub-agent #{} completed", id),
                SubAgentStatus::Failed => format!("sub-agent #{} failed", id),
            };
            let (glyph, accent) = match status {
                SubAgentStatus::Running => ("↳", Accent::Yellow),
                SubAgentStatus::Done => ("✓", Accent::Green),
                SubAgentStatus::Failed => ("✗", Accent::Red),
            };
            self.activity.push(Activity {
                tick: self.tick,
                glyph,
                accent,
                text,
            });
        }
        if focused && status != SubAgentStatus::Running && !self.replaying {
            // récupère la fin du transcript puis envoie la file d'attente
            self.pending_subagent_refresh = true;
            self.subagent_refresh_due = 0;
            self.start_refresh_subagent();
        } else if focused {
            self.flush_queue();
        }
    }

    /// Charge une session (reprise) par id. Un tour en cours est annulé au
    /// passage : changer de session n'est jamais bloqué (plus de « tour en cours »).
    pub fn load_session_by_id(&mut self, id: &str, title: Option<String>) {
        let mut cancel_parent = false;
        if let Some(f) = self.restore_parent_draft() {
            let sub_running = self
                .subagents
                .iter()
                .any(|a| a.status == SubAgentStatus::Running);
            cancel_parent = f.parent_prompt_in_flight || sub_running;
            // on quitte la vue sous-agent : pas de snapshot « avant chargement »
            self.replaying = false;
            self.refreshing_subagent = false;
            self.session_before_load = None;
            self.msgs.clear();
            self.tool_view = None;
            self.stream_idx = None;
            self.tool_idx = None;
            self.tool_index.clear();
            self.pending_permissions.clear();
            self.queue.clear();
        }
        self.subagents.clear();
        self.refreshing_subagent = false;
        self.pending_subagent_refresh = false;
        self.refresh_backup.clear();
        if cancel_parent {
            if let Some(tx) = &self.acp_tx {
                let _ = tx.send(AcpCmd::CancelSession(self.session.clone()));
            }
        }
        let was_busy = self.is_busy() || !self.pending_permissions.is_empty();
        if was_busy {
            // abandonne proprement le tour courant avant de charger l'autre session
            self.deny_all_permissions();
            self.queue.clear();
            if let Some(tx) = &self.acp_tx {
                let _ = tx.send(AcpCmd::Cancel);
            }
        }
        let cwd = self
            .sessions
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.cwd.clone())
            .unwrap_or_else(|| self.cwd.clone());
        let title = title.or_else(|| {
            self.sessions
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.clone())
        });
        // garde l'état courant pour pouvoir y revenir si le chargement échoue
        if !self.replaying {
            self.session_before_load = Some((
                self.session.clone(),
                self.session_title.clone(),
                self.msgs.clone(),
            ));
        }
        self.msgs.clear();
        self.tool_view = None;
        self.pending_permissions.clear();
        self.stream_idx = None;
        self.tool_idx = None;
        self.tool_index.clear();
        self.queue.clear();
        self.prompt_in_flight = false;
        self.replaying = true;
        self.session = id.to_string();
        self.session_title = title.unwrap_or_default();
        self.follow = true;
        self.scroll_back = 0;
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::LoadSession {
                session_id: id.to_string(),
                cwd,
            });
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "⟲",
            accent: Accent::Aqua,
            text: if was_busy {
                format!("turn cancelled — resuming #{}…", id)
            } else {
                format!("resuming #{}…", id)
            },
        });
    }

    /// Alt+↑/↓ ou Alt+←/→ : session précédente / suivante, dans l'ordre exact de la sidebar.
    /// Depuis un sous-agent, on revient d'abord sur la session principale.
    pub fn cycle_session(&mut self, delta: i32) {
        if self.subagent_focus.is_some() {
            self.return_to_main();
            return;
        }
        let list = self.sidebar_sessions(self.sessions.len().saturating_add(1));
        if list.is_empty() {
            return;
        }
        let cur = list.iter().position(|(is_cur, _, _)| *is_cur).unwrap_or(0);
        let n = list.len() as i32;
        let next = ((cur as i32 + delta) % n + n) % n;
        let (_, title, id) = list[next as usize].clone();
        if id != self.session {
            self.load_session_by_id(&id, Some(title));
        }
    }

    pub fn switch_session_index(&mut self, idx: usize) {
        // l'index est celui de la liste sidebar (peut inclure la session courante en tête)
        let list = self.sidebar_sessions(self.sessions.len().saturating_add(1));
        if let Some((_, title, id)) = list.get(idx).cloned() {
            if id != self.session {
                self.load_session_by_id(&id, Some(title));
            } else if self.subagent_focus.is_some() {
                // clic sur la session principale marquée courante → retour au main
                self.return_to_main();
            }
        }
    }

    /// Supprime la session sélectionnée dans le picker /resume (touche d).
    pub fn delete_picked_session(&mut self) {
        let Some(p) = &self.picker else { return };
        if p.kind != PickerKind::Resume {
            return;
        }
        let items = self.picker_items_for(PickerKind::Resume);
        let Some((id, title, _)) = items.get(p.sel % items.len().max(1)).cloned() else {
            return;
        };
        if id == self.session {
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "✗",
                accent: Accent::Red,
                text: "cannot delete the current session".into(),
            });
            return;
        }
        self.pending_delete = Some(id.clone());
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::DeleteSession(id.clone()));
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "🗑",
            accent: Accent::Red,
            text: format!("deleting #{} ({})…", id, truncate(&title, 24)),
        });
        // reste dans le picker, retire l'élément localement
        self.sessions.retain(|s| s.id != id);
        if let Some(p) = self.picker.as_mut() {
            let n = self.sessions.len();
            if n == 0 {
                self.picker = None;
            } else {
                p.sel = p.sel.min(n - 1);
            }
        }
    }

    /// Tue / arrête l'outil affiché (overlay ou panneau processus).
    pub fn kill_tool(&mut self, msg_idx: usize) {
        let Some(m) = self.msgs.get(msg_idx) else { return };
        let Some(t) = m.tool.as_ref() else { return };
        let id = t.id.clone();
        let args = t.args.clone();
        let ext = t.ext.clone();
        let name = t.name.clone();
        let running = t.status == ToolStatus::Running;
        if self.tool_pending_permission(&id) {
            self.deny_permission_for(&id);
            return;
        }
        if !running {
            return;
        }
        if ext == "developer" && name == "shell" {
            let n = acp::kill_shell_processes(&args);
            let txt = if n > 0 {
                format!("⏹ shell killed ({} proc.): {}", n, truncate(&args, 36))
            } else {
                format!("⏹ could not find the process: {}", truncate(&args, 36))
            };
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "⏹",
                accent: Accent::Red,
                text: txt,
            });
        } else {
            // sous-agent / autre outil : annule le tour actif
            self.cancel_prompt();
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "⏹",
                accent: Accent::Red,
                text: format!("stop requested: {}", truncate(&args, 42)),
            });
        }
    }

    /// Refuse la demande de permission liée à cet outil (sans toucher aux autres).
    pub fn deny_permission_for(&mut self, tool_id: &str) {
        if let Some(pos) = self
            .pending_permissions
            .iter()
            .position(|p| p.tool_call_id == tool_id)
        {
            if pos == 0 {
                self.answer_permission('n');
            } else {
                // met la demande ciblée en tête puis refuse
                let p = self.pending_permissions.remove(pos).unwrap();
                self.pending_permissions.push_front(p);
                self.answer_permission('n');
            }
        }
    }

    pub fn viewed_tool_msg_idx(&self) -> Option<usize> {
        self.tool_view.as_ref().map(|tv| tv.msg_idx)
    }

    /// Ctrl+X : refuse les permissions en attente, sinon annule le tour en cours.
    pub fn stop_everything(&mut self) {
        if !self.pending_permissions.is_empty() {
            self.deny_all_permissions();
        } else if !self.demo && self.is_busy() {
            self.cancel_prompt();
        }
    }

    pub fn kill_viewed_tool(&mut self) {
        if let Some(idx) = self.viewed_tool_msg_idx() {
            self.kill_tool(idx);
        }
    }

    pub fn picker_items(&self) -> Vec<(String, String, String)> {
        // (clé, libellé, détail)
        let Some(p) = &self.picker else { return Vec::new() };
        match p.kind {
            PickerKind::Resume => self
                .sessions
                .iter()
                .map(|s| {
                    let date = s.updated.get(..16).unwrap_or(&s.updated).replace('T', " ");
                    let detail = format!("_{} · {} msg · {} · {}", s.id, s.messages, date, s.cwd);
                    (s.id.clone(), s.title.clone(), detail)
                })
                .collect(),
            PickerKind::Model => self
                .model_options
                .iter()
                .map(|(v, n)| (v.clone(), n.clone(), v.clone()))
                .collect(),
            PickerKind::Provider => self
                .provider_options
                .iter()
                .map(|(v, n)| (v.clone(), n.clone(), v.clone()))
                .collect(),
        }
    }

    pub fn picker_apply(&mut self) {
        let Some(p) = self.picker.take() else { return };
        let items = self.picker_items_for(p.kind);
        let Some((key, label, _)) = items.get(p.sel % items.len().max(1)).cloned() else {
            return;
        };
        match p.kind {
            PickerKind::Resume => {
                self.load_session_by_id(&key, Some(label));
            }
            PickerKind::Model => {
                if let Some(tx) = &self.acp_tx {
                    let _ = tx.send(AcpCmd::SetConfig {
                        config_id: "model".into(),
                        value: key,
                    });
                }
            }
            PickerKind::Provider => {
                if let Some(tx) = &self.acp_tx {
                    let _ = tx.send(AcpCmd::SetConfig {
                        config_id: "provider".into(),
                        value: key,
                    });
                }
            }
        }
    }

    fn picker_items_for(&self, kind: PickerKind) -> Vec<(String, String, String)> {
        match kind {
            PickerKind::Resume => self
                .sessions
                .iter()
                .map(|s| {
                    let date = s.updated.get(..16).unwrap_or(&s.updated).replace('T', " ");
                    let detail = format!("#{} · {} msg · {} · {}", s.id, s.messages, date, s.cwd);
                    (s.id.clone(), s.title.clone(), detail)
                })
                .collect(),
            PickerKind::Model => self
                .model_options
                .iter()
                .map(|(v, n)| (v.clone(), n.clone(), v.clone()))
                .collect(),
            PickerKind::Provider => self
                .provider_options
                .iter()
                .map(|(v, n)| (v.clone(), n.clone(), v.clone()))
                .collect(),
        }
    }

    pub fn copy_last_reply(&mut self) {
        let txt = self
            .msgs
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant && !m.text.trim().is_empty())
            .map(|m| m.text.clone());
        match txt {
            Some(t) => {
                copy_to_clipboard(&t);
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "⎘",
                    accent: Accent::Aqua,
                    text: format!("reply copied ({} chars)", t.chars().count()),
                });
            }
            None => {}
        }
    }

    /// Texte sélectionné à la souris dans la colonne conversation.
    pub fn selection_text(&self) -> Option<String> {
        let sel = self.sel?;
        let inner = self.chat_inner;
        if inner.width == 0 || inner.height == 0 || self.chat_view.is_empty() {
            return None;
        }
        let clamp = |p: (u16, u16)| -> (usize, usize) {
            let x = p.0.saturating_sub(inner.x).min(inner.width.saturating_sub(1)) as usize;
            let y = p.1.saturating_sub(inner.y).min(inner.height.saturating_sub(1)) as usize;
            (y, x)
        };
        let (mut r1, mut c1) = clamp(sel.anchor);
        let (mut r2, mut c2) = clamp(sel.cursor);
        if (r1, c1) > (r2, c2) {
            std::mem::swap(&mut r1, &mut r2);
            std::mem::swap(&mut c1, &mut c2);
        }
        let mut out: Vec<String> = Vec::new();
        for r in r1..=r2 {
            let Some(row) = self.chat_view.get(r) else { continue };
            let from = if r == r1 { c1 } else { 0 };
            let to = if r == r2 { Some(c2 + 1) } else { None };
            let s = slice_cols(row, from, to);
            out.push(s.trim_end().to_string());
        }
        let text = out.join("\n");
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }

    // ------------------------------------------------------------------
    // Mode réel : ACP (goose acp)
    // ------------------------------------------------------------------

    fn note_tokens(&mut self, chunk: &str) {
        let est = ((chunk.len() as f64) / 4.0).ceil().max(1.0) as u64;
        self.recent.push((self.tick, est));
    }

    pub fn begin_prompt(&mut self, text: String) {
        // Focus sous-agent : tant qu'il tourne (ou qu'on est en train de recharger
        // sa session), le message attend son tour au lieu d'être rejeté par ACP.
        let sub_busy = self.subagent_focus.is_some()
            && (self.replaying
                || self
                    .focused_subagent()
                    .is_some_and(|a| a.status == SubAgentStatus::Running));
        if self.prompt_in_flight || sub_busy {
            self.queue.push_back(text.clone());
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "…",
                accent: Accent::Subtext,
                text: if self.subagent_focus.is_some() && !self.prompt_in_flight {
                    format!("queued for sub-agent: {}", truncate(&text, 40))
                } else {
                    format!("queued: {}", truncate(&text, 40))
                },
            });
            return;
        }
        self.turns += 1;
        self.thinking_tokens = 0;
        self.msgs.push(Msg {
            role: Role::User,
            text: text.clone(),
            tool: None,
            streaming: false,
        });
        self.follow = true;
        self.scroll_back = 0;
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "✉",
            accent: Accent::Orange,
            text: if self.subagent_focus.is_some() {
                format!("→ sub-agent: {}", truncate(&text, 40))
            } else {
                format!("user: {}", truncate(&text, 48))
            },
        });
        self.send_prompt_now(text);
    }

    fn send_prompt_now(&mut self, text: String) {
        self.prompt_in_flight = true;
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::Prompt(text));
        }
    }

    /// Envoie le prochain message en file d'attente si la cible est libre.
    fn flush_queue(&mut self) {
        if self.queue.is_empty() || self.prompt_in_flight || self.replaying {
            return;
        }
        if self.subagent_focus.is_some()
            && self
                .focused_subagent()
                .is_some_and(|a| a.status == SubAgentStatus::Running)
        {
            return;
        }
        if let Some(next) = self.queue.pop_front() {
            self.begin_prompt(next);
        }
    }

    fn busy_sending(&self) -> bool {
        self.prompt_in_flight
    }

    pub fn cancel_prompt(&mut self) {
        self.deny_all_permissions();
        self.queue.clear();
        if let Some(tx) = &self.acp_tx {
            if self.subagent_focus.is_some()
                && self
                    .focused_subagent()
                    .is_some_and(|a| a.status == SubAgentStatus::Running)
            {
                // le sous-agent tourne dans le tour de la session parente :
                // annuler la session parente arrête le sous-agent
                let _ = tx.send(AcpCmd::CancelSession(self.session.clone()));
                self.fail_running_subagents();
            } else {
                let _ = tx.send(AcpCmd::Cancel);
            }
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "■",
            accent: Accent::Red,
            text: "cancel requested".into(),
        });
    }

    /// Répond à la première demande de permission en attente (touche y / a / n).
    pub fn answer_permission(&mut self, key: char) {
        let Some(p) = self.pending_permissions.pop_front() else {
            return;
        };
        let pick = p
            .options
            .iter()
            .find(|(id, name, kind)| {
                let hay = format!("{id} {name} {kind}").to_lowercase();
                match key {
                    'y' => hay.contains("allow_once") || (hay.contains("allow") && !hay.contains("always")),
                    'a' => hay.contains("always") && hay.contains("allow"),
                    _ => hay.contains("reject_once") || (hay.contains("reject") && !hay.contains("always")),
                }
            })
            .or_else(|| {
                // fallback : y/a → premier allow, n → premier reject
                p.options.iter().find(|(id, name, kind)| {
                    let hay = format!("{id} {name} {kind}").to_lowercase();
                    if key == 'n' {
                        hay.contains("reject") || hay.contains("deny")
                    } else {
                        hay.contains("allow")
                    }
                })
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
        if !self.pending_permissions.is_empty() {
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "✋",
                accent: Accent::Yellow,
                text: format!("{} permission request(s) still pending", self.pending_permissions.len()),
            });
        }
    }

    /// Refuse toutes les demandes de permission en attente.
    pub fn deny_all_permissions(&mut self) {
        while !self.pending_permissions.is_empty() {
            self.answer_permission('n');
        }
    }

    pub fn pending_permission(&self) -> Option<&PendingPermission> {
        self.pending_permissions.front()
    }

    pub fn tool_pending_permission(&self, tool_id: &str) -> bool {
        self.pending_permissions
            .iter()
            .any(|p| !p.tool_call_id.is_empty() && p.tool_call_id == tool_id)
    }

    // ------------------------------------------------------------------
    // Détail d'un outil (navigation dans la sortie complète)
    // ------------------------------------------------------------------

    pub fn open_tool_view(&mut self, msg_idx: usize) {
        if let Some(m) = self.msgs.get(msg_idx) {
            if m.tool.is_some() {
                self.tool_view = Some(ToolView { msg_idx, scroll: 0 });
            }
        }
    }

    pub fn open_last_tool(&mut self) {
        if let Some(idx) = self
            .msgs
            .iter()
            .rposition(|m| m.role == Role::Tool && m.tool.is_some())
        {
            self.open_tool_view(idx);
        }
    }

    pub fn close_tool_view(&mut self) {
        self.tool_view = None;
    }

    pub fn scroll_tool_view(&mut self, delta: i32) {
        if let Some(tv) = self.tool_view.as_mut() {
            if delta >= 0 {
                tv.scroll = tv.scroll.saturating_add(delta as usize);
            } else {
                tv.scroll = tv.scroll.saturating_sub((-delta) as usize);
            }
        }
    }

    pub fn viewed_tool(&self) -> Option<&ToolInfo> {
        let tv = self.tool_view.as_ref()?;
        self.msgs.get(tv.msg_idx)?.tool.as_ref()
    }

    /// Ouvre le détail du tool affiché sur cette ligne du chat (clic souris).
    pub fn open_tool_at_row(&mut self, row_y: u16) -> bool {
        if row_y < self.chat_inner.y {
            return false;
        }
        let r = (row_y - self.chat_inner.y) as usize;
        if let Some(Some(idx)) = self.chat_row_msg.get(r).copied() {
            if let Some(m) = self.msgs.get(idx) {
                if m.tool.is_some() {
                    self.open_tool_view(idx);
                    return true;
                }
            }
        }
        false
    }

    pub fn handle_acp(&mut self, ev: AcpEvent) {
        match ev {
            AcpEvent::Ready(info) => {
                self.session = info.session_id;
                self.model = info.model;
                self.provider = info.provider;
                self.mode = info.mode;
                let txt = if acp::embedded() {
                    format!("connected to goose v{} · {} · {}", acp::GOOSE_VERSION, self.provider, self.model)
                } else {
                    format!("connected to goose (external) · {} · {}", self.provider, self.model)
                };
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "◆",
                    accent: Accent::Aqua,
                    text: txt,
                });
                self.request_sessions(false);
            }
            AcpEvent::Title(t) => {
                if self.subagent_focus.is_none() {
                    self.session_title = t;
                }
            }
            AcpEvent::Notice { session: _, text } => {
                self.handle_subagent_notice(&text);
            }
            AcpEvent::Commands(cmds) => {
                self.commands = cmds;
            }
            AcpEvent::Thought(t) => {
                if !self.replaying {
                    self.note_tokens(&t);
                    self.thinking_tokens += ((t.len() as f64) / 4.0).ceil().max(1.0) as u64;
                }
            }
            AcpEvent::Text(t) => {
                if !self.replaying {
                    self.note_tokens(&t);
                }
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
            AcpEvent::ToolCall { id, title, ext, tool, command, file } => {
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                // write/edit : chemin relatif au cwd courant pour un rendu propre
                let file = file.map(|mut f| {
                    f.path = self.shorten_tool_path(&f.path);
                    f
                });
                let args = match &file {
                    Some(f) => f.path.clone(),
                    None => command.unwrap_or_else(|| title.clone()),
                };
                self.msgs.push(Msg {
                    role: Role::Tool,
                    text: String::new(),
                    tool: Some(ToolInfo {
                        id: id.clone(),
                        ext,
                        name: tool,
                        args,
                        output: Vec::new(),
                        status: ToolStatus::Running,
                        started_tick: self.tick,
                        eta_ticks: 0,
                        duration_ms: 0,
                        file,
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
            AcpEvent::ToolUpdate { id, status, output, live, subagent } => {
                if let Some(sid) = subagent {
                    self.note_subagent_from_tool(&id, &sid);
                }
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
                                if t.output.len() > 1000 {
                                    let start = t.output.len() - 1000;
                                    t.output = t.output[start..].to_vec();
                                }
                                t.status = ToolStatus::Done;
                                t.duration_ms = if self.replaying {
                                    0
                                } else {
                                    (self.tick.saturating_sub(t.started_tick)) * 33
                                };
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
                                if t.output.len() > 1000 {
                                    let start = t.output.len() - 1000;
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
                            text: if ok { "tool done".into() } else { "tool failed".into() },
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
                if self.subagent_focus.is_none() {
                    // un sous-agent encore marqué « running » à la fin du tour parent
                    // a été annulé (pas de notice de fin dans ce cas)
                    self.fail_running_subagents();
                }
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                self.tokens_in += input;
                self.tokens_out += output;
                let txt = if stop_reason == "cancelled" {
                    "turn cancelled".to_string()
                } else {
                    format!("end of turn · {output} tok out")
                };
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "✦",
                    accent: Accent::Purple,
                    text: txt,
                });
                self.request_sessions(false);
                self.flush_queue();
            }
            AcpEvent::Permission {
                id,
                title,
                tool_call_id,
                command,
                options,
                session,
            } => {
                // Demande provenant d'un tour qu'on vient d'abandonner (changement
                // de session) : on refuse tout de suite au lieu de laisser un modal.
                // En vue sous-agent, les demandes du sous-agent sont forwardées sur
                // la session parente : on les accepte aussi.
                let focused_id = self.subagent_focus.as_ref().map(|f| f.id.clone());
                let relevant = match &focused_id {
                    Some(fid) => {
                        session.is_empty() || session == *fid || session == self.session
                    }
                    None => session.is_empty() || session == self.session,
                };
                let stale = if focused_id.is_some() {
                    !relevant || (self.replaying && !self.refreshing_subagent)
                } else {
                    !relevant || self.replaying || !self.prompt_in_flight
                };
                if stale {
                    let pick = options
                        .iter()
                        .find(|(_, _, kind)| {
                            let k = kind.to_lowercase();
                            k.contains("reject") || k.contains("deny")
                        })
                        .or_else(|| options.last())
                        .map(|(oid, _, _)| oid.clone());
                    if let Some(option_id) = pick {
                        if let Some(tx) = &self.acp_tx {
                            let _ = tx.send(AcpCmd::Permission { id, option_id });
                        }
                    }
                    return;
                }
                let n = self.pending_permissions.len() + 1;
                self.pending_permissions.push_back(PendingPermission {
                    id,
                    title: title.clone(),
                    tool_call_id,
                    command,
                    options,
                });
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "✋",
                    accent: Accent::Yellow,
                    text: format!(
                        "permission requested ({n} pending): {}",
                        truncate(&title, 34)
                    ),
                });
                // bip + reprend le suivi pour être sûr que l'utilisateur voie la demande
                let mut out = std::io::stdout();
                let _ = out.write_all(b"\x07");
                let _ = out.flush();
                self.follow = true;
                self.scroll_back = 0;
            }
            AcpEvent::UserText(t) => {
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                let append = matches!(self.msgs.last(), Some(m) if m.role == Role::User && m.streaming);
                if append {
                    if let Some(m) = self.msgs.last_mut() {
                        m.text.push_str(&t);
                    }
                } else {
                    self.msgs.push(Msg {
                        role: Role::User,
                        text: t,
                        tool: None,
                        streaming: true,
                    });
                }
            }
            AcpEvent::Config(cfg) => self.apply_config(cfg),
            AcpEvent::Sessions(list) => {
                self.sessions = list;
                if self.want_resume_picker {
                    self.want_resume_picker = false;
                    if self.sessions.is_empty() {
                        self.activity.push(Activity {
                            tick: self.tick,
                            glyph: "✗",
                            accent: Accent::Red,
                            text: "no sessions to resume".into(),
                        });
                    } else {
                        let cur = self
                            .sessions
                            .iter()
                            .position(|s| s.id == self.session)
                            .unwrap_or(0);
                        self.picker = Some(Picker { kind: PickerKind::Resume, sel: cur });
                    }
                }
            }
            AcpEvent::SessionDeleted(_) => {
                if let Some(id) = self.pending_delete.take() {
                    self.sessions.retain(|s| s.id != id);
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "🗑",
                        accent: Accent::Red,
                        text: format!("session #{} deleted", id),
                    });
                }
                self.request_sessions(false);
            }
            AcpEvent::ReplayDone => {
                let refresh = self.refreshing_subagent;
                self.refreshing_subagent = false;
                self.refresh_backup.clear();
                self.replaying = false;
                self.session_before_load = None;
                self.prompt_in_flight = false;
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                for m in self.msgs.iter_mut() {
                    m.streaming = false;
                }
                self.tool_idx = None;
                if !refresh {
                    self.follow = true;
                    self.scroll_back = 0;
                    if self.subagent_focus.is_none() {
                        self.activity.push(Activity {
                            tick: self.tick,
                            glyph: "⟲",
                            accent: Accent::Aqua,
                            text: format!("session #{} resumed", self.session),
                        });
                        self.request_sessions(false);
                    }
                }
                // messages mis en file pendant le rejeu / pendant que le sous-agent tournait
                self.flush_queue();
            }
            AcpEvent::Error(e) => {
                self.prompt_in_flight = false;
                if self.refreshing_subagent {
                    // simple rafraîchissement du sous-agent : on restaure l'écran précédent
                    self.refreshing_subagent = false;
                    self.pending_subagent_refresh = false;
                    self.replaying = false;
                    if self.msgs.is_empty() {
                        self.msgs = std::mem::take(&mut self.refresh_backup);
                    }
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✗",
                        accent: Accent::Red,
                        text: truncate(&e, 44),
                    });
                    return;
                }
                let failed_child_load = self.subagent_focus.is_some() && self.replaying;
                self.replaying = false;
                // échec de session/load : on revient sur la session précédente
                if let Some((sid, title, msgs)) = self.session_before_load.take() {
                    self.session = sid;
                    self.session_title = title;
                    if msgs.len() > self.msgs.len() {
                        self.msgs = msgs;
                    }
                }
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
                if failed_child_load {
                    // impossible de charger la session du sous-agent : retour au main
                    self.return_to_main();
                } else if self.subagent_focus.is_none() && !self.replaying {
                    self.fail_running_subagents();
                }
            }
        }
    }

    pub fn advance(&mut self) {
        self.tick += 1;

        // Vue sous-agent pendant qu'il tourne : on recharge sa session toutes
        // les ~0,8 s (le serveur ACP ne streame pas les sous-agents en direct).
        if !self.demo && self.subagent_focus.is_some() && !self.replaying {
            let running = self
                .focused_subagent()
                .is_some_and(|a| a.status == SubAgentStatus::Running);
            if self.pending_subagent_refresh
                && self.tick >= self.subagent_refresh_due
                && !self.prompt_in_flight
                && self.tool_view.is_none()
            {
                self.start_refresh_subagent();
            } else if running
                && self.tick % 24 == 0
                && !self.prompt_in_flight
                && self.tool_view.is_none()
            {
                self.start_refresh_subagent();
            }
        }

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
                        text: "reply finished".into(),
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
                        text: format!("shell tool finished in {:.1}s", dur as f32 / 1000.0),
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

#[cfg(test)]
mod subagent_tests {
    use super::*;

    fn demo_app() -> App {
        App::new(Theme::terminal(), true, false, DotStyle::Mix)
    }

    #[test]
    fn notice_creates_and_completes_subagent() {
        let mut app = demo_app();
        app.handle_subagent_notice("Running subagent 20261224_70 (Research the API)");
        let a = app
            .subagents
            .iter()
            .find(|a| a.id == "20261224_70")
            .expect("subagent created");
        assert_eq!(a.status, SubAgentStatus::Running);
        assert_eq!(a.task, "Research the API");
        app.handle_subagent_notice("Subagent 20261224_70 completed\n\n{\"summary\":\"ok\"}");
        let a = app.subagents.iter().find(|a| a.id == "20261224_70").unwrap();
        assert_eq!(a.status, SubAgentStatus::Done);
        assert!(a.finished_tick.is_some());
        app.handle_subagent_notice("Subagent 20261224_71 failed: boom");
        let a = app.subagents.iter().find(|a| a.id == "20261224_71").unwrap();
        assert_eq!(a.status, SubAgentStatus::Failed);
    }

    #[test]
    fn focus_and_return_restore_parent_draft() {
        let mut app = demo_app();
        app.subagents.push(SubAgent {
            id: "sub-1".into(),
            task: "Do things".into(),
            tool_id: "tool-1".into(),
            cwd: "/tmp".into(),
            started_tick: 0,
            finished_tick: Some(1),
            status: SubAgentStatus::Done,
        });
        app.input_set("draft for main".into());
        app.queue.push_back("queued for main".into());
        app.focus_subagent("sub-1");
        assert!(app.subagent_focus.is_some());
        assert!(app.input.is_empty());
        assert!(app.queue.is_empty());
        assert!(app.msgs.is_empty());
        app.input_set("draft for sub".into());
        app.return_to_main();
        assert!(app.subagent_focus.is_none());
        assert_eq!(app.input, "draft for main");
        assert_eq!(app.queue.len(), 1);
        assert_eq!(app.queue.front().unwrap(), "queued for main");
    }

    #[test]
    fn prompt_while_subagent_running_is_queued() {
        let mut app = demo_app();
        app.real = true;
        app.subagents.push(SubAgent {
            id: "sub-1".into(),
            task: "Do things".into(),
            tool_id: "tool-1".into(),
            cwd: "/tmp".into(),
            started_tick: 0,
            finished_tick: None,
            status: SubAgentStatus::Running,
        });
        app.focus_subagent("sub-1");
        app.replaying = false;
        app.begin_prompt("hello sub".into());
        assert!(app.queue.contains(&"hello sub".to_string()));
        assert!(app.msgs.is_empty(), "queued message is not shown twice");
    }
}

/// Raccourcit un chemin pour l'affichage : relatif à `cwd` s'il en fait
/// partie, sinon relatif au home (`~/…`), sinon tel quel.
pub fn shorten_path(path: &str, cwd: &str) -> String {
    let p = path.trim_end_matches('/');
    let c = cwd.trim_end_matches('/');
    if !c.is_empty() {
        if p == c {
            return ".".to_string();
        }
        if let Some(rest) = p.strip_prefix(&format!("{c}/")) {
            return rest.to_string();
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let h = home.trim_end_matches('/');
        if let Some(rest) = p.strip_prefix(&format!("{h}/")) {
            return format!("~/{rest}");
        }
    }
    p.to_string()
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


/// Découpe une ligne écran par colonnes d'affichage : [from, to).
fn slice_cols(row: &str, from: usize, to: Option<usize>) -> String {
    use unicode_width::UnicodeWidthChar;
    let mut out = String::new();
    let mut col = 0usize;
    for ch in row.chars() {
        let w = UnicodeWidthChar::width(ch).unwrap_or(1).max(1);
        if col >= from && to.map(|t| col < t).unwrap_or(true) {
            out.push(ch);
        }
        col += w;
        if let Some(t) = to {
            if col >= t {
                break;
            }
        }
    }
    out
}

fn b64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Copie dans le presse-papier système : OSC 52 (kitty, ghostty, wezterm, tmux…)
/// + `wl-copy` en secours si dispo.
pub fn copy_to_clipboard(text: &str) {
    let seq = format!("\x1b]52;c;{}\x07", b64(text.as_bytes()));
    let mut out = std::io::stdout();
    let _ = out.write_all(seq.as_bytes());
    let _ = out.flush();
    // secours Wayland : wl-copy lit stdin en arrière-plan
    if let Ok(mut child) = std::process::Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // ne pas attendre : wl-copy reste résident pour servir le clipboard
    }
}
