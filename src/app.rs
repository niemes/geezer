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
const SHORTCUTS_HELP: &str = "Entrée envoyer · Maj+Entrée/Ctrl+J nouvelle ligne · Tab compléter / · ↑↓ historique · Maj+Tab mode · Alt+↑↓ ou Alt+←→ changer de session (ou clic dans SESSIONS) · Alt+B masquer/afficher la sidebar · PgUp/PgDn ou molette défiler · glisser souris = sélectionner/copier · clic boîte d'outil ou Ctrl+O = détail complet (↑↓ défiler, x tuer l'outil, s arrêter le tour) · panneau PROCESSUS = shells/sous-agents en cours (clic = détail) · Ctrl+X stop · Ctrl+Y copier la réponse · Ctrl+C annuler / quitter";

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
    pub sessions_hit: Vec<(u16, usize)>,
    pub proc_hit: Vec<(u16, usize)>,
    /// Alt+B : sidebar droite masquée (la conversation occupe toute la largeur).
    pub sidebar_hidden: bool,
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
        };
        if demo {
            app.seed_transcript();
            app.seed_activity();
            app.start_reply(DEMO_PROMPTS[0]);
        } else {
            let txt = if acp::embedded() {
                format!("connexion au moteur goose embarqué v{}…", acp::GOOSE_VERSION)
            } else {
                "connexion à `goose acp` (externe)…".into()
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
            ("/resume", "Reprendre une session goose précédente"),
            ("/sessions", "Naviguer entre les sessions (liste)"),
            ("/model", "Changer de modèle"),
            ("/provider", "Changer de provider"),
            ("/clear", "Effacer la conversation"),
            ("/new", "Nouvelle session (écran d'accueil)"),
            ("/copy", "Copier la dernière réponse dans le presse-papier"),
            ("/shortcut", "Afficher les raccourcis clavier"),
            ("/help", "Aide et raccourcis"),
            ("/quit", "Quitter geezer"),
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
                    text: "conversation effacée".into(),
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
                        text: "aucun modèle disponible (pas connecté ?)".into(),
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
                        text: "aucun provider disponible (pas connecté ?)".into(),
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
                    text: format!("modèle → {}", self.model),
                });
            }
        }
    }

    /// Maj+Tab : cycle auto → approve → smart_approve (comme Claude Code).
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
                "tour annulé — nouvelle session".into()
            } else {
                "nouvelle session".into()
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
                text: "chargement des sessions goose…".into(),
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
                let pending = self.tool_pending_permission(&t.id);
                if t.status == ToolStatus::Running || pending {
                    Some((i, t))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Charge une session (reprise) par id. Un tour en cours est annulé au
    /// passage : changer de session n'est jamais bloqué (plus de « tour en cours »).
    pub fn load_session_by_id(&mut self, id: &str, title: Option<String>) {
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
                format!("tour annulé — reprise de #{}…", id)
            } else {
                format!("reprise de #{}…", id)
            },
        });
    }

    /// Alt+↑/↓ ou Alt+←/→ : session précédente / suivante, dans l'ordre exact de la sidebar.
    pub fn cycle_session(&mut self, delta: i32) {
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
                text: "impossible de supprimer la session en cours".into(),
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
            text: format!("suppression de #{} ({})…", id, truncate(&title, 24)),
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
                format!("⏹ shell tué ({} proc.) : {}", n, truncate(&args, 36))
            } else {
                format!("⏹ impossible de trouver le processus : {}", truncate(&args, 36))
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
                text: format!("arrêt demandé : {}", truncate(&args, 42)),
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
                    text: format!("réponse copiée ({} car.)", t.chars().count()),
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
        if self.prompt_in_flight {
            self.queue.push_back(text.clone());
            self.activity.push(Activity {
                tick: self.tick,
                glyph: "…",
                accent: Accent::Subtext,
                text: format!("en file d'attente : {}", truncate(&text, 40)),
            });
            return;
        }
        self.activity.push(Activity {
            tick: self.tick,
            glyph: "✉",
            accent: Accent::Orange,
            text: format!("user: {}", truncate(&text, 48)),
        });
        self.send_prompt_now(text);
    }

    fn send_prompt_now(&mut self, text: String) {
        self.prompt_in_flight = true;
        if let Some(tx) = &self.acp_tx {
            let _ = tx.send(AcpCmd::Prompt(text));
        }
    }

    fn busy_sending(&self) -> bool {
        self.prompt_in_flight
    }

    pub fn cancel_prompt(&mut self) {
        self.deny_all_permissions();
        self.queue.clear();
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
                text: format!("encore {} demande(s) de permission", self.pending_permissions.len()),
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
                    format!("connecté à goose v{} · {} · {}", acp::GOOSE_VERSION, self.provider, self.model)
                } else {
                    format!("connecté à goose (externe) · {} · {}", self.provider, self.model)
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
                self.session_title = t;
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
            AcpEvent::ToolCall { id, title, ext, tool, command } => {
                if let Some(idx) = self.stream_idx.take() {
                    self.msgs[idx].streaming = false;
                }
                self.msgs.push(Msg {
                    role: Role::Tool,
                    text: String::new(),
                    tool: Some(ToolInfo {
                        id: id.clone(),
                        ext,
                        name: tool,
                        args: command.unwrap_or_else(|| title.clone()),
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
                self.request_sessions(false);
                if let Some(next) = self.queue.pop_front() {
                    self.activity.push(Activity {
                        tick: self.tick,
                        glyph: "✉",
                        accent: Accent::Orange,
                        text: format!("file → {}", truncate(&next, 44)),
                    });
                    self.send_prompt_now(next);
                }
            }
            AcpEvent::Permission {
                id,
                title,
                tool_call_id,
                command,
                options,
            } => {
                // Demande provenant d'un tour qu'on vient d'abandonner (changement
                // de session) : on refuse tout de suite au lieu de laisser un modal.
                if self.replaying || !self.prompt_in_flight {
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
                        "permission demandée ({n} en attente) : {}",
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
                            text: "aucune session à reprendre".into(),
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
                        text: format!("session #{} supprimée", id),
                    });
                }
                self.request_sessions(false);
            }
            AcpEvent::ReplayDone => {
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
                self.follow = true;
                self.scroll_back = 0;
                self.activity.push(Activity {
                    tick: self.tick,
                    glyph: "⟲",
                    accent: Accent::Aqua,
                    text: format!("session #{} reprise", self.session),
                });
                self.request_sessions(false);
            }
            AcpEvent::Error(e) => {
                self.prompt_in_flight = false;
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
