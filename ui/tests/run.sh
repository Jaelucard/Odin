#!/bin/sh
# Run from the repository root. No package resolution or GUI is required.
set -eu
compiler="${SWIFTC:-swiftc}"
scratch="$(mktemp -d)"
"$compiler" -version
"$compiler" -frontend -parse -swift-version 5 ui/*.swift

# Compile the actual shared value declarations, independent of the host's NSView.
# Newer shared snapshots already guard AppKit for non-Apple hosts.
if grep -q 'canImport(AppKit)' shared/Browser.swift; then
    values=shared/Browser.swift
else
    values="$scratch/BrowserValues.swift"
    printf '%s\n' 'import Foundation' > "$values"
    sed '/^import AppKit/d; /func surface(for key: PageKey)/d' shared/Browser.swift >> "$values"
fi
set -- -warnings-as-errors
if [ "$(uname -s)" = Darwin ]; then set -- ui/Controls.swift; fi
if [ -f app/Session.swift ] && [ -f app/Launch.swift ] && [ -f app/Recovery.swift ]; then
    set -- "$@" -D MANAGED_UI_CHECK app/Session.swift app/Launch.swift app/Recovery.swift
fi
"$compiler" -swift-version 5 "$@" "$values" ui/ProductSession.swift ui/Library.swift \
    ui/Navigation.swift ui/Switching.swift ui/SimulatedBrowserEngine.swift \
    ui/tests/main.swift -o "$scratch/model-tests"
"$scratch/model-tests" "$scratch" shared/examples.json
