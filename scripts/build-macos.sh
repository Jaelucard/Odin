#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo 'AppKit requires macOS' >&2; exit 2; }
variant="${1:-full}"
case "$variant" in minimal|full|simulation) ;; *) echo 'Use minimal, full or simulation' >&2; exit 2 ;; esac
if [[ -f REVISION ]]; then
    rev=$(cat REVISION)
else
    rev=$(git rev-parse HEAD)
    [[ -z $(git status --porcelain --untracked-files=normal -- Cargo.toml Cargo.lock scripts tools/servo_visibility.py tools/servo_paint.py tools/servo_all.py tools/servo_all shared app engine ui policy bridge shell workload) ]] ||
        { echo 'Commit the build inputs first to preserve revision identity' >&2; exit 2; }
fi
[[ "$rev" =~ ^[0-9a-f]{40}$ ]] || { echo 'Invalid revision' >&2; exit 2; }
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
flavour="$variant"
if [[ -n "${ODIN_MEDIA_PREFIX:-}" && "$variant" != simulation ]]; then
    flavour="$variant-media"
fi
dest="$PWD/out/$rev/$flavour"
bundle="$dest/Odin.app"
bin="$bundle/Contents/MacOS"
frameworks="$bundle/Contents/Frameworks"
resources="$bundle/Contents/Resources"
mkdir -p "$bin" "$frameworks" "$resources"
sed "s/GIT_REVISION/$rev/" app/Info.plist > "$bundle/Contents/Info.plist"
plutil -lint "$bundle/Contents/Info.plist"
cp workload/manifest.json "$resources/"
sources=(shared/Browser.swift app/*.swift)
flags=(-target "$(uname -m)-apple-macosx14.0" -swift-version 5 -O -parse-as-library -framework AppKit -framework CoreGraphics)
if [[ $variant != minimal ]]; then
    sources+=(ui/*.swift)
    flags+=(-D PRODUCT)
fi
packages=(-p odin-recovery)
libs=(odin_recovery)
flags+=(-L "$frameworks" -Xlinker -rpath -Xlinker '@executable_path/../Frameworks')
printf '#include "%s/bridge/odin_recovery.h"\n' "$PWD" > "$dest/Imports.h"
if [[ $variant != simulation ]]; then
    packages+=(-p odin-engine --features odin-engine/shared-paint)
    libs+=(odin_engine)
    sources+=(engine/mac/*.swift)
    flags+=(-D SERVO -D RECOVERY)
    if [[ -n "${ODIN_MEDIA_PREFIX:-}" ]]; then
        sdk=$(cd "$ODIN_MEDIA_PREFIX" && pwd -P)
        export PKG_CONFIG="$sdk/bin/pkg-config"
        export PKG_CONFIG_PATH="$sdk/lib/pkgconfig:$sdk/share/pkgconfig"
        "$PKG_CONFIG" --atleast-version=1.18 gstreamer-webrtc-1.0
        packages+=(--features odin-engine/media)
        flags+=(-Xlinker -rpath -Xlinker "$sdk/lib")
        plutil -insert OdinMediaPrefix -string "$sdk" "$bundle/Contents/Info.plist"
    fi
    printf '#include "%s/engine/include/odin_engine.h"\n' "$PWD" >> "$dest/Imports.h"
fi
flags+=(-import-objc-header "$dest/Imports.h")
if [[ "${ODIN_TYPECHECK_ONLY:-0}" == 1 ]]; then
    xcrun swiftc -swift-version 5 -typecheck scripts/OdinIcon.swift
    xcrun swiftc "${flags[@]}" -typecheck "${sources[@]}"
    exit 0
fi
if [[ $variant == simulation ]]; then
    cargo build --release --locked "${packages[@]}"
else
    cache="${CARGO_HOME:-$HOME/.cargo}/registry/cache"
    for package in servo-script servo-script-bindings servo servo-paint; do
        if ! compgen -G "$cache/*/$package-0.9.0.crate" >/dev/null; then
            cargo fetch --locked --target "$(rustc -vV | sed -n 's/^host: //p')"
            break
        fi
    done
    override=$(python3 -B tools/servo_visibility.py --shared-paint --cache "$cache" --target "$CARGO_TARGET_DIR")
    echo "Using private Servo visibility, navigation and shared painting overrides $override"
    cargo --config "$override" build --release --locked "${packages[@]}"
fi
for name in "${libs[@]}"; do
    file="lib$name.dylib"
    cp "$CARGO_TARGET_DIR/release/$file" "$frameworks/$file"
    install_name_tool -id "@rpath/$file" "$frameworks/$file"
    codesign --force --sign - "$frameworks/$file"
    flags+=("-l$name")
done
xcrun swift -swift-version 5 scripts/OdinIcon.swift "$dest/Odin.iconset"
iconutil --convert icns "$dest/Odin.iconset" --output "$resources/Odin.icns"
test -s "$resources/Odin.icns"
xcrun swiftc "${flags[@]}" "${sources[@]}" -o "$bin/Odin"
codesign --force --sign - "$bundle"
codesign --verify --strict --deep "$bundle"
otool -L "$bin/Odin"
xcrun vtool -show-build "$bin/Odin"
[[ $("$bin/Odin" --version) == "$rev" ]]
printf 'Verified %s\n%s\n' "$rev" "$bin/Odin"
