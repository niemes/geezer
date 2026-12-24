#![allow(dead_code)]
//! geezer — custom goose TUI (ANSI, suit le thème du terminal).
//!
//! Modes :
//!   geezer                                 -> TUI live sur le moteur goose embarqué (in-process)
//!   geezer --demo                          -> TUI live en mode démo (transcript simulé)
//!   geezer --snapshot out.svg --tick 90    -> rendu headless (TestBackend) -> SVG
mod acp;
mod app;
mod git;
mod palette;
mod snapshot;
mod theme;
mod ui;

use std::io;
use std::time::Duration;

use crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::execute;
use crossterm::style::Print;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend, TestBackend};

use app::{App, DotStyle, ProcTarget};
use palette::Palette;
use theme::Theme;

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut snapshot_path: Option<String> = None;
    let mut tick: u64 = 90;
    let mut cols: u16 = 140;
    let mut rows: u16 = 42;
    let mut style = DotStyle::Mix;
    let mut palette_name: Option<String> = None;
    let mut demo = false;
    let mut welcome = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--snapshot" => {
                i += 1;
                snapshot_path = args.get(i).cloned();
            }
            "--tick" => {
                i += 1;
                tick = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(90);
            }
            "--cols" => {
                i += 1;
                cols = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(140);
            }
            "--rows" => {
                i += 1;
                rows = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(42);
            }
            "--style" => {
                i += 1;
                style = args
                    .get(i)
                    .and_then(|v| DotStyle::parse(v))
                    .unwrap_or(DotStyle::Mix);
            }
            "--demo" => {
                demo = true;
            }
            "--welcome" => {
                welcome = true;
            }
            "--palette" => {
                i += 1;
                palette_name = args.get(i).cloned();
            }
            "--help" | "-h" => {
                println!("geezer 0.1 — custom goose TUI");
                println!(
                    "  geezer                                   live TUI — embedded goose engine v{} (in-process)",
                    acp::GOOSE_VERSION
                );
                println!("                                           GEEZER_EXTERNAL_GOOSE=1 = `goose acp` subprocess");
                println!("  geezer --demo                            live TUI in demo mode");
                println!("  geezer --snapshot out.svg [--tick N]     headless SVG render");
                println!("  geezer --snapshot out.svg --welcome      headless render of the welcome screen");
                println!("  options: --cols 140 --rows 42");
                println!("           --style mix|blocks|braille|stipple|density");
                println!("               mix (default) = braille charts + density gauges/loadings");
                println!("           --palette <theme>  (Omarchy theme used to resolve ANSI colors in the snapshot;");
                println!("                               default: current Omarchy theme)");
                return Ok(());
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(path) = snapshot_path {
        return run_snapshot(&path, tick, cols, rows, style, palette_name, welcome);
    }
    run_live(style, demo)
}

fn run_snapshot(
    path: &str,
    tick: u64,
    cols: u16,
    rows: u16,
    style: DotStyle,
    palette_name: Option<String>,
    welcome: bool,
) -> io::Result<()> {
    let pal = Palette::load(palette_name.as_deref());
    let th = Theme::terminal();
    // --welcome : conversation vide → écran d'accueil (logo oie + corne)
    let mut app = if welcome {
        App::new(th, false, false, style)
    } else {
        App::new(th, true, false, style)
    };
    for _ in 0..tick {
        app.advance();
    }
    let backend = TestBackend::new(cols, rows);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::draw(f, &mut app)).unwrap();
    let svg = snapshot::buffer_to_svg(terminal.backend().buffer(), &pal);
    std::fs::write(path, svg)?;
    println!(
        "snapshot written: {path} ({cols}x{rows}, tick {tick}, ANSI palette: {} #{:02x}{:02x}{:02x})",
        pal.name, pal.bg.0, pal.bg.1, pal.bg.2
    );
    Ok(())
}

fn run_live(style: DotStyle, demo: bool) -> io::Result<()> {
    let th = Theme::terminal();
    let mut app = App::new(th, demo, true, style);

    let rx = if demo {
        None
    } else {
        let cwd = std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| ".".into());
        app.cwd = cwd.clone();
        let (tx, rx) = acp::start(&cwd);
        app.acp_tx = Some(tx);
        Some(rx)
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        // souris : clic + drag + molette, sans le mode « motion » (1003) qui génère
        // des événements à chaque mouvement du pointeur
        Print("\x1b[?1000h\x1b[?1002h\x1b[?1006h")
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, &mut app, rx.as_ref());

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        Print("\x1b[?1006l\x1b[?1002l\x1b[?1000l"),
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;
    res
}

