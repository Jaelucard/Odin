#!/bin/bash
# Optional, local Apple Silicon test SDK. No global package manager or shell setup.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -s) == Darwin && $(uname -m) == arm64 ]] || { echo 'Requires Apple Silicon' >&2; exit 2; }
base="${1:-$PWD/out/media-tools}"
[[ "$base" = /* && ! -L "$base" ]] || { echo 'Expected an absolute local test directory' >&2; exit 2; }
mkdir -p "$base"
base=$(cd "$base" && pwd -P)
export HOME="$base/home" MAMBA_ROOT_PREFIX="$base/mamba"
mkdir -p "$HOME"
sdk="$base/gst-1.28.10"
if [[ ! -e "$sdk" ]]; then
    pkg="$base/micromamba-2.10.0-1.tar.bz2"
    curl -fLsS --retry 2 'https://conda.anaconda.org/conda-forge/osx-arm64/micromamba-2.10.0-1.tar.bz2' -o "$pkg"
    echo "9288bb5412a65b1f71ee0651292750fe53c91bd49561707a5d4d164d6afdeb6f  $pkg" | shasum -a 256 -c -
    tar -xjf "$pkg" -C "$base" bin/micromamba
    "$base/bin/micromamba" create --no-rc --yes --prefix "$sdk" --file scripts/media-osx-arm64.lock
fi
export PKG_CONFIG_PATH="$sdk/lib/pkgconfig:$sdk/share/pkgconfig"
export GST_REGISTRY_1_0="$base/gst-registry.bin"
export GST_PLUGIN_SYSTEM_PATH_1_0="$sdk/lib/gstreamer-1.0"
export GST_PLUGIN_SCANNER_1_0="$sdk/libexec/gstreamer-1.0/gst-plugin-scanner"
export GST_PLUGIN_PATH_1_0=""
for module in gstreamer gstreamer-{play,app,audio,video,base,sdp,webrtc}; do
    "$sdk/bin/pkg-config" --modversion "$module-1.0"
done
for element in playbin wavparse appsrc audioconvert audioresample osxaudiosink; do
    "$sdk/bin/gst-inspect-1.0" "$element" > "$base/$element.txt"
    echo "Found $element"
done
"$sdk/bin/gst-launch-1.0" -q audiotestsrc num-buffers=2 wave=silence ! audioconvert ! fakesink
printf 'Local media SDK ready. Use ODIN_MEDIA_PREFIX=%q\n' "$sdk"
