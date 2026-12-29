# Use one build at a time. The public suite is separate and opt-in.
param(
    [ValidateSet('Build', 'Fixtures', 'Sessions', 'Public')][string]$Action = 'Fixtures',
    [string]$Image = 'odin-servo-test:1.101',
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $revision = git rev-parse --verify HEAD
    if ($LASTEXITCODE -or $revision -notmatch '^[a-f0-9]{40}$') { throw 'Expected a local Git commit' }
    $inputs = @('Cargo.toml','Cargo.lock','checks','engine','bridge','policy','shell','tools','bench','workload')
    $dirty = git status --porcelain -- $inputs
    if ($LASTEXITCODE -or $dirty) { throw 'Commit the test and build inputs before recording evidence' }
    $common = @('run','--rm','--cpus=3','--memory=5g','-w','/src','-e','CARGO_BUILD_JOBS=1',
        '-e','CARGO_PROFILE_DEV_DEBUG=0','-e','CARGO_INCREMENTAL=0','-e','CARGO_TERM_COLOR=never',
        '-e','PYTHONDONTWRITEBYTECODE=1','-e','RUST_BACKTRACE=1')
    foreach ($name in $inputs) {
        $path = Join-Path $PWD $name
        $common += @('--mount',"type=bind,source=$path,target=/src/$name,readonly")
    }
    $target = 'type=volume,source=odin-validation-target,target=/src/target'
    if ($Action -eq 'Build') {
        $common += @('--mount',$target)
        foreach ($volume in @('src','cache','index')) {
            $common += @('--mount',"type=volume,source=odin-validation-$volume,target=/usr/local/cargo/registry/$volume")
        }
        $setup = 'cargo fetch --locked --target x86_64-unknown-linux-gnu; '
        if ($Offline) {
            $common += @('--network','none')
            $setup = ''
        }
        $build = $setup + 'cfg=$(python3 tools/servo_visibility.py --cache /usr/local/cargo/registry/cache --target /src/target); ' +
            'cargo --config $cfg build --offline --locked -p odin-engine -p odin-servo-check --features odin-engine/media; ' +
            'sha256sum /src/target/debug/libodin_engine.so > /src/target/odin-' + $revision + '.sha256'
        docker @common $Image bash -ec $build
    } else {
        $suite = $Action.ToLowerInvariant()
        if ($suite -ne 'public') { $common += @('--network','none') }
        elseif ($Offline) { throw 'The public sample requires networking' }
        $out = Join-Path $PWD "out/servo-linux/$revision"
        New-Item -ItemType Directory -Force -Path $out | Out-Null
        $id = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssfffZ')
        $common += @('--mount',"$target,readonly",'--mount',"type=bind,source=$out,target=/out")
        $test = 'sha256sum -c /src/target/odin-' + $revision + '.sha256; ' +
            'python3 -m checks.adapter --library /src/target/debug/libodin_engine.so --revision ' + $revision +
            ' --suite ' + $suite + ' --out /out/' + $suite + '-' + $id
        docker @common $Image bash -ec $test
    }
    if ($LASTEXITCODE) { throw "Servo $Action exited $LASTEXITCODE" }
} finally {
    Pop-Location
}
