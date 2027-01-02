<#
.SYNOPSIS
    Builds the rdil command-line tool (tools/rdil-cli) for this desktop and puts it here, at the root of the checkout.

.DESCRIPTION
    rdil.exe on Windows; rdil-linux-<arch> and rdil-macos on Linux and macOS, where this hands over to
    update-rdil-cli.sh. The copy there is replaced. It is not in git: each machine builds its own.

    The tool works with the rdil checkout it is in, so put this folder on PATH rather than copying it
    somewhere else. What it does is in tools/rdil-cli/README.md.

.EXAMPLE
    .\update-rdil-cli.ps1
    .\update-rdil-cli.ps1 -Clean
#>
[CmdletBinding()]
param(
    # Build again from scratch.
    [switch] $Clean
)
$ErrorActionPreference = 'Stop'

if ($IsLinux -or $IsMacOS) {
    $pass = @(if ($Clean) { '--clean' })
    & bash (Join-Path $PSScriptRoot 'update-rdil-cli.sh') @pass
    exit $LASTEXITCODE
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'cargo was not found (install-deps-windows.ps1)' }
$dest = Join-Path $PSScriptRoot 'rdil.exe'

# The tree's own toolchain and none of the caller's cargo settings.
$names = 'RUSTFLAGS', 'CARGO_TARGET_DIR', 'CARGO_BUILD_TARGET', 'RUSTUP_TOOLCHAIN'
$saved = @{}
foreach ($n in $names) { if (Test-Path "Env:$n") { $saved[$n] = (Get-Item "Env:$n").Value; Remove-Item "Env:$n" } }
Push-Location $PSScriptRoot
try {
    $ErrorActionPreference = 'Continue'   # cargo's progress is on stderr
    if ($Clean) { & cargo clean -q --release -p rdil-cli -p rdil-install }
    & cargo build --offline --release -p rdil-cli
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code) { throw "the tool did not build (exit $code)" }
} finally {
    Pop-Location
    foreach ($n in $saved.Keys) { Set-Item "Env:$n" $saved[$n] }
}

try { Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'target\release\rdil-cli.exe') -Destination $dest -Force }
catch { throw "could not replace $dest; is an rdil still running (an install takes minutes)? $($_.Exception.Message)" }

Write-Host ''
Write-Host "-> $dest"
$onPath = ($env:PATH -split ';' | ForEach-Object { $_.TrimEnd('\') }) -contains $PSScriptRoot
if (-not $onPath) { Write-Host "   (add $PSScriptRoot to PATH to run it as rdil)" }
