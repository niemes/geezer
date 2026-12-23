//! État de l'app + source de données simulée ("demo").
//!
//! Dans le fork goose, ce module est remplacé par un adaptateur qui consomme
//! le flux `AgentEvent` (oi_kit_agent::events::AgentEvent) du vrai agent.
use std::collections::VecDeque;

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

    pub session: &'static str,
    pub provider: &'static str,
    pub model: &'static str,
    pub cwd: &'static str,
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
    pub mode: &'static str,
    pub git: GitInfo,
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
            session: "a3f9c2",
            provider: "ollama_cloud",
            model: "deepseek-v4.1-flash",
            cwd: "~/Projects/goose-tui",
            context_used: 12_430,
            context_limit: 32_768,
            tokens_in: 4_812,
            tokens_out: 1_204,
            cost_usd: 0.0031,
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
                Todo { text: "Brancher AgentEvent", done: false },
                Todo { text: "Thèmes TOML SuperSeedr", done: false },
            ],
            started_tick: 0,
            effort: 4,
            effort_label: "high",
            thinking_tokens: 0,
            thinking_enabled: true,
            turns: 0,
            cache_hit: 42,
            mode: "smart_approve",
            git: git::detect(),
        };
        app.seed_transcript();
        app.seed_activity();
        if demo {
            app.start_reply(DEMO_PROMPTS[0]);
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
                args: "$ ls -la ~/Projects/goose-tui".into(),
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
        self.stream_idx.is_some() || self.tool_idx.is_some()
    }

    /// Phase courante de l'agent : "tool" | "stream" | "idle".
    pub fn phase(&self) -> &'static str {
        if self.tool_idx.is_some() {
            "tool"
        } else if self.stream_idx.is_some() {
            "stream"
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
                args: "$ cargo build --release -p goose-tui".into(),
                output: vec![
                    "   Compiling ratatui v0.30.2".into(),
                    "   Compiling goose-tui v0.1.0".into(),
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

    pub fn advance(&mut self) {
        self.tick += 1;

        // Streaming mot par mot (1 mot tous les 2 ticks).
        if self.tick % 2 == 0 {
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

        // Fin du tool simulé.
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

        // Débit instantané + historique.
        self.tok_now = if self.is_busy() { demo_rate(self.tick as i64) } else { 0 };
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
