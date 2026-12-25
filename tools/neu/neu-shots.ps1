<#
.SYNOPSIS
    Builds the neu style's gallery (samples\neu) for Windows and takes its window as PNGs,
    in the mode the system is in and in the other one.

.DESCRIPTION
    The shots are the app's own --shot; for the other mode, after a --click on the Dark
    switch of the gallery's header card. The preview shoots the rest of the gallery:
        .\tools\preview.ps1 -App samples\neu -Style neu --no-panel --no-watch --no-font-pull `n            --shot g.bmp ControlsGallery --scroll gallery=1500 [--dark]

.EXAMPLE
    .\tools\neu\neu-shots.ps1 -Out $env:TEMP\neu
    .\tools\neu\neu-shots.ps1 -Out $env:TEMP\neu -NoBuild
#>
[CmdletBinding()]
param(
    # Where the PNGs go.
    [Parameter(Mandatory)] [string] $Out,
    [switch] $NoBuild
)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
if (-not $NoBuild) {
    & (Join-Path $root 'build.ps1') 'samples\neu' -Platform windows
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
}
$exe = Join-Path $root 'out\neu-win64\neu.exe'
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
Add-Type -AssemblyName System.Drawing

# name, then the clicks before the shot (window pixels): the header card's Dark switch.
$shots = @(
    @{ Name = 'neu-gallery';       Clicks = @() },
    @{ Name = 'neu-gallery-other'; Clicks = @('68,162') }
)
foreach ($s in $shots) {
    $bmp = Join-Path $Out "$($s.Name).bmp"
    $png = Join-Path $Out "$($s.Name).png"
    $a = @()
    foreach ($c in $s.Clicks) { $a += '--click'; $a += $c }
    $a += '--shot'; $a += "`"$bmp`""; $a += '--shot-frames'; $a += '90'
    $p = Start-Process $exe -ArgumentList $a -PassThru
    if (-not $p.WaitForExit(30000)) { $p.Kill(); throw "$($s.Name): the app did not exit" }
    $b = [System.Drawing.Bitmap]::FromFile($bmp)
    $b.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    Remove-Item $bmp
    Write-Host $png
}
