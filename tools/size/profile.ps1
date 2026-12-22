<#
.SYNOPSIS
    Builds an app for reach.py: as it ships, but with the machine outliner and identical code
    folding off, so every byte stays in the function it came from.

.DESCRIPTION
    Into target\size (a target folder of its own: the flags are every crate's), then copied to
    target\size-profiles\<app>[-<Name>].so, kept to compare with later. Prints the size that
    ships too when -Ship is given (the build of build.ps1).

.EXAMPLE
    .\tools\size\profile.ps1 -Sample blank -Name before
    python tools\size\reach.py target\size-profiles\blank-before.so retained 60
#>
# -AsShipped: keep the outliner and identical code folding (what build.ps1 ships, with its symbols
# and line tables): the build to set beside DIL's unstripped build/arm64-v8a-<app>/libmain.so,
# which is built that way (tools/size/shapes.py). Into target\size-shipped.
# An app outside this repository's workspace (..\myapp) builds against this working tree, as
# build.ps1 -LocalRdil does.
param([string] $Sample = 'blank', [string] $Project = '', [string] $Name = '', [switch] $Ship, [switch] $AsShipped)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $rust 'tools\android\sdk.ps1')
. (Join-Path $rust 'tools\rdil-install\use.ps1')
$dir = if ($Project) { (Resolve-Path $Project).Path } else { Join-Path $rust "samples\$Sample" }
$use = Get-RdilUse -App $dir -Local
$pkg = $use.Package
$was = $env:RDIL_RUSTFLAGS, $env:RDIL_TARGET_DIR, $env:RDIL_APP_MANIFEST, $env:RDIL_CARGO_CONFIG
try {
    if ($AsShipped) {
        $env:RDIL_TARGET_DIR = Join-Path $rust 'target\size-shipped'
    } else {
        $env:RDIL_RUSTFLAGS = "$($was[0]) -Cllvm-args=-enable-machine-outliner=never -Clink-arg=-Wl,--icf=none"
        $env:RDIL_TARGET_DIR = Join-Path $rust 'target\size'
    }
    if (-not $use.Member) { $env:RDIL_APP_MANIFEST, $env:RDIL_CARGO_CONFIG = $use.Manifest, $use.Config }
    $b = Build-RustAndroid -Tools (Find-AndroidTools) -Root $rust -CargoPackage $pkg -Abi 'arm64-v8a' -MinSdk 24 -Features @()
} finally { $env:RDIL_RUSTFLAGS, $env:RDIL_TARGET_DIR, $env:RDIL_APP_MANIFEST, $env:RDIL_CARGO_CONFIG = $was }
$to = Join-Path $rust 'target\size-profiles'
New-Item -ItemType Directory -Force $to | Out-Null
$file = Join-Path $to "$pkg$(if ($Name) { "-$Name" }).so"
Copy-Item $b.Library $file -Force
$file
if ($Ship) {
    (& (Join-Path $rust 'build.ps1') -Project $dir -OutDir target\size-out *>&1 | ForEach-Object { "$_" }) -match 'bytes$'
}
