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

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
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
    terminal.draw(|f| ui::draw(f, &app)).unwrap();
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
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = event_loop(&mut terminal, &mut app, rx.as_ref());

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

fn event_loop<B: Backend<Error = io::Error>>(
    terminal: &mut Terminal<B>,
    app: &mut App,
    rx: Option<&std::sync::mpsc::Receiver<acp::AcpEvent>>,
) -> io::Result<()> {
    loop {
        // événements du backend ACP
        if let Some(rx) = rx {
            while let Ok(ev) = rx.try_recv() {
                app.handle_acp(ev);
            }
        }

        terminal.draw(|f| ui::draw(f, app))?;
        app.advance();

        if event::poll(Duration::from_millis(33))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                // réponse à une demande de permission
                if app.pending_permission.is_some() {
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
                match key.code {
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if !app.demo && app.is_busy() {
                            app.cancel_prompt();
                        } else {
                            break;
                        }
                    }
                    KeyCode::Esc => {
                        if !app.input.is_empty() {
                            app.input.clear();
                        } else if !app.demo && app.is_busy() {
                            app.cancel_prompt();
                        } else {
                            break;
                        }
                    }
                    KeyCode::Enter => {
                        let text = app.input.trim().to_string();
                        if !text.is_empty() {
                            app.input.clear();
                            if app.real {
                                app.begin_prompt(text);
                            } else {
                                app.start_reply(&text);
                            }
                        }
                    }
                    KeyCode::Backspace => {
                        app.input.pop();
                    }
                    KeyCode::Char(ch) => {
                        app.input.push(ch);
                    }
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
                    KeyCode::End => {
                        app.scroll_back = 0;
                        app.follow = true;
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