fn event_loop<B: Backend<Error = io::Error>>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    rx: Option<&std::sync::mpsc::Receiver<acp::AcpEvent>>,
) -> io::Result<()> {
    const FRAME: Duration = Duration::from_millis(33); // ~30 fps, horloge fixe
    let mut quit = false;
    let mut dirty = true;
    let mut last_tick = std::time::Instant::now() - FRAME;
    while !quit {
        // événements du backend ACP
        if let Some(rx) = rx {
            while let Ok(ev) = rx.try_recv() {
                app.handle_acp(ev);
                dirty = true;
            }
        }

        // Horloge fixe : advance() seulement quand 33 ms se sont écoulées.
        // Indépendant des événements clavier/souris → bouger la souris ou moletter
        // n'accélère plus les animations (helix, spinner, débit…).
        if last_tick.elapsed() >= FRAME {
            app.advance();
            last_tick = std::time::Instant::now();
            dirty = true;
        }
        if dirty {
            terminal.draw(|f| ui::draw(f, app))?;
            dirty = false;
        }

        // attend un événement, mais se réveille au plus tard à la prochaine frame
        let wait = FRAME
            .saturating_sub(last_tick.elapsed())
            .min(Duration::from_millis(10))
            .max(Duration::from_millis(1));
        if event::poll(wait)? {
            // draine tous les événements en attente
            loop {
                match event::read()? {
                    Event::Paste(text) => {
                        // collage : garde les retours à la ligne (Maj+Entrée / Ctrl+J pour en taper)
                        let clean = text.replace("\r\n", "\n").replace('\r', "\n");
                        app.input_insert(&clean);
                    }
                    Event::Mouse(m) => handle_mouse(app, m),
                    Event::Key(key) => {
                        if key.kind == KeyEventKind::Press && handle_key(app, key) {
                            quit = true;
                        }
                    }
                    _ => {}
                }
                if !event::poll(Duration::from_millis(0))? {
                    break;
                }
            }
            dirty = true;
        }
    }
    Ok(())
}

