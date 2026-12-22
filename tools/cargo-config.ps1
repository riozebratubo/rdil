<#
.SYNOPSIS
    Lets an rdil app outside this repository build with plain cargo and with an IDE's
    rust-analyzer, as build.ps1 builds it (RDIL_VERSIONS.md, "Which rdil checkout builds an app").

.DESCRIPTION
    An app names rdil's crates by version (rdil = "1"); build.ps1 hands cargo a config that
    patches them to a tree on every build. This writes that config where cargo finds it by
    itself, the app's .cargo\config.toml, and, when the app has no rust-toolchain.toml, a copy of
    the tree's (the nightly rdil is built with).

    The tree is the one build.ps1 would take: the rdil checkout found as -RdilRoot, RDIL_ROOT, the
    app's rdil-root.txt, else this checkout -- another checkout's own cargo-config.ps1 does the
    work -- and in it what the app's Manifest.json "rdil" says: a version (installed now when it
    is not) or "local" (the working tree; -LocalRdil forces it).

    Both files say where rdil is on this machine: keep them out of the app's git. Run this again
    after changing "rdil" or the checkout. A member of this repository's workspace (samples\*)
    needs neither.

.EXAMPLE
    .\tools\cargo-config.ps1 ..\myapp
    .\tools\cargo-config.ps1 ..\myapp -LocalRdil
    .\tools\cargo-config.ps1 ..\myapp -RdilRoot D:\work\rdil-next
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)] [string] $Project = '',
    [switch] $LocalRdil,
    [string] $RdilRoot = ''
)
$ErrorActionPreference = 'Stop'
if (-not $Project) { throw 'name the app: its folder, relative to the current folder or full -- ..\myapp' }

$here = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'rdil-root.ps1')
$found = Resolve-RdilRoot $RdilRoot $Project $here
if ($found -ne (Get-RdilFullPath $here)) { exit (Invoke-RdilAt $found 'tools\cargo-config.ps1' $PSBoundParameters) }

. (Join-Path $PSScriptRoot 'rdil-install\use.ps1')
$dir = (Resolve-Path -LiteralPath $Project).Path
if (-not (Test-Path -LiteralPath (Join-Path $dir 'Cargo.toml'))) { throw "no Cargo.toml in $dir" }
$cargoDir = Join-Path $dir '.cargo'
$config = Join-Path $cargoDir 'config.toml'
New-Item -ItemType Directory -Force -Path $cargoDir | Out-Null
$u = Get-RdilUse -App $dir -Local:$LocalRdil -ConfigOut $config
if ($u.Member) {
    if (-not (Get-ChildItem -LiteralPath $cargoDir -Force)) { Remove-Item -LiteralPath $cargoDir }
    Write-Host "$dir is a member of this repository's workspace: cargo builds it as it is."
    return
}
Write-Host "rdil        $($u.Tree)$(if ($u.Version -and $u.Version -ne 'local') { " (version $($u.Version))" } else { ' (the working tree)' })"
Write-Host "wrote       $config"

$toolchain = Join-Path $dir 'rust-toolchain.toml'
$treeToolchain = Join-Path $u.Tree 'rust-toolchain.toml'
if (-not (Test-Path -LiteralPath $toolchain)) {
    Copy-Item -LiteralPath $treeToolchain -Destination $toolchain
    Write-Host "wrote       $toolchain (the tree's)"
} elseif ((Get-Content -Raw -LiteralPath $toolchain) -ne (Get-Content -Raw -LiteralPath $treeToolchain)) {
    Write-Host "kept        $toolchain, which is not the tree's: cargo builds with the toolchain it names"
}
