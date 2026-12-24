<p align="center">
  <img src="logo.svg" alt="geezer — a goose with a unicorn horn, in a rainbow ANSI gradient" width="540">
</p>

<h1 align="center">geezer</h1>

<p align="center"><em>A custom terminal UI for <a href="https://github.com/aaif-goose/goose">goose</a> — a streaming transcript, an input box at the bottom, and a sidebar that shows what the agent is actually doing.</em></p>

<p align="center">
  <img src="preview.png" alt="geezer screenshot" width="820">
  <br>
  <sub>Demo mode, current theme (a gruvbox variant is in <code>preview-gruvbox.png</code>).</sub>
</p>

## What is a geezer, exactly?

**geezer** is a terminal UI for [goose](https://github.com/aaif-goose/goose) (the open-source AI agent).
It's not a wrapper that shells out to `goose`: the goose engine (crates `goose` / `oi-kit-*`) is
**compiled right into the binary** and runs **in the same process** as the UI. Under the hood it starts
goose's ACP server on an internal tokio runtime, exposed over a Unix socket, using the exact same
JSON-RPC protocol as `goose acp`. No `goose` subprocess is spawned at startup, and the `goose` binary
is **not required** to use geezer anymore.

It eats **your existing goose config** — same provider, same models, same extensions, same
`~/.config/goose/config.yaml`, same sessions in `~/.local/share/goose/sessions/sessions.db`.
Sessions created in geezer show up in `goose`, and vice versa. Your goose keeps its stuff.

Built with ratatui 0.30 + crossterm 0.29 as a single Rust binary (~80 MB, goose engine included).
Every color is an ANSI palette slot, so the UI follows your terminal theme.

### Updating the embedded goose

The engine is pinned by a git tag in `Cargo.toml` (`aaif-goose/goose`):

```bash
scripts/bump-goose.sh v1.65.0     # bumps the tag + GOOSE_VERSION, then rebuilds
# or by hand: edit the tag in Cargo.toml, then `cargo build --release`
```

Since `~/.local/bin/geezer` is a symlink to `target/release/geezer`, the new build is live
immediately. Want to compare against an external goose (the legacy `goose acp` subprocess mode)?
Run `GEEZER_EXTERNAL_GOOSE=1 geezer`.

## Install (the one-liner)

Paste this into a terminal on a fresh machine — it bootstraps everything:

```bash
curl -fsSL https://raw.githubusercontent.com/niemes/geezer/main/install.sh | bash
```

The script installs all prerequisites for you:

1. missing system packages (`git`, `tar`, C compiler/toolchain) via `pacman`, `apt-get`, `dnf`,
   `yum`, `zypper`, `apk` or `brew` (using `sudo` only if needed);
2. [Rust](https://rustup.rs) via rustup (minimal profile, unattended) if `cargo` is missing;
3. the source — `git clone` into `~/Projects/geezer` (or a tarball download if git is unavailable);
4. the release binary — `cargo build --release --locked`, embedded goose engine included;
5. the `geezer` command — symlinked into `~/.local/bin/geezer`, with that directory added to your
   shell PATH if it wasn't already there.

The first build compiles the goose engine too, so expect it to take a few minutes; later rebuilds
are quick. Re-running the same one-liner updates an existing checkout and rebuilds.

The one thing no installer can invent is your model provider credentials: if you already have
`~/.config/goose/config.yaml` it is reused as-is; otherwise run `goose configure` once (or use
`geezer --demo` to try the UI without a provider).

The installer respects a few environment variables:

| Variable | What it does | Default |
|---|---|---|
| `GEEZER_INSTALL_DIR` | where the source lives | `~/Projects/geezer` |
| `GEEZER_BIN_DIR` | where the symlink is created | `~/.local/bin` |
| `GEEZER_REPO_URL` | git URL to clone | `https://github.com/niemes/geezer.git` |
| `GEEZER_REF` | branch to clone / update | `main` |

### Install by hand

```bash
# 1. clone (or use your own checkout)
git clone https://github.com/niemes/geezer.git ~/Projects/geezer
cd ~/Projects/geezer

# 2. build the engine + UI into one big friendly binary
cargo build --release

# 3. pour a symlink into ~/.local/bin (already on your PATH)
ln -sf ~/Projects/geezer/target/release/geezer ~/.local/bin/geezer
```

### Prerequisites (the fine print)

- The one-liner above installs the toolchain itself (Rust, git, C compiler, build tools) — you don't
  need anything preinstalled besides `curl` (and the ability to `sudo` if packages are missing).
- A **valid goose config** in `~/.config/goose/config.yaml` (provider + credentials) to get real
  answers. No config yet? Run `goose configure` once, or try `geezer --demo` to explore the UI
  without a provider.
- The `goose` binary on your PATH is **no longer needed** (only if you force `GEEZER_EXTERNAL_GOOSE=1`).
- The **current working directory is the workspace**: `cd ~/Projects/my-project && geezer` makes
  goose work inside that folder. The GIT panel shows the real branch, dirty state, changed files,
  and last commit.

### First run

```bash
cd ~/Projects/some-project
geezer                      # live TUI on the embedded goose engine
geezer --demo               # live TUI in demo mode (simulated transcript, no goose needed)
cargo run --release         # same as geezer, straight from the repo
geezer --help               # the full list of flags
```

Type a message, hit `Enter`, and goose genuinely answers — streaming text, thinking, tool calls,
permissions and all.

Visual style flag: `--style mix|blocks|braille|stipple|density`, default **mix**:

| Style | What it does |
|---|---|
| `mix` (default) | sparklines/charts in **braille** (tiny dots) + gauges and loading bars (tool progress in chat, context, effort) in **density** (solid dots) |
| `braille` | everything in braille dots |
| `blocks` | everything in block characters |
| `stipple` | stippled / dotted look |
| `density` | solid density dots |

## Features

- **Welcome screen** (empty conversation): the ASCII goose-with-a-unicorn-horn logo rendered in a
  multicolored ANSI gradient (the one at the top of this README), plus a welcome message.
- **Animated DNA helix** in braille in the sidebar; its speed follows the token rate (tok/s).
- **Model card**: effort `▰▰▰▰▱`, thinking tokens, provider, approval mode.
- **Context gauge** + percentage, and **real git** in the bottom line (branch, dirty, ±files, +/−,
  last commit), plus the approval mode.

## Keyboard & UX (a guided tour)

### Selecting and copying
- **Select/copy**: drag the mouse in the CONVERSATION column to select chat text only (inverse
  highlight) → copied automatically on release (OSC 52 + `wl-copy`). `Ctrl+Y` or `/copy` copies the
  last complete reply. Native terminal selection still works with `Shift+drag` (kitty).
- **Mouse**: wheel = scroll the conversation (detaches follow mode; `End`/scroll to bottom to re-attach).

### Typing a message
- **Multi-line input**: `Enter` sends · `Shift+Enter` or `Ctrl+J` inserts a newline ·
  bracketed paste works · full editing (`←→`, `Home/End`, `Ctrl+A/E/U/K/W`, `Alt+Backspace`,
  `Delete`) · `↑/↓` = message history · `Ctrl+U` clears the line. The MESSAGE card grows up to
  6 lines and then scrolls to keep the cursor visible (with a `7–12/12 lines` indicator on its
  border).
- **Message queue**: send a message while goose is busy and it's queued, then sent automatically
  when the current turn finishes.

### Slash commands
Type `/` to open the popup (goose commands + local ones), `Tab` completes, `↑↓` navigates.
Local commands: `/resume`, `/sessions`, `/model`, `/provider`, `/clear`, `/new`, `/copy`,
`/shortcut`, `/help`, `/quit`.
- `/new` starts a fresh goose session and shows the welcome screen again.
- `/shortcut` prints the keyboard shortcut list into the conversation.
- `/resume` opens a picker of previous goose sessions (title, id, message count, date, cwd); the
  session is reloaded and the whole history (messages, tool calls) is replayed. `d`/`Delete`
  deletes the selected session.

### Models, providers, approval modes
- **`Shift+Tab`** cycles goose's approval mode (`auto → approve → smart_approve`), shown in the
  MODEL panel (MODE).
- **`/model` / `/provider`** opens a picker of models / providers available to the session (via
  `session/set_config_option`), with a live header update.
- **Permissions** (in `approve` / `smart_approve` modes): a box appears above the input with the
  tool name and the full command — `y` allow once · `a` always · `n` deny. Several simultaneous
  requests (parallel tools) are queued (`2 PENDING PERMISSIONS`), and the box advances to the next
  one after each answer.
- **Tool details**: click a tool box in the chat (or `Ctrl+O` for the latest) → full-screen overlay
  with the complete command and **all** of its output, scrollable (`↑↓`, `PgUp/PgDn`, wheel,
  `Home/End`), `Esc`/click to close. The inline box shows the last 6 lines + `… +N lines · click or Ctrl+O`.

### Sessions and sidebar
- **Sessions**: the `SESSION` panel at the bottom-left of the sidebar lists recent sessions (clickable)
  — or use `Alt+↑` / `Alt+↓` (always active) / `Alt+←` / `Alt+→` (when the input is empty) to hop
  between sessions without quitting. The current session is marked `▸` and its history is replayed.
- **Sidebar**: `Alt+B` hides / shows the right column (the conversation then takes the full width).
- **Running processes**: the `⚙ PROCESSES` panel (right column, fixed 5-row height so the sidebar
  doesn't jump when a shell starts or ends) lists running shells and sub-agents (spinner, timer,
  type · command). Click a row or `Ctrl+O` to open the detail view. `x` kills the displayed
  shell/tool (SIGTERM then SIGKILL on the descendants of `goose acp`, or `session/cancel` for an
  internal sub-agent), `s` stops the whole turn (`session/cancel`), `Ctrl+X` stops everything
  (denies pending permissions, then cancels the turn).

### Getting out (or just stopping)
- **`Ctrl+C`** cancels the current turn (`session/cancel`); when idle, it quits.
- **`Esc`** closes a picker/popup, clears the input, cancels the turn, or quits — in that order.

### Reading the output
- **Markdown**: headings, bold, `inline code`, ``` fenced code blocks with a frame, lists, rules.
- **`PgUp`/`PgDn`**: scroll the conversation (position indicator `n / total lines`).

## Headless snapshots (no terminal? no problem)

```bash
./target/release/geezer --snapshot out/snap.svg --tick 90
rsvg-convert -w 1500 out/snap.svg -o out/snap.png
# --tick advances the simulation over time (animation, streaming, running tool…)
# --cols / --rows change the size (default 140x42)
# --welcome renders the welcome screen (logo + greeting)
```

Already-generated captures live in `out/`: `out/snap.png` (tool running + streaming) and
`out/snap2.png` (tool finished + second turn).

## Layout

```
┌ transcript (flex) ───────────────────────────┬ right sidebar (36) ─┐
│ user/assistant messages, markdown, code      │ GEEZER header (v)   │
│ framed tool boxes                            │ status + sparkline  │
│ auto-scroll "follow" / line position         ├─────────────────────┤
│                                              │ ⚙ PROCESSES (x kill)│
│                                              ├─────────────────────┤
│                                              │ ACTIVITY (max 5)    │
│                                              ├─────────────────────┤
│                                              │ DNA HELIX · I/O     │
│                                              ├─────────────────────┤
│                                              │ SESSION             │
│                                              │  title, id, turns   │
│                                              │  sessions ▸ click   │
│                                              ├─────────────────────┤
│                                              │ MODEL               │
│                                              │  model · provider   │
│                                              └─────────────────────┤
├────────────────────────────────────────────────────────────────────┤
│ ✎ MESSAGE                                                          │
│ ❯ …cursor…                                                        │
├────────────────────────────────────────────────────────────────────┤
│ footer: ⎇ GIT (branch, ±files, commit) + session #id              │
└────────────────────────────────────────────────────────────────────┘
```

## Animations

- fixed 33 ms tick loop (30 fps): animation speed no longer depends on mouse/keyboard events
  (mouse in 1000/1002/1006 mode, without 1003 motion tracking)
- calm colors: borders and statuses stay put (green done, yellow running/permission, red error) —
  no rainbow strobing; only the helix, the spinners, and the streaming cursor move
- braille DNA helix (speed ∝ tok/s), braille throughput sparklines
- progress bar + timer for the running tool (ratio time / ETA)
- session clock in the activity log

## Theme: 100% ANSI, follows your terminal theme

There is not a single hardcoded RGB color in `src/theme.rs`: only `Color::Reset` (terminal default
background + text) and `Color::Indexed(0..=15)` (the ANSI palette remapped by your terminal). The
mapping is identical to what Omarchy generates in `kitty.conf`: `0 = background`, `1 red`,
`2 green`, `3 yellow`, `4 blue`, `5 magenta`, `6 cyan`, `7 foreground`, `8 muted`,
`9..15 = bright_*`. Change your Omarchy theme (`omarchy-theme-set …`) and the entire UI follows
automatically: background, text, accents, borders, helix, charts.

Animations are quantized to the palette (no RGB lerp in ANSI land): `theme::cycle(&[a, b], tick, period)`
and `Theme::rainbow(tick, period)` cycle through the terminal's color scale.

### Snapshots and themes

SVG export resolves ANSI colors using the current Omarchy theme's `colors.toml`:

```bash
./target/release/geezer --snapshot out/x.svg --tick 90            # current theme
./target/release/geezer --snapshot out/x.svg --tick 90 --palette gruvbox
./target/release/geezer --snapshot out/x.svg --tick 90 --palette nord
```

Regenerate the README previews with:

```bash
./target/release/geezer --snapshot out/preview.svg --tick 90 --cols 140 --rows 42
rsvg-convert -w 1500 out/preview.svg -o preview.png
./target/release/geezer --snapshot out/preview-gruvbox.svg --tick 90 --cols 140 --rows 42 --palette gruvbox
rsvg-convert -w 1500 out/preview-gruvbox.svg -o preview-gruvbox.png
```

## How it talks to goose (ACP)

geezer **embeds** goose: `src/acp.rs` boots goose's ACP server in-process (on an internal tokio
runtime) and exposes it on a Unix socket, then speaks the same protocol as `goose acp`:

- `initialize` → `session/new { cwd, mcpServers: [] }` → `session/prompt`
- server → client: `session/update` with
  `agent_message_chunk` (streamed text), `agent_thought_chunk` (thinking),
  `tool_call` / `tool_call_update` (tool boxes, output, status),
  `usage_update` (context `used/size`, cost), `session_info_update` (title),
  `available_commands_update` (slash commands)
- `session/request_permission` → confirmation box above the input
  (reply `selected` with the matching `optionId`)

`GEEZER_EXTERNAL_GOOSE=1` falls back to spawning the historical `goose acp` subprocess.
Set `GEEZER_ACP_TRACE=1` to log the JSON-RPC traffic.

`src/app.rs` is just an adapter: ACP events (`AcpEvent`) update the same state as demo mode.
Rendering (`src/ui.rs`), theming (`src/theme.rs`), and export (`src/snapshot.rs`) are independent
of the backend.

Known limitations: the effort indicator (`high`) and the thinking token counter are indicative,
thinking is not expanded in the transcript, and you can't pick a model via a CLI argument yet
(use `/model` or `/provider` instead).

## License

- goose: Apache-2.0.
- geezer: Apache-2.0.
