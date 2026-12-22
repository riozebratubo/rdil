<#
.SYNOPSIS
    Builds an app's Android arm64 library as it ships, with extra compiler flags, and prints
    its stripped size and the sections that move: one row of a flag experiment.

.DESCRIPTION
    profile.ps1 -AsShipped with RDIL_RUSTFLAGS / RDIL_CFLAGS set (tools/android/sdk.ps1 appends
    them), then the library stripped as build.ps1 ships it. The unstripped copy stays in
    target\size-profiles\<pkg>-<Label>.so for reach.py / shapes.py. A change of RustFlags
    rebuilds every crate and the standard library (about 2.5 minutes for an app); a change
    of CFlags only the C crates.

.EXAMPLE
    .\tools\size\try_flags.ps1 -Project ..\myapp -Label base
    .\tools\size\try_flags.ps1 -Project ..\myapp -Label nounwind -CFlags '-fno-unwind-tables -fno-asynchronous-unwind-tables'
    .\tools\size\try_flags.ps1 -Project ..\myapp -Label nomir -RustFlags '-Zinline-mir=no'
#>
param([string] $Sample = 'blank', [string] $Project = '', [Parameter(Mandatory)] [string] $Label, [string] $RustFlags = '', [string] $CFlags = '')
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$was = $env:RDIL_RUSTFLAGS, $env:RDIL_CFLAGS
try {
    $env:RDIL_RUSTFLAGS, $env:RDIL_CFLAGS = $RustFlags, $CFlags
    $prof = @{ Name = $Label; AsShipped = $true }
    if ($Project) { $prof.Project = $Project } else { $prof.Sample = $Sample }
    $lib = & (Join-Path $PSScriptRoot 'profile.ps1') @prof | Select-Object -Last 1
} finally { $env:RDIL_RUSTFLAGS, $env:RDIL_CFLAGS = $was }
$bin = Join-Path $env:LOCALAPPDATA 'Android\Sdk\ndk\27.0.12077973\toolchains\llvm\prebuilt\windows-x86_64\bin'
$stripped = "$lib.stripped"
& (Join-Path $bin 'llvm-strip.exe') -o $stripped $lib
$secs = & (Join-Path $bin 'llvm-size.exe') -A $stripped | Where-Object { $_ -match '^\.(text|rodata|data\.rel\.ro|eh_frame|eh_frame_hdr|rela\.dyn)\s' } | ForEach-Object { ($_ -split '\s+')[0..1] -join ' ' }
"{0,-12} {1,10:N0}  {2}" -f $Label, (Get-Item $stripped).Length, ($secs -join '  ')
