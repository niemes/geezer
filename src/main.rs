#![allow(dead_code)]
//! geezer — custom goose TUI : UI hybride Claude Code × SuperSeedr (ANSI, suit le thème du terminal).
//!
//! Modes :
//!   geezer                                 -> TUI live branché sur le vrai goose (`goose acp`)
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
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::execute;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend, TestBackend};

use app::{App, DotStyle};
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
            "--palette" => {
                i += 1;
                palette_name = args.get(i).cloned();
            }
            "--help" | "-h" => {
                println!("geezer 0.1 — custom goose TUI (Claude Code × SuperSeedr)");
                println!("  geezer                                   TUI live (vrai goose via ACP)");
                println!("  geezer --demo                            TUI live en mode démo");
                println!("  geezer --snapshot out.svg [--tick N]     rendu headless en SVG");
                println!("  options: --cols 140 --rows 42");
                println!("           --style mix|blocks|braille|stipple|density");
                println!("               mix (défaut) = charts en braille + gauges/loadings en densité");
                println!("           --palette <theme>  (thème Omarchy pour résoudre les couleurs ANSI du snapshot ;");
                println!("                               défaut : thème Omarchy courant)");
                return Ok(());
            }
            _ => {}
        }
        i += 1;
    }

    if let Some(path) = snapshot_path {
        return run_snapshot(&path, tick, cols, rows, style, palette_name);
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
) -> io::Result<()> {
    let pal = Palette::load(palette_name.as_deref());
    let th = Theme::terminal();
    let mut app = App::new(th, true, false, style);
    for _ in 0..tick {
        app.advance();
    }
    let backend = TestBackend::new(cols, rows);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| ui::draw(f, &mut app)).unwrap();
    let svg = snapshot::buffer_to_svg(terminal.backend().buffer(), &pal);
    std::fs::write(path, svg)?;
    println!(
        "snapshot écrit: {path} ({cols}x{rows}, tick {tick}, palette ANSI: {} #{:02x}{:02x}{:02x})",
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
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, &mut app, rx.as_ref());

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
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
    let mut quit = false;
    while !quit {
        // événements du backend ACP
        if let Some(rx) = rx {
            while let Ok(ev) = rx.try_recv() {
                app.handle_acp(ev);
            }
        }

        terminal.draw(|f| ui::draw(f, app))?;
        app.advance();

        if event::poll(Duration::from_millis(33))? {
            match event::read()? {
                Event::Paste(text) => {
                    // collage : garde les retours à la ligne (Maj+Entrée / Ctrl+J pour en taper)
                    let clean = text.replace("\r\n", "\n").replace('\r', "\n");
                    app.input_insert(&clean);
                }
                Event::Mouse(m) => handle_mouse(app, m),
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    // réponse à une demande de permission
                    if app.pending_permission().is_some() {
                        match key.code {
                            KeyCode::Char(c @ ('y' | 'a' | 'n')) => {
                                app.answer_permission(c);
                                continue;
                            }
                            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                app.answer_permission('n');
                                continue;
                            }
                            _ => {}
                        }
                    }
                    // détail d'un outil ouvert ? (modal scrollable)
                    if app.tool_view.is_some() {
                        match key.code {
                            KeyCode::Up | KeyCode::Char('k') => app.scroll_tool_view(-1),
                            KeyCode::Down | KeyCode::Char('j') => app.scroll_tool_view(1),
                            KeyCode::PageUp | KeyCode::Char('b') => app.scroll_tool_view(-10),
                            KeyCode::PageDown | KeyCode::Char(' ') => app.scroll_tool_view(10),
                            KeyCode::Home | KeyCode::Char('g') => {
                                if let Some(tv) = app.tool_view.as_mut() { tv.scroll = 0; }
                            }
                            KeyCode::End | KeyCode::Char('G') => app.scroll_tool_view(100000),
                            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => app.close_tool_view(),
                            KeyCode::Char('o') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                app.close_tool_view()
                            }
                            _ => {}
                        }
                        continue;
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
                            KeyCode::Esc | KeyCode::Char('q') => app.picker = None,
                            _ => {}
                        }
                        continue;
                    }
                    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                    let alt = key.modifiers.contains(KeyModifiers::ALT);
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    let slash_open = app.input.starts_with('/');

                    match key.code {
                        KeyCode::Char('c') if ctrl => {
                            if !app.demo && app.is_busy() {
                                app.cancel_prompt();
                            } else {
                                quit = true;
                            }
                        }
                        KeyCode::Char('y') if ctrl => {
                            app.copy_last_reply();
                        }
                        KeyCode::Char('o') if ctrl => {
                            app.open_last_tool();
                        }
                        KeyCode::Char('a') if ctrl => app.input_home(),
                        KeyCode::Char('e') if ctrl => app.input_end(),
                        KeyCode::Char('u') if ctrl => app.input_kill_to_start(),
                        KeyCode::Char('k') if ctrl => app.input_kill_to_end(),
                        KeyCode::Char('w') if ctrl => app.input_kill_word(),
                        KeyCode::Char('j') if ctrl => app.input_insert("\n"),
                        KeyCode::Char('d') if ctrl => {
                            if app.input.is_empty() {
                                quit = true;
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
                            } else if !app.demo && app.is_busy() {
                                app.cancel_prompt();
                            } else {
                                quit = true;
                            }
                        }
                        KeyCode::Enter => {
                            if shift || alt {
                                app.input_insert("\n");
                            } else {
                                let text = app.input.clone();
                                if !text.trim().is_empty() {
                                    app.input_clear();
                                    quit = app.handle_submit(text);
                                }
                            }
                        }
                        KeyCode::Up => {
                            if slash_open {
                                let m = app.slash_matches();
                                if !m.is_empty() {
                                    app.slash_sel = (app.slash_sel + m.len() - 1) % m.len();
                                }
                            } else {
                                app.history_prev();
                            }
                        }
                        KeyCode::Down => {
                            if slash_open {
                                let m = app.slash_matches();
                                if !m.is_empty() {
                                    app.slash_sel = (app.slash_sel + 1) % m.len();
                                }
                            } else {
                                app.history_next();
                            }
                        }
                        KeyCode::Left => {
                            if ctrl || alt {
                                // mot précédent
                                app.cursor = prev_word_boundary(&app.input, app.cursor);
                            } else {
                                app.input_left();
                            }
                        }
                        KeyCode::Right => app.input_right(),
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
                }
                _ => {}
            }
        }
    }
    Ok(())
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
                            "copié {} ligne{} ({} car.)",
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
