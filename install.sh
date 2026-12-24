#!/usr/bin/env bash
# geezer one-liner installer: installs every prerequisite (git, C toolchain,
# Rust via rustup), fetches the source, builds the release binary (embedded
# goose engine included) and puts `geezer` on your PATH.
#
#   curl -fsSL https://raw.githubusercontent.com/niemes/geezer/main/install.sh | bash
#
# Overridable with env vars:
#   GEEZER_INSTALL_DIR  where the source lives     (default: ~/Projects/geezer)
#   GEEZER_BIN_DIR      where the binary goes      (default: ~/.local/bin)
#   GEEZER_REPO_URL     git URL to clone           (default: GitHub)
#   GEEZER_REF          branch/tarball ref         (default: main)
set -euo pipefail

REPO_URL="${GEEZER_REPO_URL:-https://github.com/niemes/geezer.git}"
REF="${GEEZER_REF:-main}"
TARBALL_URL="${GEEZER_TARBALL_URL:-https://github.com/niemes/geezer/archive/refs/heads/${REF}.tar.gz}"
INSTALL_DIR="${GEEZER_INSTALL_DIR:-$HOME/Projects/geezer}"
BIN_DIR="${GEEZER_BIN_DIR:-$HOME/.local/bin}"
BIN_DIR="${BIN_DIR/#\~/$HOME}"

say() { printf '\033[1;36m▸\033[0m %s\n' "$*"; }
oops() { printf '\033[1;31m✗\033[0m %s\n' "$*" >&2; exit 1; }

say "geezer installer"

# ---------------------------------------------------------------------------
# 1. Privilege helper (only needed if system packages are missing)
# ---------------------------------------------------------------------------
SUDO=""
if [ "$(id -u)" -ne 0 ]; then
  if command -v sudo >/dev/null 2>&1; then
    SUDO="sudo"
  fi
fi

# ---------------------------------------------------------------------------
# 2. System prerequisites: git, tar, C compiler/linker for Rust
# ---------------------------------------------------------------------------
need=()
command -v git >/dev/null 2>&1 || need+=("git")
command -v tar >/dev/null 2>&1 || need+=("tar")
if ! command -v cc >/dev/null 2>&1 && ! command -v gcc >/dev/null 2>&1 && ! command -v clang >/dev/null 2>&1; then
  need+=("cc")
fi

if [ "${#need[@]}" -gt 0 ] && [ -z "$SUDO" ] && [ "$(id -u)" -ne 0 ]; then
  # no root/sudo: only git is optional (tarball fallback); tar/cc are show-stoppers
  for n in "${need[@]}"; do
    case "$n" in
      git) ;;
      *) oops "missing $n and no root/sudo to install system packages. Install it manually or run as root." ;;
    esac
  done
  need=()
fi

if [ "${#need[@]}" -gt 0 ]; then
  say "missing system tools: ${need[*]} — installing them"
  pkgs=()
  if command -v pacman >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(base-devel);; esac
    done
    $SUDO pacman -S --needed --noconfirm "${pkgs[@]}" || $SUDO pacman -Sy --needed --noconfirm "${pkgs[@]}"
  elif command -v apt-get >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(build-essential);; esac
    done
    $SUDO env DEBIAN_FRONTEND=noninteractive apt-get update -qq
    $SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${pkgs[@]}"
  elif command -v dnf >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(gcc gcc-c++ make);; esac
    done
    $SUDO dnf install -y "${pkgs[@]}"
  elif command -v yum >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(gcc gcc-c++ make);; esac
    done
    $SUDO yum install -y "${pkgs[@]}"
  elif command -v zypper >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(gcc gcc-c++ make);; esac
    done
    $SUDO zypper --non-interactive install "${pkgs[@]}"
  elif command -v apk >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(build-base);; esac
    done
    $SUDO apk add --no-cache "${pkgs[@]}"
  elif command -v brew >/dev/null 2>&1; then
    for n in "${need[@]}"; do
      case "$n" in git) pkgs+=(git);; tar) pkgs+=(tar);; cc) pkgs+=(gcc);; esac
    done
    brew install "${pkgs[@]}" || true
  else
    oops "no supported package manager found — install these manually and re-run: ${need[*]}"
  fi
