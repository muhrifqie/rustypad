#!/bin/sh
# Builds the browser preview. wasm_thread asks for a nightly feature, which RUSTC_BOOTSTRAP allows on stable.
set -e
cd "$(dirname "$0")/../.."
RUSTC_BOOTSTRAP=1 cargo build -j 8 --target wasm32-unknown-unknown --target-dir target/web -p rustypad
target/tools/bin/wasm-bindgen --target web --no-typescript --out-dir target/web/page target/web/wasm32-unknown-unknown/debug/rustypad.wasm
