#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --check
cargo build --locked
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
node --check macos/hex/transcribe.mjs
git diff --check
git diff --cached --check
