#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
lib="${1:?pass the folder containing the odin_recovery dynamic library}"
bin="${2:-out/recovery-check}"
mkdir -p "$(dirname "$bin")"
flags=(-swift-version 5 -parse-as-library -D RECOVERY -warnings-as-errors)
if [[ $(uname -s) == Darwin ]]; then flags+=(-target "$(uname -m)-apple-macosx14.0"); fi
swiftc "${flags[@]}" -import-objc-header bridge/odin_recovery.h \
    shared/Browser.swift app/{Launch,Recovery,Session}.swift checks/RecoveryIntegration.swift \
    -L "$lib" -lodin_recovery -Xlinker -rpath -Xlinker "$lib" -o "$bin"
"$bin"
