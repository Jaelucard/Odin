$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\windows-env.ps1"
Set-OdinWindowsEnvironment

function Invoke-OdinTool([string]$Tool, [string[]]$Arguments = @()) {
    & $Tool @Arguments
    if ($LASTEXITCODE) { throw "$Tool exited $LASTEXITCODE" }
}

$expectedRust = '1.101.0'
$expectedGst = '1.28.10'
$targetRoot = (Resolve-Path -LiteralPath $env:CARGO_TARGET_DIR -ErrorAction Stop).Path.TrimEnd('\')
$probeName = 'toolchain-' + [guid]::NewGuid().ToString('N')
$check = Join-Path $targetRoot $probeName
if (Test-Path -LiteralPath $check) { throw "Probe directory already exists: $check" }
New-Item -ItemType Directory -Path $check -ErrorAction Stop | Out-Null
$succeeded = $false
Push-Location -LiteralPath $check
try {
    if ([IO.Path]::GetDirectoryName($env:GST_REGISTRY_1_0).TrimEnd('\') -ine $targetRoot) {
        throw "GST_REGISTRY_1_0 is not inside ${targetRoot}: $env:GST_REGISTRY_1_0"
    }
    foreach ($gstVar in @('GST_PLUGIN_PATH_1_0', 'GST_PLUGIN_PATH', 'GST_PLUGIN_SYSTEM_PATH', 'GST_PLUGIN_SCANNER', 'GST_REGISTRY')) {
        if (Test-Path -Path "Env:$gstVar") { throw "External GStreamer variable must be unset: $gstVar" }
    }
    $env:GST_REGISTRY_1_0 = "$check\registry.bin"
    foreach ($tool in @('cl', 'link', 'rc', 'clang', 'clang-cl', 'python', 'cargo', 'rustc', 'pkg-config', 'gst-inspect-1.0', 'gst-launch-1.0')) {
        (Get-Command "$tool.exe" -ErrorAction Stop).Source
    }
    foreach ($gstTool in @('pkg-config', 'gst-inspect-1.0', 'gst-launch-1.0')) {
        $src = (Get-Command "$gstTool.exe" -ErrorAction Stop).Source
        if ([IO.Path]::GetDirectoryName($src).TrimEnd('\') -ine "$env:ODIN_MEDIA_PREFIX\bin") {
            throw "$gstTool.exe resolved outside ODIN_MEDIA_PREFIX: $src"
        }
    }
    $rust = Invoke-OdinTool rustc.exe @('-vV')
    if ($rust -notcontains 'host: x86_64-pc-windows-msvc') { throw 'Install the x86_64-pc-windows-msvc Rust toolchain' }
    if ($rust -notcontains "release: $expectedRust") {
        $foundRust = ($rust | Where-Object { $_ -like 'release: *' } | Select-Object -First 1)
        throw "Expected rustc $expectedRust MSVC, found $foundRust"
    }
    $rust
    Invoke-OdinTool cargo.exe @('--version')
    Invoke-OdinTool python.exe @('-c', 'import sys,ctypes,os; print(sys.version); ctypes.CDLL(os.path.join(os.environ[''LIBCLANG_PATH''],''libclang.dll'')); sys.exit(sys.version_info < (3,12))')
    Invoke-OdinTool clang.exe @('--version')
    Invoke-OdinTool clang-cl.exe @('--version')
    Invoke-OdinTool cmake.exe @('--version')
    Invoke-OdinTool ninja.exe @('--version')
    Invoke-OdinTool nasm.exe @('-v')
    $prefix = ((Invoke-OdinTool $env:PKG_CONFIG @('--variable=prefix', 'gstreamer-1.0')) | Select-Object -First 1).Trim()
    if ([IO.Path]::GetFullPath($prefix).TrimEnd('\') -ine $env:ODIN_MEDIA_PREFIX) {
        throw "pkg-config resolved a different SDK at $prefix"
    }
    $gstModules = @(
        'gstreamer-1.0'
        'gstreamer-app-1.0'
        'gstreamer-audio-1.0'
        'gstreamer-base-1.0'
        'gstreamer-mse-1.0'
        'gstreamer-play-1.0'
        'gstreamer-sdp-1.0'
        'gstreamer-video-1.0'
        'gstreamer-webrtc-1.0'
    )
    $gstVersions = @(Invoke-OdinTool $env:PKG_CONFIG (@('--modversion') + $gstModules))
    if ($gstVersions.Count -ne $gstModules.Count) {
        throw "Unexpected pkg-config version count: $($gstVersions.Count)"
    }
    for ($i = 0; $i -lt $gstModules.Count; $i++) {
        $ver = $gstVersions[$i].Trim()
        if ($ver -ne $expectedGst) {
            throw "Expected $($gstModules[$i]) $expectedGst, found $ver"
        }
        "$($gstModules[$i]) $ver"
    }
    $gstElements = @(
        'playbin3'
        'msesrc'
        'qtdemux'
        'h264parse'
        'aacparse'
        'webrtcbin'
        'appsrc'
        'appsink'
        'proxysrc'
        'proxysink'
        'opusenc'
        'vp8enc'
        'autoaudiosink'
        'wasapi2sink'
    )
    foreach ($element in $gstElements) {
        Invoke-OdinTool gst-inspect-1.0.exe @('--exists', $element)
    }
    Invoke-OdinTool gst-launch-1.0.exe @('--version')
    Invoke-OdinTool gst-launch-1.0.exe @('-q', 'audiotestsrc', 'wave=silence', 'num-buffers=2', '!', 'audioconvert', '!', 'fakesink')
    Set-Content -LiteralPath probe.cpp -Encoding ASCII -Value @(
        '#include <windows.h>'
        '#include <atlbase.h>'
        'static_assert(sizeof(void*) == 8);'
        'int main() { return GetCurrentProcessId() ? 0 : 1; }'
    )
    Invoke-OdinTool cl.exe @('/nologo', '/EHsc', '/std:c++17', '/MD', 'probe.cpp')
    Invoke-OdinTool .\probe.exe
    Set-Content -LiteralPath clang-probe.cpp -Encoding ASCII -Value @(
        '#include <windows.h>'
        '#include <bit>'
        '#include <string>'
        '#include <vector>'
        'static_assert(sizeof(void*) == 8);'
        'static_assert(_MSVC_LANG >= 202002L);'
        'int main() {'
        '    std::vector<std::string> items{"odin"};'
        '    return (GetCurrentProcessId() != 0 && std::popcount(0x3u) == 2 && items[0].size() == 4) ? 0 : 1;'
        '}'
    )
    Invoke-OdinTool clang-cl.exe @('/nologo', '-m64', '/EHsc', '/std:c++20', '/MD', 'clang-probe.cpp', '/Fe:clang-probe.exe')
    Invoke-OdinTool .\clang-probe.exe
    Set-Content -LiteralPath probe.rs -Encoding ASCII -Value 'fn main() { assert!(cfg!(all(target_arch = "x86_64", target_env = "msvc"))); }'
    Invoke-OdinTool rustc.exe @('probe.rs', '-o', 'rust-probe.exe')
    Invoke-OdinTool .\rust-probe.exe
    $succeeded = $true
    'Windows compiler, clang-cl C++20, linker, SDK, ATL, Rust and silent GStreamer probes passed'
} finally {
    Pop-Location
    if ($succeeded) {
        $resolvedCheck = (Resolve-Path -LiteralPath $check -ErrorAction Stop).Path.TrimEnd('\')
        $item = Get-Item -LiteralPath $resolvedCheck -ErrorAction Stop
        $isReparse = [bool]($item.Attributes -band [IO.FileAttributes]::ReparsePoint)
        if (!$isReparse -and
            [IO.Path]::GetDirectoryName($resolvedCheck).TrimEnd('\') -ieq $targetRoot -and
            [IO.Path]::GetFileName($resolvedCheck) -ceq $probeName -and
            $probeName -cmatch '^toolchain-[0-9a-f]{32}$') {
            Remove-Item -LiteralPath $resolvedCheck -Recurse -Force
        }
    }
}
