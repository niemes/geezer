#!/usr/bin/env bash
# Monte la version de goose embarquée dans geezer.
#   usage: scripts/bump-goose.sh v1.65.0
set -euo pipefail
tag="${1:?usage: scripts/bump-goose.sh v1.65.0}"
ver="${tag#v}"
cd "$(dirname "$0")/.."
sed -i -E "s|(goose = \{ git = \"https://github.com/aaif-goose/goose\", tag = \")[^\"]+|\1${tag}|" Cargo.toml
sed -i -E "s|pub const GOOSE_VERSION: &str = \"[^\"]+\"|pub const GOOSE_VERSION: &str = \"${ver}\"|" src/acp.rs
cargo build --release
echo "goose ${tag} embarqué → target/release/geezer"
