# Which rdil checkout builds an app, for the build scripts (RDIL_VERSIONS.md, "Which rdil checkout
# builds an app"). Dot-source it. The first of:
#   1. -RdilRoot <dir> on the command line;
#   2. RDIL_ROOT in the environment;
#   3. rdil-root.txt, the nearest at or above the app's folder: its first line that is neither empty
#      nor a # comment names the folder, relative to the file's own folder, or full;
#   4. the checkout whose script runs.
# The checkout found then decides as before: the app's Manifest.json "rdil" names a version (an
# install, made from that checkout's tags) or "local" (its working tree).

# An rdil checkout: rust-toolchain.toml, rdilc\Cargo.toml and crates\rdil\Cargo.toml.
function Test-RdilCheckout([string] $Dir) {
    return [bool]($Dir -and (Test-Path -LiteralPath (Join-Path $Dir 'rust-toolchain.toml') -PathType Leaf) -and
                  (Test-Path -LiteralPath (Join-Path $Dir 'rdilc\Cargo.toml') -PathType Leaf) -and
                  (Test-Path -LiteralPath (Join-Path $Dir 'crates\rdil\Cargo.toml') -PathType Leaf))
}

# The full path of $Path, relative ones from the current location (not the process's folder).
function Get-RdilFullPath([string] $Path) {
    return $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path).TrimEnd('\', '/')
}

# The nearest rdil-root.txt at or above $Dir: @{ Path; From }, or $null.
function Read-RdilRootFile([string] $Dir) {
    $d = $Dir
    while ($d) {
        $f = Join-Path $d 'rdil-root.txt'
        if (Test-Path -LiteralPath $f -PathType Leaf) {
            $line = Get-Content -LiteralPath $f | ForEach-Object { $_.Trim() } |
                Where-Object { $_ -and -not $_.StartsWith('#') } | Select-Object -First 1
            if (-not $line) { throw "$f names no folder" }
            $p = if ([IO.Path]::IsPathRooted($line)) { $line } else { Join-Path $d $line }
            return @{ Path = [IO.Path]::GetFullPath($p).TrimEnd('\', '/'); From = $f }
        }
        $up = Split-Path -Parent $d
        if (-not $up -or $up -eq $d) { break }
        $d = $up
    }
    return $null
}

# The checkout that builds the app in $App (a folder, or '' when there is none), with $Here the
# checkout whose script runs.
function Resolve-RdilRoot([string] $Explicit, [string] $App, [string] $Here) {
    $pick = $null
    if ($Explicit) {
        $pick = @{ Path = Get-RdilFullPath $Explicit; From = '-RdilRoot' }
    } elseif ($env:RDIL_ROOT) {
        $pick = @{ Path = Get-RdilFullPath $env:RDIL_ROOT; From = 'RDIL_ROOT' }
    } elseif ($App -and (Test-Path -LiteralPath $App -PathType Container)) {
        $pick = Read-RdilRootFile (Get-RdilFullPath $App)
    }
    if (-not $pick) { return (Get-RdilFullPath $Here) }
    if (-not (Test-RdilCheckout $pick.Path)) {
        throw "$($pick.From) names $($pick.Path), which is not an rdil checkout (no rust-toolchain.toml, rdilc\Cargo.toml and crates\rdil\Cargo.toml in it)"
    }
    return $pick.Path
}

# Hands the work to another checkout's own $Script (build.ps1, tools\preview.ps1,
# tools\cargo-config.ps1) with the same arguments, so its scripts and its crates go together;
# returns that script's exit code. RDIL_ROOT is that checkout for the call, and what it was before
# afterwards.
function Invoke-RdilAt([string] $Root, [string] $Script, [hashtable] $Bound) {
    $b = @{} + $Bound
    $b.Remove('RdilRoot') | Out-Null
    $saved = $env:RDIL_ROOT
    Write-Host "rdil        $Root (its $Script does this)"
    try {
        $env:RDIL_ROOT = $Root
        $global:LASTEXITCODE = 0
        & (Join-Path $Root $Script) @b | Out-Host
        return [int]$LASTEXITCODE
    } finally {
        $env:RDIL_ROOT = $saved
    }
}
