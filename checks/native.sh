#!/bin/bash
# Run in a verified source tree. Use the same Cargo target dir for subsequent builds.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -s) == Darwin ]] || { echo 'This check requires macOS' >&2; exit 2; }
export MACOSX_DEPLOYMENT_TARGET=14.0
mkdir -p out
sw_vers
uname -m
xcrun swiftc --version
xcrun swiftc -target "$(uname -m)-apple-macosx14.0" -swift-version 5 -parse-as-library shared/Browser.swift checks/AppKit.swift -o out/contract
out/contract
cargo -V
rustc -Vv
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked --release -p odin-servo-check
"$CARGO_TARGET_DIR/release/odin-servo-check"