/// Traite une touche ; renvoie true si geezer doit quitter.
fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // réponse à une demande de permission
    if app.pending_permission().is_some() {
        match key.code {
            KeyCode::Char(c @ ('y' | 'a' | 'n')) => {
                app.answer_permission(c);
                return false;
            }
            KeyCode::Char('c') if ctrl => {
                app.answer_permission('n');
                return false;
            }
            _ => {}
        }
    }

    // détail d'un outil ouvert ? (modal scrollable + tuer/arrêter)
    if app.tool_view.is_some() {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => app.scroll_tool_view(-1),
            KeyCode::Down | KeyCode::Char('j') => app.scroll_tool_view(1),
            KeyCode::PageUp | KeyCode::Char('b') => app.scroll_tool_view(-10),
            KeyCode::PageDown | KeyCode::Char(' ') => app.scroll_tool_view(10),
            KeyCode::Home | KeyCode::Char('g') => {
                if let Some(tv) = app.tool_view.as_mut() {
                    tv.scroll = 0;
                }
            }
            KeyCode::End | KeyCode::Char('G') => app.scroll_tool_view(100000),
            KeyCode::Char('x') | KeyCode::Char('K') => app.kill_viewed_tool(),
            KeyCode::Char('s') | KeyCode::Char('S') => app.stop_everything(),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => app.close_tool_view(),
            KeyCode::Char('o') if ctrl => app.close_tool_view(),
            _ => {}
        }
        return false;
    }

    // picker (sessions / modèles / providers) ouvert ?
    if app.picker.is_some() {
        let n = app.picker_items().len();
        match key.code {
            KeyCode::Up => {
                if let Some(p) = app.picker.as_mut() {
                    p.sel = (p.sel + n.saturating_sub(1)) % n.max(1);
                }
            }
            KeyCode::Down => {
                if let Some(p) = app.picker.as_mut() {
                    p.sel = (p.sel + 1) % n.max(1);
                }
            }
            KeyCode::PageUp => {
                if let Some(p) = app.picker.as_mut() {
                    p.sel = p.sel.saturating_sub(8);
                }
            }
            KeyCode::PageDown => {
                if let Some(p) = app.picker.as_mut() {
                    p.sel = (p.sel + 8).min(n.saturating_sub(1));
                }
            }
            KeyCode::Enter => app.picker_apply(),
            KeyCode::Char('d') | KeyCode::Delete => app.delete_picked_session(),
            KeyCode::Esc | KeyCode::Char('q') => app.picker = None,
            _ => {}
        }
        return false;
    }

    let slash_open = app.input.starts_with('/');
    match key.code {
        KeyCode::Char('c') if ctrl => {
            if !app.demo && app.is_busy() {
                app.cancel_prompt();
            } else {
                return true;
            }
        }
        KeyCode::Char('b') if alt => app.sidebar_hidden = !app.sidebar_hidden,
        KeyCode::Char('x') if ctrl => app.stop_everything(),
        KeyCode::Char('y') if ctrl => app.copy_last_reply(),
        KeyCode::Char('o') if ctrl => app.open_last_tool(),
        KeyCode::Char('a') if ctrl => app.input_home(),
        KeyCode::Char('e') if ctrl => app.input_end(),
        KeyCode::Char('u') if ctrl => app.input_kill_to_start(),
        KeyCode::Char('k') if ctrl => app.input_kill_to_end(),
        KeyCode::Char('w') if ctrl => app.input_kill_word(),
        KeyCode::Char('j') if ctrl => app.input_insert("\n"),
        KeyCode::Char('d') if ctrl => {
            if app.input.is_empty() {
                return true;
            } else {
                app.input_delete();
            }
        }
        // Tab : complète la commande slash sélectionnée
        KeyCode::Tab if slash_open => {
            let m = app.slash_matches();
            if let Some((cmd, _)) = m.get(app.slash_sel % m.len().max(1)) {
                let cmd = cmd.clone();
                app.input_set(cmd);
            }
        }
        KeyCode::BackTab if slash_open => {
            let m = app.slash_matches();
            if !m.is_empty() {
                app.slash_sel = (app.slash_sel + m.len() - 1) % m.len();
            }
        }
        KeyCode::BackTab => app.cycle_mode(),
        KeyCode::Esc => {
            if app.pending_permission().is_some() {
                app.answer_permission('n');
            } else if app.sel.is_some() {
                app.sel = None;
            } else if !app.input.is_empty() {
                app.input_clear();
            } else if app.subagent_focus.is_some() {
                // retour naturel au process principal depuis un sous-agent
                app.return_to_main();
            } else if !app.demo && app.is_busy() {
                app.cancel_prompt();
            } else {
                return true;
            }
        }
        KeyCode::Enter => {
            if shift || alt {
                app.input_insert("\n");
            } else {
                let text = app.input.clone();
                if !text.trim().is_empty() {
                    app.input_clear();
                    return app.handle_submit(text);
                }
            }
        }
        KeyCode::Up => {
            // Alt+↑/↓ change de session même avec du texte dans l'input
            // (contrairement à Alt+←/→ qui reste la navigation par mot).
            if alt {
                app.cycle_session(-1);
            } else if slash_open {
                let m = app.slash_matches();
                if !m.is_empty() {
                    app.slash_sel = (app.slash_sel + m.len() - 1) % m.len();
                }
            } else {
                app.history_prev();
            }
        }
        KeyCode::Down => {
            if alt {
                app.cycle_session(1);
            } else if slash_open {
                let m = app.slash_matches();
                if !m.is_empty() {
                    app.slash_sel = (app.slash_sel + 1) % m.len();
                }
            } else {
                app.history_next();
            }
        }
        KeyCode::Left => {
            if alt && app.input.is_empty() {
                app.cycle_session(-1);
            } else if ctrl || alt {
                app.cursor = prev_word_boundary(&app.input, app.cursor);
            } else {
                app.input_left();
            }
        }
        KeyCode::Right => {
            if alt && app.input.is_empty() {
                app.cycle_session(1);
            } else {
                app.input_right();
            }
        }
        KeyCode::Home => app.input_home(),
        KeyCode::End => app.input_end(),
        KeyCode::Backspace => {
            if alt || ctrl {
                app.input_kill_word();
            } else {
                app.input_backspace();
            }
        }
        KeyCode::Delete => app.input_delete(),
        KeyCode::PageUp => {
            app.follow = false;
            app.scroll_back = app.scroll_back.saturating_add(6);
        }
        KeyCode::PageDown => {
            app.scroll_back = app.scroll_back.saturating_sub(6);
            if app.scroll_back == 0 {
                app.follow = true;
            }
        }
        KeyCode::Char(ch) => app.input_insert(&ch.to_string()),
        _ => {}
    }
    false
}

