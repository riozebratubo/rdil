<#
.SYNOPSIS
    Builds samples\thermostat as firmware for a Raspberry Pi Pico 2 (RP2350).

.DESCRIPTION
    Two builds and a link:

      1. the app, as a Rust static library for the Pico's processor, the standard
         library built with it (crates\rdil-host-embedded\pico\README.md says how
         and why);
      2. the board's C (crates\rdil-host-embedded\pico\rdil_board_pico.c) and that
         library, linked by the Pico SDK.

    Before them the app is run once on this PC, on a board in memory, and writes out
    its glyphs, which the firmware then draws from flash with no atlas page in memory
    (-NoBake leaves that out: the glyphs are made on the device).

    It needs an arm-none-eabi GCC and the Pico SDK: -Gcc and -Sdk, or PICO_SDK_PATH,
    or the ones DIL's tools\embedded\thermostat-pico.ps1 -Fetch put in a dil checkout
    beside this one. What comes out is build\thermostat-pico\thermostat.elf.

    Nobody has run that file: there was no board.

.EXAMPLE
    .\tools\embedded\thermostat-pico.ps1
    .\tools\embedded\thermostat-pico.ps1 -Define DIL_PICO_PIN_CS=5
#>
param(
    [string] $Gcc,
    [string] $Sdk,
    [string] $Board = 'pico2',
    [switch] $NoBake,
    [string[]] $Define = @()
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

# The toolchain: said, or beside this checkout where DIL's script fetches it.
foreach ($tools in (Join-Path $root 'build\toolchains'), (Join-Path (Split-Path -Parent $root) 'dil\build\toolchains')) {
    if (-not $Gcc) {
        $found = Get-ChildItem $tools -Directory -Filter 'xpack-arm-none-eabi-gcc-*' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($found) { $Gcc = $found.FullName }
    }
    if (-not $Sdk -and -not $env:PICO_SDK_PATH -and (Test-Path (Join-Path $tools 'pico-sdk\pico_sdk_init.cmake'))) { $Sdk = Join-Path $tools 'pico-sdk' }
}
if (-not $Sdk) { $Sdk = $env:PICO_SDK_PATH }
if (-not $Gcc -or -not (Test-Path (Join-Path $Gcc 'bin\arm-none-eabi-gcc.exe'))) { throw 'thermostat-pico.ps1: no arm-none-eabi GCC (-Gcc <folder>)' }
if (-not $Sdk -or -not (Test-Path (Join-Path $Sdk 'pico_sdk_init.cmake'))) { throw 'thermostat-pico.ps1: no Pico SDK (-Sdk <folder>, or PICO_SDK_PATH)' }

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs      = & $vswhere -latest -products * -property installationPath
$cmake   = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
$ninja   = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja\ninja.exe'
$work    = Join-Path $root 'build\thermostat-pico'
$pico    = Join-Path $root 'crates\rdil-host-embedded\pico'
$app     = Join-Path $root 'samples\thermostat'
# The app names rdil's crates by version: this tree's, as build.ps1 patches them in.
. (Join-Path $root 'tools\rdil-install\use.ps1')
$config  = (Get-RdilUse -App $app -Local).Config

$ErrorActionPreference = 'Continue'
Push-Location $app
try {
    if (-not $NoBake) {
        # The app run once on a PC, on a board in memory, and its glyphs written out: the
        # firmware carries them, and draws them from flash.
        $glyphs = Join-Path $root 'build\thermostat\glyphs.bin'
        New-Item -ItemType Directory -Force (Split-Path -Parent $glyphs) | Out-Null
        $env:THERMOSTAT_GLYPHS = ''
        $out = & cargo build --config $config --release --bin thermostat 2>&1
        if ($LASTEXITCODE -ne 0) { $out | Select-Object -Last 40 | ForEach-Object { "$_" }; throw 'thermostat-pico.ps1: the PC build failed' }
        & (Join-Path $app 'target\release\thermostat.exe') --tap 290,90 --tap 40,205 --bake-glyphs $glyphs (Join-Path $root 'build\thermostat\bake.bmp') | Out-Null
        if (-not (Test-Path $glyphs)) { throw 'thermostat-pico.ps1: the glyphs were not written' }
        $env:THERMOSTAT_GLYPHS = $glyphs
    } else { $env:THERMOSTAT_GLYPHS = '' }
    $out = & cargo build --config $config --release --lib '-Zbuild-std=std,panic_abort' -Zjson-target-spec --target (Join-Path $pico 'thumbv8m.main-rdil-eabi.json') 2>&1
    if ($LASTEXITCODE -ne 0) { $out | Select-Object -Last 40 | ForEach-Object { "$_" }; throw 'thermostat-pico.ps1: the Rust build failed' }
} finally { Pop-Location }
$lib = Join-Path $app 'target\thumbv8m.main-rdil-eabi\release\libthermostat_fw.a'

$env:PICO_SDK_PATH = $Sdk -replace '\\', '/'
$cfg = & $cmake -S $pico -B $work -G Ninja "-DCMAKE_MAKE_PROGRAM=$ninja" -DRDIL_APP=thermostat "-DRDIL_APP_LIB=$($lib -replace '\\', '/')" `
    "-DPICO_BOARD=$Board" -DPICO_PLATFORM=rp2350-arm-s "-DPICO_TOOLCHAIN_PATH=$($Gcc -replace '\\', '/')" `
    -DCMAKE_BUILD_TYPE=MinSizeRel -DPICO_NO_PICOTOOL=1 "-DRDIL_BOARD_DEFINES=$($Define -join ';')" 2>&1
if ($LASTEXITCODE -ne 0) { $cfg | Select-Object -Last 30 | ForEach-Object { "$_" }; throw 'thermostat-pico.ps1: the configure failed' }
$out = & $ninja -C $work thermostat 2>&1
if ($LASTEXITCODE -ne 0) {
    $out | Where-Object { "$_" -match 'error|FAILED|undefined reference|multiple definition|will not fit' } | Select-Object -First 40 | ForEach-Object { "$_" }
    throw 'thermostat-pico.ps1: the link failed'
}

$elf  = Join-Path $work 'thermostat.elf'
$size = (& (Join-Path $Gcc 'bin\arm-none-eabi-size.exe') $elf)[1] -split '\s+' | Where-Object { $_ }
"firmware: $elf"
"  flash  {0,9:N0} bytes (code, constants and the fonts; a Pico 2 has 4,194,304)" -f ([int]$size[0] + [int]$size[1])
"  RAM    {0,9:N0} bytes before it starts (a Pico 2 has 532,480; the rest is the heap and the stack)" -f ([int]$size[1] + [int]$size[2])
