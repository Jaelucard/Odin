function Set-OdinWindowsEnvironment {
    if ($env:OS -ne 'Windows_NT' -or ![Environment]::Is64BitProcess) {
        throw 'Use x64 PowerShell on Windows'
    }
    $root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
    $local = Join-Path $root '.local\win'
    $tools = @()
    if (Test-Path -LiteralPath "$root\.local\cargo\bin\rustup.exe") {
        $env:CARGO_HOME = "$root\.local\cargo"
        $env:RUSTUP_HOME = "$root\.local\rustup"
        $tools += "$env:CARGO_HOME\bin"
    }
    $env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-msvc'
    if (Test-Path -LiteralPath "$local\vs\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64\cl.exe") {
        $vc = "$local\vs\VC\Tools\MSVC\14.44.35207"
        $sdk = "$local\sdk"
        $env:VCToolsInstallDir = "$vc\"
        $env:VCINSTALLDIR = "$local\vs\VC\"
        $env:VSINSTALLDIR = "$local\vs\"
        $env:WindowsSdkDir = "$sdk\"
        $env:WindowsSDKVersion = '10.0.26100.0\'
        $env:UniversalCRTSdkDir = "$sdk\"
        $env:UCRTVersion = '10.0.26100.0'
        $env:VisualStudioVersion = '17.0'
        $env:VSCMD_ARG_TGT_ARCH = 'x64'
        $env:VSCMD_ARG_HOST_ARCH = 'x64'
        $inc = "$sdk\Include\10.0.26100.0"
        $libs = "$sdk\Lib\10.0.26100.0"
        $env:INCLUDE = "$vc\include;$vc\atlmfc\include;$inc\ucrt;$inc\shared;$inc\um;$inc\winrt;$inc\cppwinrt"
        $env:LIB = "$vc\lib\x64;$vc\atlmfc\lib\x64;$libs\ucrt\x64;$libs\um\x64"
        $tools += "$vc\bin\Hostx64\x64", "$sdk\bin\10.0.26100.0\x64"
    }
    if (Test-Path -LiteralPath "$local\llvm\bin\libclang.dll") {
        $env:LIBCLANG_PATH = "$local\llvm\bin"
    }
    if (!$env:LIBCLANG_PATH) {
        $env:LIBCLANG_PATH = Split-Path (Get-Command clang.exe -ErrorAction Stop).Source
    }
    $tools += $env:LIBCLANG_PATH
    foreach ($dir in @("$local\py\Scripts", "$local\bin")) {
        if (Test-Path -LiteralPath $dir -PathType Container) { $tools += $dir }
    }
    if (!$env:ODIN_MEDIA_PREFIX) {
        $env:ODIN_MEDIA_PREFIX = if (Test-Path -LiteralPath "$local\gst-1.28.10") {
            "$local\gst-1.28.10"
        } else {
            $env:GSTREAMER_1_0_ROOT_MSVC_X86_64
        }
    }
    if (!$env:ODIN_MEDIA_PREFIX -or ![IO.Path]::IsPathRooted($env:ODIN_MEDIA_PREFIX)) {
        throw 'Set ODIN_MEDIA_PREFIX to the GStreamer MSVC x64 development installation'
    }
    $media = (Resolve-Path -LiteralPath $env:ODIN_MEDIA_PREFIX -ErrorAction Stop).Path.TrimEnd('\')
    foreach ($required in @('bin\gstreamer-1.0-0.dll', 'bin\pkg-config.exe', 'lib\gstreamer-1.0.lib',
            'bin\gstmse-1.0-0.dll', 'lib\gstmse-1.0.lib', 'lib\gstreamer-1.0\gstmse.dll',
            'lib\pkgconfig\gstreamer-1.0.pc', 'libexec\gstreamer-1.0\gst-plugin-scanner.exe')) {
        if (!(Test-Path -LiteralPath "$media\$required" -PathType Leaf)) { throw "Missing MSVC SDK file $media\$required" }
    }
    $env:CARGO_TARGET_DIR = "$root\target\win"
    New-Item -ItemType Directory -Path $env:CARGO_TARGET_DIR -Force | Out-Null
    $env:ODIN_MEDIA_PREFIX = $media
    $env:PKG_CONFIG = "$media\bin\pkg-config.exe"
    $env:PKG_CONFIG_LIBDIR = "$media\lib\pkgconfig"
    $env:PKG_CONFIG_PATH = $env:PKG_CONFIG_LIBDIR
    $env:GST_REGISTRY_1_0 = "$env:CARGO_TARGET_DIR\gst-registry.bin"
    $env:GST_PLUGIN_SYSTEM_PATH_1_0 = "$media\lib\gstreamer-1.0"
    $env:GST_PLUGIN_SCANNER_1_0 = "$media\libexec\gstreamer-1.0\gst-plugin-scanner.exe"
    foreach ($gstVar in @('GST_PLUGIN_PATH_1_0', 'GST_PLUGIN_PATH', 'GST_PLUGIN_SYSTEM_PATH', 'GST_PLUGIN_SCANNER', 'GST_REGISTRY')) {
        Remove-Item -Path "Env:$gstVar" -ErrorAction SilentlyContinue
    }
    $env:Path = (($tools + "$media\bin" + ($env:Path -split ';')) | Where-Object { $_ } | Select-Object -Unique) -join ';'
    $env:PYTHON = (Get-Command python.exe -ErrorAction Stop).Source
    $moz = "$local\downloads\libmozjs-x86_64-pc-windows-msvc.tar.gz"
    if (Test-Path -LiteralPath $moz) {
        if ((Get-FileHash -LiteralPath $moz -Algorithm SHA256).Hash -ne '0c27eeb99fdf441f38c67f7eee84bbfc47ec095d2e52f0773ef8724571c182bd') {
            throw 'The cached mozjs-sys 153.8.0-0 archive has an unexpected checksum'
        }
        $env:MOZJS_ARCHIVE = $moz
    }
    $env:CMAKE_GENERATOR = 'Ninja'
    if (!$env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '3' }
}
