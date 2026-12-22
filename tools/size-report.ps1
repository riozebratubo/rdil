<#
.SYNOPSIS
    Where the bytes went (rdil's copy of DIL's tools/size-report.ps1): ELF section sizes,
    a per-feature table, the largest symbols, and the APK's entries.

.DESCRIPTION
    The per-feature table charges every defined symbol of the unstripped libmain.so to the
    crate its name is in -- and for rdil-ui to its module -- and maps that to an rdil feature
    (tools/size/features.py): a runtime module, a generated screen or the controls library,
    the renderer, a host, an opt-in module, Rust's std. LTO inlines freely, so a symbol is
    charged to the function it ended up in; what has no Rust name is "C code and data".

    The library is the one the last Android build left unstripped (build.ps1 builds
    target\<triple>\release\examples\libmain.so), or -So names one. -Baseline names an older
    one; the table then shows each feature before, after and the difference. For the
    finest view (function by function, why it is there) see tools\size\README.md
    (profile.ps1 + reach.py).

    -Windows lists the exes build.ps1 -Platform windows left in out\ instead.

.EXAMPLE
    .\tools\size-report.ps1 -Sample blank
    .\tools\size-report.ps1 -So target\size-profiles\blank-before.so -Baseline target\size-profiles\blank-after.so
#>
[CmdletBinding()]
param(
    [string] $Sample = 'blank',
    [string] $Project = '',
    [ValidateSet('arm64-v8a', 'armeabi-v7a')] [string] $Abi = 'arm64-v8a',
    [int]    $Top = 25,
    [string] $So,
    [string] $Baseline,
    [string] $Apk,
    [switch] $Windows
)

$ErrorActionPreference = 'Stop'
$rust = $PSScriptRoot | Split-Path -Parent

if ($Windows) {
    Get-ChildItem (Join-Path $rust 'out') -Filter *.exe -ErrorAction SilentlyContinue | Sort-Object Length -Descending |
        ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.Name }
    return
}

$sdk = $env:ANDROID_SDK_ROOT
if (-not $sdk) { $sdk = $env:ANDROID_HOME }
if (-not $sdk) { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
$ndk = Get-ChildItem (Join-Path $sdk 'ndk') -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1 -ExpandProperty FullName
$llvmBin = Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin'
$nm = Join-Path $llvmBin 'llvm-nm.exe'

$dir = if ($Project) { (Resolve-Path $Project).Path } else { Join-Path $rust "samples\$Sample" }
$pkg = (Select-String -Path (Join-Path $dir 'Cargo.toml') -Pattern '^\s*name\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$triple = if ($Abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'armv7-linux-androideabi' }
if (-not $So) {
    $So = Get-ChildItem (Join-Path $rust 'target') -Recurse -Filter 'libmain.so' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match [regex]::Escape("$triple\release\examples") } |
        Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
}
if (-not $So -or -not (Test-Path $So)) { throw "no unstripped libmain.so for $triple yet: .\build.ps1 -Project $dir (or pass -So)" }
if (-not $Apk) { $Apk = Join-Path $rust "out\$pkg.apk" }
Write-Host "library: $So"

Write-Host '=== ELF sections (stripped view) ===' -ForegroundColor Cyan
& (Join-Path $llvmBin 'llvm-size.exe') -A -d $So |
    Where-Object { $_ -match '^\s*\.' } |
    ForEach-Object {
        $p = ($_ -split '\s+') | Where-Object { $_ }
        if ($p.Count -ge 2 -and [int64]$p[1] -gt 0) { '{0,-24} {1,10:N0}' -f $p[0], [int64]$p[1] }
    }

Write-Host ''
Write-Host '=== Per-feature size (symbol bytes, by crate and module) ===' -ForegroundColor Cyan
$py = @((Join-Path $rust 'tools\size\features.py'), $nm, $So)
if ($Baseline) { $py += (Resolve-Path $Baseline).Path }
$py += @('--app', $pkg)
& python @py

Write-Host ''
Write-Host "=== Largest $Top symbols ===" -ForegroundColor Cyan
& $nm --print-size --size-sort --demangle --radix=d $So 2>$null |
    Select-Object -Last $Top |
    ForEach-Object {
        $p = $_ -split '\s+', 4
        if ($p.Count -ge 4) { '{0,10:N0}  {1}  {2}' -f [int64]$p[1], $p[2], $p[3] }
    } | Sort-Object { -[int64](($_.Trim() -split '\s+')[0] -replace ',', '') }

if (Test-Path $Apk) {
    Write-Host ''
    Write-Host '=== APK entries (compressed / uncompressed) ===' -ForegroundColor Cyan
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [System.IO.Compression.ZipFile]::OpenRead($Apk)
    try {
        $zip.Entries | Sort-Object CompressedLength -Descending | ForEach-Object {
            '{0,10:N0} {1,10:N0}  {2}' -f $_.CompressedLength, $_.Length, $_.FullName
        }
    } finally { $zip.Dispose() }
    Write-Host ''
    Write-Host ('{0,10:N0}             TOTAL APK' -f (Get-Item $Apk).Length)
}
