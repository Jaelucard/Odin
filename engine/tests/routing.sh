#!/usr/bin/env bash
# Run from the repository root in a disposable Swift Linux container.
set -eu
out=$(mktemp -d)
test_dir=engine/tests/routing
swiftc -swift-version 5 -emit-library -emit-module -module-name AppKit \
  "$test_dir/AppKit.swift" -o "$out/libAppKit.so"
clang -std=c11 -Wall -Werror -Iengine/include -c "$test_dir/Fake.c" -o "$out/fake.o"
swiftc -warnings-as-errors -swift-version 5 -I "$out" -import-objc-header engine/include/odin_engine.h \
  shared/Browser.swift engine/mac/ServoEngine.swift "$test_dir/Surface.swift" "$test_dir/Routing.swift" \
  "$out/fake.o" -L "$out" -lAppKit -o "$out/route"
LD_LIBRARY_PATH="$out" "$out/route"