fn prev_word_boundary(s: &str, at: usize) -> usize {
    let bytes = s.as_bytes();
    let mut i = at.min(s.len());
    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    while i > 0 && !bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

fn handle_mouse(app: &mut App, m: crossterm::event::MouseEvent) {
    // overlay détail outil : molette = scroll, clic = fermer
    if app.tool_view.is_some() {
        match m.kind {
            MouseEventKind::ScrollUp => app.scroll_tool_view(-3),
            MouseEventKind::ScrollDown => app.scroll_tool_view(3),
            MouseEventKind::Down(MouseButton::Left) => app.close_tool_view(),
            _ => {}
        }
        return;
    }
    if matches!(m.kind, MouseEventKind::Moved) {
        return;
    }
    match m.kind {
        MouseEventKind::ScrollUp => {
            app.follow = false;
            app.scroll_back = app.scroll_back.saturating_add(3);
        }
        MouseEventKind::ScrollDown => {
            app.scroll_back = app.scroll_back.saturating_sub(3);
            if app.scroll_back == 0 {
                app.follow = true;
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            // clic sur une session dans la sidebar → changer de session
            // (clic sur l'en-tête / l'id de la session courante → picker des sessions)
            if let Some(&(_, _, _, idx)) = app
                .sessions_hit
                .iter()
                .find(|(y, x0, x1, _)| *y == m.row && m.column >= *x0 && m.column < *x1)
            {
                if idx == usize::MAX {
                    app.open_resume_picker();
                } else {
                    app.switch_session_index(idx);
                }
                return;
            }
            // clic sur le badge « ← main » de l'en-tête → retour au process principal
            if let Some((y, x0, x1)) = app.subagent_back_hit {
                if m.row == y && m.column >= x0 && m.column < x1 {
                    app.return_to_main();
                    return;
                }
            }
            // clic dans PROCESSES : sous-agent → focus, « main » → retour, outil → détail
            if let Some((_, target)) = app.proc_hit.iter().find(|(y, _)| *y == m.row).cloned() {
                match target {
                    ProcTarget::Tool(mi) => app.open_tool_view(mi),
                    ProcTarget::SubAgent(id) => app.focus_subagent(&id),
                    ProcTarget::Main => app.return_to_main(),
                }
                return;
            }
            let p = (m.column, m.row);
            let inner = app.chat_inner;
            let inside = p.0 >= inner.x
                && p.0 < inner.x + inner.width
                && p.1 >= inner.y
                && p.1 < inner.y + inner.height;
            if inside {
                // clic sur une boîte d'outil → détail complet
                if app.open_tool_at_row(m.row) {
                    app.sel = None;
                    return;
                }
                app.sel = Some(crate::app::Selection { anchor: p, cursor: p });
            } else {
                app.sel = None;
            }
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if let Some(mut sel) = app.sel {
                let inner = app.chat_inner;
                sel.cursor = (
                    m.column.clamp(inner.x, inner.x + inner.width.saturating_sub(1)),
                    m.row.clamp(inner.y, inner.y + inner.height.saturating_sub(1)),
                );
                app.sel = Some(sel);
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            if let Some(sel) = app.sel {
                // une sélection nulle = simple clic : on efface
                if sel.anchor == sel.cursor {
                    app.sel = None;
                    return;
                }
                app.sel = Some(sel);
                if let Some(text) = app.selection_text() {
                    app::copy_to_clipboard(&text);
                    let lines = text.lines().count();
                    app.activity.push(app::Activity {
                        tick: app.tick,
                        glyph: "⎘",
                        accent: app::Accent::Aqua,
                        text: format!(
                            "copied {} line{} ({} chars)",
                            lines,
                            if lines > 1 { "s" } else { "" },
                            text.chars().count()
                        ),
                    });
                }
                app.sel = None;
            }
        }
        _ => {}
    }
}
