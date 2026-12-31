param([switch]$Offline, [switch]$Development)

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\windows-env.ps1"
. "$PSScriptRoot\windows-package.ps1"
Set-OdinWindowsEnvironment

function Invoke-OdinCargo {
    & cargo.exe @args
    if ($LASTEXITCODE) { throw "cargo $($args[0]) failed with exit $LASTEXITCODE" }
}

function Get-OdinRevision {
    $id = git rev-parse --verify HEAD
    if ($LASTEXITCODE -or $id -notmatch '^[a-f0-9]{40}$') { throw 'Expected a local Git commit' }
    if ($Development) { return "dev-$id" }
    $inputs = @('Cargo.toml', 'Cargo.lock', 'winhost', 'engine', 'bridge', 'policy', 'shell', 'tools',
        'scripts', 'checks', 'bench', 'workload', 'shared', 'app', 'ui', 'evidence/mac/2b205c4/icon05.png')
    $dirty = git status --porcelain --untracked-files=normal -- $inputs
    if ($LASTEXITCODE -or $dirty) { throw 'Commit the build and test inputs or use -Development for an unscored build' }
    return $id
}

Push-Location -LiteralPath (Join-Path $PSScriptRoot '..')
try {
    $revision = Get-OdinRevision
    $env:ODIN_REVISION = $revision
    $mode = if ($Development) { 'dev-' + [guid]::NewGuid().ToString('N') } else { $revision }
    $dest = Join-Path $PWD "out\$mode\minimal-media"
    if (Test-Path -LiteralPath $dest) { throw "Refusing to replace an existing build in $dest" }
    $options = @('--locked')
    if ($Offline) { $options += '--offline' }
    $cache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
    if (!$Offline) { Invoke-OdinCargo fetch --locked --target x86_64-pc-windows-msvc }
    $config = & $env:PYTHON -B tools/servo_visibility.py --shared-paint --media-source --cache "$cache\registry\cache" --target $env:CARGO_TARGET_DIR
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $config -PathType Leaf)) { throw 'Servo override preparation failed' }
    Invoke-OdinCargo --config $config build --release @options -p odin-engine -p odin-recovery --features 'odin-engine/media,odin-engine/shared-paint'
    $hostTarget = Join-Path $PWD 'winhost\target'
    Invoke-OdinCargo build --manifest-path winhost/Cargo.toml --target-dir $hostTarget --release @options
    if ((Get-OdinRevision) -ne $revision) { throw 'The checked-out revision changed during the build' }
    $parent = Split-Path -Parent $dest
    New-Item -ItemType Directory -Path $parent -Force | Out-Null
    $stage = Join-Path $parent ('minimal-media.staging-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $stage | Out-Null
    try {
        Copy-Item -LiteralPath "$hostTarget\release\odin.exe", "$env:CARGO_TARGET_DIR\release\odin_engine.dll",
            "$env:CARGO_TARGET_DIR\release\odin_recovery.dll", 'workload\manifest.json' -Destination $stage
        $version = & "$stage\odin.exe" --version | Out-String
        if ($LASTEXITCODE -or $version.Trim() -cne $revision) { throw 'The packaged revision does not match the source' }
        $hashes = [ordered]@{}
        foreach ($name in @('odin.exe','odin_engine.dll','odin_recovery.dll','manifest.json')) {
            $hashes[$name] = (Get-FileHash -LiteralPath "$stage\$name").Hash.ToLowerInvariant()
        }
        $build = [ordered]@{revision=$revision; system='Windows'; components=$hashes; development=[bool]$Development}
        [IO.File]::WriteAllText("$stage\build.json", ($build | ConvertTo-Json -Depth 3), [Text.UTF8Encoding]::new($false))
        $expected = [ordered]@{}
        foreach ($key in $hashes.Keys) { $expected[$key] = $hashes[$key] }
        $expected['build.json'] = Get-OdinFileHash -Path "$stage\build.json"
        Move-OdinPackage -Source $stage -Destination $dest -Components $expected
    } finally {
        Remove-OdinStage -Path $stage
    }
    Write-Output "Verified $revision"
    Write-Output "$dest\odin.exe"
} finally {
    Pop-Location
}
