<p align="center">
  <img src="logo.svg" alt="geezer — a goose with a unicorn horn, in a rainbow ANSI gradient" width="480">
</p>

<h1 align="center">geezer</h1>

<p align="center"><em>A terminal UI for <a href="https://github.com/aaif-goose/goose">goose</a>.</em></p>

<p align="center">
  <img src="preview.png" alt="geezer screenshot" width="820">
</p>

**geezer** is a single Rust binary with the goose engine compiled in — no `goose` subprocess and no separate `goose` install needed. It reads your existing goose config and sessions (`~/.config/goose`, `~/.local/share/goose`), so sessions are shared with `goose`. The UI is 100% ANSI colors and follows your terminal theme.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/niemes/geezer/main/install.sh | bash
```

The script installs missing prerequisites (Rust, git, C toolchain), builds the release binary, and symlinks `geezer` into `~/.local/bin`.

Manual install:

```bash
git clone https://github.com/niemes/geezer.git ~/Projects/geezer
cd ~/Projects/geezer
cargo build --release
ln -sf ~/Projects/geezer/target/release/geezer ~/.local/bin/geezer
```

## Usage

```bash
cd ~/Projects/some-project
geezer              # live TUI (uses your goose config)
geezer --demo       # demo mode, no provider needed
geezer --help       # all flags
```

The current working directory is the workspace.

## Basics

- **Type**: `Enter` sends · `Shift+Enter` / `Ctrl+J` newline · `↑↓` history · `/` slash commands (`/model`, `/provider`, `/resume`, `/sessions`, `/new`, `/clear`, `/copy`, `/help`, `/quit`).
- **Sessions**: click a session in the SESSION panel, or `Alt+↑/↓` (and `Alt+←/→` when the input is empty).
- **Sub-agents**: when goose delegates to a sub-agent (`summon.delegate`), it shows up in `PROCESSES` with a live status. Click it to replace the main panel with the sub-agent's session (clearly marked `SUB-AGENT`); your messages go straight to that sub-agent (they queue while it is still running and are sent as soon as it finishes). Return to the main process with `Esc`, the clickable `← main (Esc)` badge, the `main` row in `PROCESSES`, or by clicking the main session in the `SESSION` panel.
- **Sidebar**: `Alt+B` shows/hides it.
- **Scroll & copy**: `PgUp`/`PgDn` or mouse wheel; drag in the conversation to copy.
- **Tools & permissions**: click a tool box or `Ctrl+O` for full output; in approval mode answer `y` allow / `a` always / `n` deny.
- **Stop / exit**: `Ctrl+C` cancels the turn, or quits when idle. `Esc` closes popups, clears input, cancels, then quits.

## Development

```bash
scripts/bump-goose.sh v1.65.0   # update the embedded goose tag and rebuild
./target/release/geezer --snapshot out/snap.svg --tick 90   # headless SVG snapshot
```

Since `~/.local/bin/geezer` is a symlink to `target/release/geezer`, rebuilds are live immediately. Set `GEEZER_EXTERNAL_GOOSE=1` to use an external `goose acp` subprocess instead.

## License

Apache-2.0 (geezer and goose).
