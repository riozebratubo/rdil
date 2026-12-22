<#
.SYNOPSIS
    rdil's Windows suite (DIL's tools\windows\windows-suite.ps1, R9): the Windows host
    driven from outside, with DIL's own drivers pointed at rdil's builds (-ExePath).
.DESCRIPTION
      1  samples-gl-d3d11  every sample built with the OpenGL fallback, --renderer gl
                           against d3d11, within DIL's tolerance (each channel +-2 over
                           99.9 % of the pixels)
      2  device-loss       --lose-device: the frame after a lost device is the frame
      3  geometry, input, uia, open   tools\windows\*-test.ps1 / uia-smoke.ps1 on rdil's
                           blank (uia: built with -Accessibility) and openprobe
      4  theme             only with -Theme: it flips the user's dark mode and text size
                           for a few seconds (and puts them back)
      5  runtime-windows   the rdil-test suite (the Windows global, a stand-in host)
    The samples are built first (build.ps1). One table at the end and an exit code of the
    number of failures.

    Every windowed run waits on OutputDebugString: when a debug-output listener holds the
    DBWIN buffer without reading it, each log line takes 10 s and the drivers' waits run
    out ("no window"). `python tools\dbwin-owner.py` says whether that is so.
.EXAMPLE
    tools\windows\windows-suite.ps1
    tools\windows\windows-suite.ps1 -Theme
#>
param([switch] $Theme, [switch] $NoBuild)
$ErrorActionPreference = 'Continue'
$rust = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$root = Split-Path $rust -Parent
$drivers = Join-Path $root 'tools\windows'
$work = Join-Path $rust 'target\windows-suite'
New-Item -ItemType Directory -Force $work | Out-Null
$rows = New-Object System.Collections.Generic.List[object]
function Row($suite, $ok, $note) { $script:rows.Add([pscustomobject]@{ Suite = $suite; Result = $(if ($ok) { 'PASS' } else { 'FAIL' }); Note = $note }) }
function Build($sample, $extra) {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $rust 'build.ps1') -Platform windows -Debug -Project (Join-Path $rust "samples\$sample") @extra 2>&1 | Select-Object -Last 1 | ForEach-Object { Write-Host $_ }
    $exe = Join-Path $rust "out\$sample-win64-debug\$sample.exe"
    $to = Join-Path $work ("$sample" + ($extra -join '') + '.exe')
    if (Test-Path $exe) { Copy-Item $exe $to -Force; return $to }
    return $null
}
function Shot($exe, $path, $more) {
    Remove-Item $path -ErrorAction SilentlyContinue
    $p = Start-Process $exe -ArgumentList (@('--shot', $path, '--shot-frames', '14') + $more) -PassThru
    if (-not $p.WaitForExit(120000)) { $p.Kill() }
}

$samples = @('blank', 'multiwin', 'openprobe')
$gl = @{}; $plain = @{}
if (-not $NoBuild) {
    foreach ($s in $samples) {
        $gl[$s] = Build $s @('-Gl')
        $plain[$s] = Build $s @()
    }
    $a11y = Build 'blank' @('-Accessibility')
} else {
    foreach ($s in $samples) { $gl[$s] = Join-Path $work "$s-Gl.exe"; $plain[$s] = Join-Path $work "$s.exe" }
    $a11y = Join-Path $work 'blank-Accessibility.exe'
}

# 1
Write-Host '=== samples-gl-d3d11 ===' -ForegroundColor Cyan
$gd = Join-Path $work 'gl'; $dd = Join-Path $work 'd3d'
Remove-Item $gd, $dd -Recurse -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $gd, $dd | Out-Null
foreach ($s in $samples) {
    if (-not $gl[$s] -or -not (Test-Path $gl[$s])) { continue }
    Shot $gl[$s] (Join-Path $gd "$s.bmp") @('--renderer', 'gl')
    Shot $gl[$s] (Join-Path $dd "$s.bmp") @('--renderer', 'd3d11')
}
$cmp = & python (Join-Path $drivers 'compare-shots.py') $gd $dd --tolerance 2 --fraction 0.001 2>&1 | ForEach-Object { "$_" }
$cmp | ForEach-Object { Write-Host $_ }
Row 'samples-gl-vs-d3d11' (@($cmp | Where-Object { $_ -cmatch 'DIFF|MISSING' }).Count -eq 0 -and @(Get-ChildItem $gd -Filter *.bmp).Count -gt 0) "$($cmp | Select-Object -Last 1), tolerance 2 / 0.1 %"

# 2
Write-Host '=== device-loss ===' -ForegroundColor Cyan
$ref = Join-Path $work 'loss\ref.bmp'; $lost = Join-Path $work 'loss\lost.bmp'
New-Item -ItemType Directory -Force (Split-Path $ref) | Out-Null
if ($plain['blank'] -and (Test-Path $plain['blank'])) {
    Shot $plain['blank'] $ref @('--renderer', 'd3d11')
    Shot $plain['blank'] $lost @('--renderer', 'd3d11', '--lose-device', '4')
    $same = (Test-Path $ref) -and (Test-Path $lost) -and ((Get-FileHash $ref).Hash -eq (Get-FileHash $lost).Hash)
    Row 'device-loss' $same 'the frame after a lost device equals the frame without one'
} else { Row 'device-loss' $false 'blank was not built' }

# 3, 4
$tests = @(
    @('geometry-test', $plain['blank']),
    @('input-test', $plain['blank']),
    @('uia-smoke', $a11y),
    @('open-test', $plain['openprobe'])
)
if ($Theme) { $tests += , @('theme-test', $plain['blank']) }
foreach ($t in $tests) {
    Write-Host "=== $($t[0]) ===" -ForegroundColor Cyan
    # Windows PowerShell: these Add-Type System.Drawing / UIAutomation (not in pwsh)
    $o = & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $drivers "$($t[0]).ps1") -ExePath $t[1] 2>&1 | ForEach-Object { "$_" }
    $code = $LASTEXITCODE
    $o | ForEach-Object { Write-Host $_ }
    $bad = @($o | Where-Object { $_ -match '^FAIL' })
    Row $t[0] ($code -eq 0 -and $bad.Count -eq 0) ("{0} checks passed" -f @($o | Where-Object { $_ -match '^PASS' }).Count)
}

# 5
Write-Host '=== runtime-windows ===' -ForegroundColor Cyan
Push-Location $rust
$o = & cargo test -p rdil-test-runtime-windows 2>&1 | ForEach-Object { "$_" }
Pop-Location
$tot = $o | Select-String 'Totals: (\d+) passed, (\d+) failed' | Select-Object -Last 1
Row 'runtime-windows' ($tot -and [int]$tot.Matches[0].Groups[2].Value -eq 0) "$($tot.Line)"

Write-Host ''
Write-Host '=== summary ===' -ForegroundColor Cyan
($rows | Format-Table -AutoSize | Out-String -Width 200) -split "`r?`n" | ForEach-Object { Write-Host $_ }
$failed = @($rows | Where-Object { $_.Result -eq 'FAIL' }).Count
exit ([Math]::Min($failed, 127))
