#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")/.."
cargo build --locked --release -p studio --target wasm32-unknown-unknown
mkdir -p docs/studio
install -m 644 "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/studio.wasm" docs/studio/studio.wasm