fi

# ---------------------------------------------------------------------------
# 3. Rust toolchain (via rustup, minimal profile, no questions asked)
# ---------------------------------------------------------------------------
if ! command -v cargo >/dev/null 2>&1 && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  say "installing Rust (rustup, minimal profile)"
  command -v curl >/dev/null 2>&1 || oops "curl is required to install Rust (and to run this one-liner in the first place)."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
fi
if [ -d "$HOME/.cargo/bin" ]; then
  export PATH="$HOME/.cargo/bin:$PATH"
fi
command -v cargo >/dev/null 2>&1 || oops "cargo is still not available after installing Rust."

# ---------------------------------------------------------------------------
# 4. Fetch the source (git clone/pull, or tarball fallback)
# ---------------------------------------------------------------------------
if [ -d "$INSTALL_DIR/.git" ] && command -v git >/dev/null 2>&1; then
  say "updating existing checkout in $INSTALL_DIR"
  git -C "$INSTALL_DIR" fetch --depth 1 origin "$REF"
  git -C "$INSTALL_DIR" merge --ff-only FETCH_HEAD \
    || oops "update failed in $INSTALL_DIR (local changes or diverged branch? resolve them, then retry)."
elif command -v git >/dev/null 2>&1; then
  say "cloning $REPO_URL into $INSTALL_DIR"
  mkdir -p "$(dirname "$INSTALL_DIR")"
  git clone --depth 1 --branch "$REF" "$REPO_URL" "$INSTALL_DIR"
else
  say "git unavailable — downloading source tarball instead"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL "$TARBALL_URL" -o "$tmp/geezer.tar.gz"
  tar -xzf "$tmp/geezer.tar.gz" -C "$tmp"
  mkdir -p "$INSTALL_DIR"
  cp -a "$tmp"/*/. "$INSTALL_DIR"/
fi

# ---------------------------------------------------------------------------
# 5. Build the release binary (goose engine embedded)
# ---------------------------------------------------------------------------
say "building release binary — the first build compiles the embedded goose engine, this takes a few minutes"
(
  cd "$INSTALL_DIR"
  cargo build --release --locked
)
BIN="$INSTALL_DIR/target/release/geezer"
[ -x "$BIN" ] || oops "build finished but no binary at $BIN"

# ---------------------------------------------------------------------------
# 6. Install on PATH (symlink + shell rc files)
# ---------------------------------------------------------------------------
mkdir -p "$BIN_DIR"
ln -sf "$BIN" "$BIN_DIR/geezer"
say "linked $BIN_DIR/geezer -> $BIN"

# make sure $BIN_DIR is on PATH in future shells
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *)
    line="case \":\$PATH:\" in *\":$BIN_DIR:\"*) ;; *) export PATH=\"$BIN_DIR:\$PATH\" ;; esac"
    rc_files=()
    for f in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile" "$HOME/.bash_profile"; do
      [ -f "$f" ] && rc_files+=("$f")
    done
    if [ "${#rc_files[@]}" -eq 0 ]; then
      rc_files=("$HOME/.profile")
    fi
    for f in "${rc_files[@]}"; do
      grep -qsF "$BIN_DIR" "$f" || printf '\n# added by geezer installer\n%s\n' "$line" >> "$f"
    done
    say "added $BIN_DIR to PATH in: ${rc_files[*]} (open a new terminal to pick it up)"
    ;;
esac

# ---------------------------------------------------------------------------
# 7. goose config directory (provider credentials can't be invented)
# ---------------------------------------------------------------------------
mkdir -p "$HOME/.config/goose"
if [ ! -f "$HOME/.config/goose/config.yaml" ]; then
  say "no goose config found at ~/.config/goose/config.yaml"
  say "geezer is ready, but goose needs a model provider to answer: run \`goose configure\` once"
  say "(or set it up in ~/.config/goose/config.yaml). Until then, try the UI with: geezer --demo"
else
  say "existing goose config detected — provider, models and sessions are reused as-is"
fi

say "done! open a new terminal, cd into any project and run: geezer"
