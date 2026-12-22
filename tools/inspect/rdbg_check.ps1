<#
.SYNOPSIS
  D88: the live inspector and hot reload, driven with no hands on the desktop.

.DESCRIPTION
  1. builds samples\calculator with -Debug (the app's inspect server) and rdbg;
  2. starts the calculator and runs tools\inspect\inspect_probe.py against its pid (the
     protocol: hello, tree, props, set + put back, a read-only refusal, highlight, counts,
     snapshot, restore, a gone node, an unknown op);
  3. runs `rdbg --hidden --inspect-check=<pid>` (rdbg's Inspector engine: tree, props, set,
     put back, Pick on/off, counts, read from Dbg's properties);
  4. runs `rdbg --hidden --reload-check=samples\calculator` (hot reload: build and start under
     lldb-dap, write a property, Reload, the value is back in the new process).
  Each talks only to the process it started, by pid: another debug app on port 47321 (a DIL
  one) is never touched. Pick's press itself: tests\controls inspect_pick_test.

    .\tools\inspect\rdbg_check.ps1
    .\tools\inspect\rdbg_check.ps1 -NoBuild
#>
param([switch] $NoBuild)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$fail = 0
if (-not $NoBuild) {
    & (Join-Path $rust 'build.ps1') -Project (Join-Path $rust 'samples\calculator') -Platform windows -Debug | Out-Null
    Push-Location $rust
    try { & cargo build -p rdbg -p rdil-dap 2>&1 | Select-String -Pattern '^(error|warning)' | ForEach-Object { "$_" } } finally { Pop-Location }
}
$calc = Join-Path $rust 'out\calculator-win64-debug\calculator.exe'
$rdbg = Join-Path $rust 'target\debug\rdbg.exe'

$app = Start-Process $calc -PassThru
try {
    Start-Sleep -Seconds 4
    Write-Host '== the protocol (inspect_probe.py)'
    & python -I (Join-Path $PSScriptRoot 'inspect_probe.py') $app.Id --write
    if ($LASTEXITCODE) { $fail++ }
    Write-Host '== rdbg''s Inspector (--inspect-check)'
    $o = Join-Path $env:TEMP 'rdbg-inspect-check.txt'
    $d = Start-Process $rdbg -ArgumentList @('--hidden', "--inspect-check=$($app.Id)") -PassThru -RedirectStandardOutput $o
    if (-not $d.WaitForExit(60000)) { Stop-Process -Id $d.Id; 'TIMEOUT'; $fail++ }
    $lines = Get-Content $o
    $lines
    if ($lines[-1] -ne '0 failed') { $fail++ }
} finally {
    Stop-Process -Id $app.Id -ErrorAction SilentlyContinue
}

Write-Host '== hot reload (--reload-check)'
$o = Join-Path $env:TEMP 'rdbg-reload-check.txt'
$d = Start-Process $rdbg -ArgumentList @('--hidden', "--reload-check=$((Join-Path $rust 'samples\calculator') -replace '\\', '/')") -PassThru -RedirectStandardOutput $o
if (-not $d.WaitForExit(590000)) { Stop-Process -Id $d.Id; 'TIMEOUT'; $fail++ }
$lines = Get-Content $o
$lines
if ($lines[-1] -ne '0 failed') { $fail++ }
Write-Host "$fail part(s) failed"
if ($fail) { exit 1 }
