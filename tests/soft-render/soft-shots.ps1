<#
.SYNOPSIS
    The sample apps' pages drawn by rdil's software renderer and by its OpenGL backend,
    and how far apart the two sets of pictures are.

.DESCRIPTION
    Builds tests\soft-render twice -- with the `soft` feature into target\, with `gl` into
    target-gl\ -- runs both, and compares build\soft-shots\soft with build\soft-shots\gl
    by compare.py (DIL's); build\soft-shots\diff gets a picture of each pair.

    The two are not the same to the pixel: an anti-aliased edge is worked out differently.
    A page is a difference worth looking at past a fraction of a percent of its pixels.
    Known ones: a ShaderEffect, which the software renderer does not run (the `color` and
    `effects` pages).

    With -Dil <folder of pictures> the software renderer's are also compared with DIL's
    own (its tests\soft-render\soft-shots.ps1 leaves them in build\soft-shots-soft\shots):
    those are the same renderer ported, and should not differ by a pixel.

.EXAMPLE
    .\tests\soft-render\soft-shots.ps1
    .\tests\soft-render\soft-shots.ps1 -Dil ..\dil\build\soft-shots-soft\shots
#>
param(
    [string] $Dil,
    [switch] $Strict
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
$out  = Join-Path $root 'build\soft-shots'

Push-Location $here
try {
    $ErrorActionPreference = 'Continue'
    $b = & cargo build --features soft 2>&1
    if ($LASTEXITCODE -ne 0) { $b | Select-Object -Last 30 | ForEach-Object { "$_" }; throw 'soft-shots.ps1: the software build failed' }
    & (Join-Path $here 'target\debug\soft_shots.exe') (Join-Path $out 'soft') | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'soft-shots.ps1: a page did not draw (software renderer)' }
    $b = & cargo build --features gl --target-dir target-gl 2>&1
    if ($LASTEXITCODE -ne 0) { $b | Select-Object -Last 30 | ForEach-Object { "$_" }; throw 'soft-shots.ps1: the OpenGL build failed' }
    & (Join-Path $here 'target-gl\debug\soft_shots.exe') (Join-Path $out 'gl') | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'soft-shots.ps1: a page did not draw (OpenGL)' }
} finally { Pop-Location }

$extra = @()
if ($Strict) { $extra = @('--strict') }
'OpenGL against the software renderer:'
& python (Join-Path $here 'compare.py') (Join-Path $out 'gl') (Join-Path $out 'soft') --out (Join-Path $out 'diff') @extra
$code = $LASTEXITCODE
if ($Dil) {
    "DIL's software renderer against rdil's:"
    & python (Join-Path $here 'compare.py') $Dil (Join-Path $out 'soft') --tol 0 --strict
    if ($LASTEXITCODE -ne 0) { $code = $LASTEXITCODE }
}
"pictures: $out"
exit $code
