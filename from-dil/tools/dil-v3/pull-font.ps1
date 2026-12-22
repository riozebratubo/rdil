<#
.SYNOPSIS
    Copies the font the device draws with into build\preview\, so the preview
    measures text exactly as the phone does.

.DESCRIPTION
    src/main.cpp loads the first of /system/fonts/Roboto-Regular.ttf,
    NotoSans-Regular.ttf or DroidSans.ttf that exists, so this pulls the same
    one. Both builds rasterise with ImGui's stb_truetype, so the same face means
    the same metrics -- and dp measured in a preview screenshot compares
    directly with dp measured on the device.

    The file is vendor property and lands in the gitignored build\ tree; it is
    not committed. Without it the preview falls back to a Windows face and says
    so in its title bar.

    The preview runs this itself when the face a device preset asks for is not
    there yet, passing -Out and -Name.

.EXAMPLE
    .\tools\dil-v3\pull-font.ps1 -Serial <serial>
    .\tools\dil-v3\pull-font.ps1 -Serial <serial> -Name other-phone.ttf
#>
[CmdletBinding()]
param(
    [string] $Serial = $env:ANDROID_SERIAL,
    [string] $Out    = (Join-Path (Split-Path (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) -Parent) 'build\preview'),   # rdil's build\preview (this copy is under from-dil\)

    # What to call it. One file per device preset, so two handsets with
    # different system faces can each be measured with their own.
    [string] $Name   = 'Roboto-Regular.ttf',

    # Also pull the other weights and slants of the families a screen can name,
    # under the device's own file names, so `font.family` and `font.weight`
    # resolve in the preview exactly as they do on the phone (v7 stage 3).
    [bool] $Family = $true
)

$ErrorActionPreference = 'Stop'

$sdk = $env:ANDROID_SDK_ROOT
if (-not $sdk) { $sdk = $env:ANDROID_HOME }
if (-not $sdk) { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
$adb = Join-Path $sdk 'platform-tools\adb.exe'
if (-not (Test-Path $adb)) { throw "adb not found: $adb" }

$target = if ($Serial) { @('-s', $Serial) } else { @() }

if (-not $Serial) {
    $attached = @(& $adb devices | Select-Object -Skip 1 |
                  Where-Object { $_ -match '\sdevice\s*$' })
    if ($attached.Count -eq 0) { throw 'no device attached' }
    if ($attached.Count -gt 1) {
        $attached | ForEach-Object { Write-Host "  $_" }
        throw 'more than one device attached; pass -Serial <serial>'
    }
}

# The same order src/main.cpp tries, so the preview gets the face the app
# actually loaded.
$candidates = @(
    '/system/fonts/Roboto-Regular.ttf',
    '/system/fonts/NotoSans-Regular.ttf',
    '/system/fonts/DroidSans.ttf'
)

$found = $null
foreach ($c in $candidates) {
    $probe = (& $adb @target shell "[ -f $c ] && echo yes" 2>$null)
    if ($probe -match 'yes') { $found = $c; break }
}
if (-not $found) { throw "none of the expected faces exist on the device: $($candidates -join ', ')" }

New-Item -ItemType Directory -Force -Path $Out | Out-Null
$dest = Join-Path $Out $Name

& $adb @target pull $found $dest
if ($LASTEXITCODE) { throw "adb pull failed for $found" }

# The rest of the family, under the names the device uses: dil_preview's
# resolver looks for <Family>-<Weight><Italic>.ttf, which is Android's own
# convention, so what is here is what a screen can ask for.
if ($Family) {
    $wanted = @()
    foreach ($fam in 'Roboto', 'NotoSerif', 'RobotoMono', 'RobotoCondensed') {
        foreach ($w in 'Thin', 'Light', 'Regular', 'Medium', 'Bold', 'Black') {
            $wanted += "$fam-$w.ttf"
            $wanted += "$fam-${w}Italic.ttf"
        }
        $wanted += "$fam-Italic.ttf"
    }
    $wanted += 'DroidSansMono.ttf'

    $there = @(& $adb @target shell 'ls /system/fonts' 2>$null | ForEach-Object { "$_".Trim() })
    $got = 0
    foreach ($f in ($wanted | Sort-Object -Unique)) {
        if ($there -notcontains $f) { continue }
        $to = Join-Path $Out $f
        if (Test-Path $to) { $got++; continue }
        & $adb @target pull "/system/fonts/$f" $to 2>$null | Out-Null
        if ($LASTEXITCODE -eq 0) { $got++ }
    }
    Write-Host ("family faces in {0}: {1}" -f $Out, $got)
}

$size = (Get-Item $dest).Length
Write-Host ''
Write-Host ("{0} -> {1}  ({2:N0} bytes)" -f $found, $dest, $size)
Write-Host 'dil_add_preview() looks here by default; --font overrides it.'
