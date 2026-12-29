# Offline model, routing and disk checks on Jae. Neither AppKit nor Servo runs here.
param([string]$CargoHome = $env:CARGO_HOME)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    if (!$CargoHome) {
        $CargoHome = if (Test-Path -LiteralPath '.local/cargo/registry') {
            Join-Path $PWD '.local/cargo'
        } else {
            Join-Path $HOME '.cargo'
        }
    }
    $root = (Resolve-Path -LiteralPath $CargoHome).Path
    $out = Join-Path $PWD ('out/portable/' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $out -Force | Out-Null
    $base = @('run','--rm','--network','none','--pull','never','-w','/src')
    $rust = $base.Clone()
    foreach ($part in @('index','cache')) {
        $registry = (Resolve-Path -LiteralPath (Join-Path $root "registry/$part")).Path
        $rust += @('--mount',"type=bind,source=$registry,target=/usr/local/cargo/registry/$part,readonly")
    }
    foreach ($part in @('Cargo.toml','Cargo.lock','engine','policy','bridge','shell','checks/servo')) {
        $rust += @('--mount',"type=bind,source=$PWD/$part,target=/src/$part,readonly")
    }
    $rust += @('--mount',"type=bind,source=$out,target=/out")
    $compile = 'cargo build --offline --locked -p odin-recovery; cp target/debug/libodin_recovery.so /out/'
    docker @rust rust:1.93.1-slim-bookworm bash -ec $compile
    if ($LASTEXITCODE) { throw "Rust recovery build failed with exit $LASTEXITCODE" }

    $swift = $base.Clone()
    foreach ($part in @('app','scripts','bridge','checks','engine','shared','ui','workload')) {
        $swift += @('--mount',"type=bind,source=$PWD/$part,target=/src/$part,readonly")
    }
    $swift += @('--mount',"type=bind,source=$out,target=/libs,readonly")
    $suite = @(
        'ulimit -c 0',
        'bash -n scripts/build-macos.sh',
        'swiftc -frontend -parse scripts/OdinIcon.swift',
        'swiftc -frontend -parse -D SERVO -D PRODUCT -D RECOVERY shared/Browser.swift app/*.swift engine/mac/*.swift ui/*.swift',
        'bash engine/tests/routing.sh',
        'sh ui/tests/run.sh /libs',
        'bash checks/recovery.sh /libs /tmp/recovery-test',
        'bash checks/product.sh /libs /tmp/product-test'
    ) -join '; '
    docker @swift swift:6.2.3-noble bash -ec $suite
    if ($LASTEXITCODE) { throw "Swift integration failed with exit $LASTEXITCODE" }
} finally {
    Pop-Location
}
