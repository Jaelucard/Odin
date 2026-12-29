function Get-OdinFileHash {
    param([Parameter(Mandatory)][string]$Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.FileStream]::new(
            $Path,
            [IO.FileMode]::Open,
            [IO.FileAccess]::Read,
            [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
        )
        try {
            $bytes = $sha.ComputeHash($stream)
        } finally {
            $stream.Dispose()
        }
    } finally {
        $sha.Dispose()
    }
    return ([BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant()
}

function Test-OdinRetryableMoveError {
    param([Parameter(Mandatory)][Exception]$Exception)
    $base = $Exception.GetBaseException()
    if (!($base -is [IO.IOException] -or $base -is [UnauthorizedAccessException])) {
        return $false
    }
    $hr = $base.HResult
    if ($hr -ge 0 -or (($hr -band 0x7FFF0000) -ne 0x00070000)) {
        return $false
    }
    $code = $hr -band 0xFFFF
    return $code -eq 5 -or $code -eq 32
}

function Test-OdinStageName {
    param(
        [Parameter(Mandatory)][string]$SourceLeaf,
        [string]$DestinationLeaf
    )
    if ($DestinationLeaf) {
        return $SourceLeaf -match ('^' + [regex]::Escape($DestinationLeaf) + '\.staging-[0-9a-fA-F]{32}$')
    }
    return $SourceLeaf -match '^[^\\/:*?"<>|]+\.staging-[0-9a-fA-F]{32}$'
}

function Assert-OdinStageUnchanged {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][System.Collections.IDictionary]$Expected
    )
    $entries = @([IO.Directory]::EnumerateFileSystemEntries($Root, '*', [IO.SearchOption]::TopDirectoryOnly))
    if ($entries.Count -ne $Expected.Count) {
        throw "Staged files changed before publish in $Root"
    }
    foreach ($entry in $entries) {
        $attrs = [IO.File]::GetAttributes($entry)
        if (($attrs -band ([IO.FileAttributes]::Directory -bor [IO.FileAttributes]::ReparsePoint)) -ne 0) {
            throw "Unexpected directory or reparse point in staging directory: $entry"
        }
        $leaf = [IO.Path]::GetFileName($entry)
        if (!$Expected.Contains($leaf)) {
            throw "Unexpected staged file before publish: $leaf"
        }
    }
    foreach ($key in $Expected.Keys) {
        $name = [string]$key
        if (!$name -or $name.IndexOfAny([char[]]@('\', '/')) -ge 0 -or $name -eq '.' -or $name -eq '..') {
            throw "Invalid staged component name: $name"
        }
        $full = Join-Path $Root $name
        if (!(Test-Path -LiteralPath $full -PathType Leaf)) {
            throw "Staged file missing before publish: $name"
        }
        $actual = Get-OdinFileHash -Path $full
        if ($actual -cne [string]$Expected[$key]) {
            throw "Staged file changed before publish: $name"
        }
    }
}

function Move-OdinPackage {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][System.Collections.IDictionary]$Components,
        [double]$TimeoutSeconds = 10.0,
        [int]$IntervalMs = 100
    )
    if ($TimeoutSeconds -lt 0) { throw 'TimeoutSeconds must be non-negative' }
    if ($IntervalMs -le 0) { throw 'IntervalMs must be positive' }
    if ($Components.Count -eq 0) { throw 'Expected component hashes are required' }
    if (![IO.Path]::IsPathRooted($Source) -or ![IO.Path]::IsPathRooted($Destination)) {
        throw 'Source and destination paths must be absolute'
    }
    $srcFull = [IO.Path]::GetFullPath($Source).TrimEnd('\', '/')
    $dstFull = [IO.Path]::GetFullPath($Destination).TrimEnd('\', '/')
    $srcParent = [IO.Path]::GetDirectoryName($srcFull)
    $dstParent = [IO.Path]::GetDirectoryName($dstFull)
    if (!$srcParent -or !$dstParent -or $srcParent -ine $dstParent -or $srcFull -ieq $dstFull) {
        throw "Refusing to move non-sibling paths: $srcFull -> $dstFull"
    }
    $srcLeaf = [IO.Path]::GetFileName($srcFull)
    $dstLeaf = [IO.Path]::GetFileName($dstFull)
    if (!(Test-OdinStageName -SourceLeaf $srcLeaf -DestinationLeaf $dstLeaf)) {
        throw "Refusing to move unverified stage directory: $srcFull"
    }
    if (!(Test-Path -LiteralPath $srcParent -PathType Container)) {
        throw "Missing output parent directory: $srcParent"
    }
    if (Test-Path -LiteralPath $dstFull) {
        throw "Refusing to replace an existing build in $dstFull"
    }
    if (!(Test-Path -LiteralPath $srcFull -PathType Container)) {
        throw "Missing staging directory: $srcFull"
    }
    if (([IO.File]::GetAttributes($srcFull) -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Refusing reparse point staging directory: $srcFull"
    }
    $stopwatch = [Diagnostics.Stopwatch]::StartNew()
    $deadlineMs = [long][Math]::Round($TimeoutSeconds * 1000.0)
    $attempt = 0
    while ($true) {
        if (Test-Path -LiteralPath $dstFull) {
            throw "Refusing to replace an existing build in $dstFull"
        }
        if (!(Test-Path -LiteralPath $srcFull -PathType Container)) {
            throw "Missing staging directory: $srcFull"
        }
        if (([IO.File]::GetAttributes($srcFull) -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
            throw "Refusing reparse point staging directory: $srcFull"
        }
        try {
            if ($attempt -gt 0) {
                Assert-OdinStageUnchanged -Root $srcFull -Expected $Components
            }
            [IO.Directory]::Move($srcFull, $dstFull)
            return
        } catch {
            if (!(Test-OdinRetryableMoveError -Exception $_.Exception)) {
                throw
            }
            $remaining = $deadlineMs - $stopwatch.ElapsedMilliseconds
            if ($remaining -le 0) {
                throw
            }
            $attempt += 1
            Start-Sleep -Milliseconds ([int][Math]::Min($IntervalMs, $remaining))
        }
    }
}

function Remove-OdinStage {
    param([Parameter(Mandatory)][string]$Path)
    if (![IO.Path]::IsPathRooted($Path)) {
        Write-Warning "Refusing to remove non-absolute staging path: $Path"
        return
    }
    $full = [IO.Path]::GetFullPath($Path).TrimEnd('\', '/')
    $leaf = [IO.Path]::GetFileName($full)
    if (!(Test-OdinStageName -SourceLeaf $leaf)) {
        Write-Warning "Refusing to remove unverified staging path: $full"
        return
    }
    try {
        if (!(Test-Path -LiteralPath $full)) {
            return
        }
        $attrs = [IO.File]::GetAttributes($full)
        if (($attrs -band [IO.FileAttributes]::ReparsePoint) -ne 0 -or ($attrs -band [IO.FileAttributes]::Directory) -eq 0) {
            Write-Warning "Refusing to remove non-directory or reparse point staging path: $full"
            return
        }
        $entries = @([IO.Directory]::EnumerateFileSystemEntries($full, '*', [IO.SearchOption]::TopDirectoryOnly))
        foreach ($entry in $entries) {
            $entryAttrs = [IO.File]::GetAttributes($entry)
            if (($entryAttrs -band ([IO.FileAttributes]::Directory -bor [IO.FileAttributes]::ReparsePoint)) -ne 0) {
                Write-Warning "Refusing to recurse into staging directory $full : $entry"
                return
            }
        }
        foreach ($entry in $entries) {
            [IO.File]::Delete($entry)
        }
        [IO.Directory]::Delete($full, $false)
    } catch {
        Write-Warning "Could not remove staging directory $full : $($_.Exception.Message)"
    }
}
