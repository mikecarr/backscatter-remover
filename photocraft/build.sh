#!/bin/sh
# Usage: build.sh [OUTPUT.wasm]. Builds Backscatter.wasm, the file to install in PhotoCraft (Filter > Plug-ins > Install Plug-in).
set -eu
cd "$(dirname "$0")"
# rustup's Rust before Homebrew's, which has no WebAssembly target
PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
cargo build --release --target wasm32-unknown-unknown
/bin/cp -f target/wasm32-unknown-unknown/release/backscatter_photocraft.wasm "${1:-Backscatter.wasm}"
echo "Made ${1:-$(pwd)/Backscatter.wasm}"
