#!/usr/bin/env bash
# geezer installer — clones (or updates) the repo, builds the release binary
# (embedded goose engine included) and links it into ~/.local/bin.
#
#   curl -fsSL https://raw.githubusercontent.com/niemes/geezer/main/install.sh | bash
#
# Overridable with env vars:
#   GEEZER_INSTALL_DIR  where the repo lives   (default: ~/Projects/geezer)
#   GEEZER_BIN_DIR      where the binary goes  (default: ~/.local/bin)
#   GEEZER_REPO_URL     git URL to clone       (default: GitHub)
set -euo pipefail

REPO_URL="${GEEZER_REPO_URL:-https://github.com/niemes/geezer.git}"
INSTALL_DIR="${GEEZER_INSTALL_DIR:-$HOME/Projects/geezer}"
BIN_DIR="${GEEZER_BIN_DIR:-$HOME/.local/bin}"

say() { printf '\033[1;36m▸\033[0m %s\n' "$*"; }
oops() { printf '\033[1;31m✗\033[0m %s\n' "$*" >&2; exit 1; }

say "geezer installer"

if ! command -v git >/dev/null 2>&1; then
  oops "git is missing. Install git first, then run this script again."
fi

if ! command -v cargo >/dev/null 2>&1; then
  oops "Rust is missing. Install it with: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
     Then open a new shell (or: source \"\$HOME/.cargo/env\") and run this script again."
fi

if [ -d "$INSTALL_DIR/.git" ]; then
  say "found an existing checkout in $INSTALL_DIR — pulling the latest code"
  git -C "$INSTALL_DIR" pull --ff-only || oops "git pull failed in $INSTALL_DIR (local changes? resolve them, then retry)."
else
  say "cloning $REPO_URL into $INSTALL_DIR"
  mkdir -p "$(dirname "$INSTALL_DIR")"
  git clone "$REPO_URL" "$INSTALL_DIR"
fi

say "building release binary — the first build compiles the embedded goose engine, this takes a few minutes"
(
  cd "$INSTALL_DIR"
  cargo build --release --locked
)

[ -x "$INSTALL_DIR/target/release/geezer" ] || oops "build finished but no binary at $INSTALL_DIR/target/release/geezer"

mkdir -p "$BIN_DIR"
ln -sf "$INSTALL_DIR/target/release/geezer" "$BIN_DIR/geezer"
say "linked $BIN_DIR/geezer -> $INSTALL_DIR/target/release/geezer"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "heads up: $BIN_DIR is not in your PATH yet — add it (e.g. in ~/.bashrc):
       export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac

if [ ! -f "$HOME/.config/goose/config.yaml" ]; then
  say "one more thing: no goose config found at ~/.config/goose/config.yaml."
  say "run \`goose configure\` once (or create the file by hand) so geezer has a provider + model to talk to."
fi

say "done! open a new terminal, cd into a project and run: geezer"
say "no goose config yet? try the demo mode: geezer --demo"
