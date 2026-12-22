<#
.SYNOPSIS
  R17's check of dil2rdil: every DIL sample converted, and each converted app type-checked.

.DESCRIPTION
  For each folder of the repo's samples/ (or -Apps <folders>): dil2rdil <sample>
  build\dil2rdil\<name>, then `cargo check` of the result against this working tree
  (rdil-install use --local: the app is outside this repository's workspace, as a converted app is).
  A sample passes when the conversion runs and the converted app compiles; what dil2rdil
  could not translate is `rdil::todo_cxx!`, which compiles in a debug check. The table
  gives each one's native bodies, todo count and result; results.tsv keeps it.

    .\tests\dil2rdil\convert-samples.ps1                      # all samples
    .\tests\dil2rdil\convert-samples.ps1 -Only fetch,demo
    .\tests\dil2rdil\convert-samples.ps1 -From 0 -Limit 10     # in chunks (a full run is long)
    .\tests\dil2rdil\convert-samples.ps1 -NoCheck              # conversion only
#>
param(
    [string[]] $Only = @(),
    [string[]] $Apps = @(),
    [int] $From = 0,
    [int] $Limit = 1000,
    [switch] $NoCheck,
    [switch] $Release
)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
Set-Location $rust

. (Join-Path $rust 'tools\rdil-install\use.ps1')

cargo build -q -p dil2rdil
if ($LASTEXITCODE -ne 0) { throw 'dil2rdil did not build' }
$tool = Join-Path $rust 'target\debug\dil2rdil.exe'

if ($Apps.Count -gt 0) {
    $dirs = $Apps | ForEach-Object { Get-Item $_ }
} else {
    $dirs = Get-ChildItem (Join-Path $repo 'samples') -Directory | Where-Object { Test-Path (Join-Path $_.FullName 'CMakeLists.txt') } | Sort-Object Name
}
if ($Only.Count -gt 0) {
    $want = $Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ }
    $dirs = $dirs | Where-Object { $want -contains $_.Name }
}
$dirs = @($dirs | Select-Object -Skip $From -First $Limit)

$outRoot = Join-Path $rust 'build\dil2rdil'
New-Item -ItemType Directory -Force $outRoot | Out-Null
$results = Join-Path $outRoot 'results.tsv'
$rows = @()
$fail = 0
foreach ($d in $dirs) {
    $name = $d.Name
    $out = Join-Path $outRoot $name
    if (Test-Path $out) { Remove-Item -Recurse -Force $out }
    $line = & $tool $d.FullName $out 2>&1 | Out-String
    $convOk = ($LASTEXITCODE -eq 0)
    $natives = ''; $todos = ''
    if ($line -match 'native bodies (\d+)/(\d+) whole') { $natives = "$($Matches[1])/$($Matches[2])" }
    if ($line -match '(\d+) todo_cxx!') { $todos = $Matches[1] }
    $check = 'skipped'
    if ($convOk -and -not $NoCheck) {
        $u = Get-RdilUse -App $out -Local
        $args = @('check', '--manifest-path', $u.Manifest, '--config', $u.Config, '--target-dir', (Join-Path $rust 'target'), '--message-format', 'short')
        if ($Release) { $args += '--release' }
        $log = Join-Path $out 'check.log'
        & cargo @args 2>&1 | Where-Object { -not (Test-RdilPatchNoise "$_") } | Out-File -Encoding utf8 $log
        $check = if ($LASTEXITCODE -eq 0) { 'ok' } else { 'FAIL' }
    }
    if (-not $convOk) { $check = 'NOCONV' }
    if ($check -ne 'ok' -and $check -ne 'skipped') { $fail++ }
    $rows += [pscustomobject]@{ sample = $name; natives = $natives; todo = $todos; check = $check }
    "{0,-18} natives {1,-7} todo {2,-5} {3}" -f $name, $natives, $todos, $check | Write-Host
    if (-not $convOk) { Write-Host "  $($line.Trim())" }
}
$rows | ForEach-Object { "$($_.sample)`t$($_.natives)`t$($_.todo)`t$($_.check)" } | Add-Content $results
Write-Host ("{0} converted apps, {1} failed" -f $rows.Count, $fail)
if ($fail -gt 0) { exit 1 }
