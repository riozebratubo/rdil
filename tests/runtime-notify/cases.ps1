<#
.SYNOPSIS
    DIL's tests\runtime-notify\cases.ps1 against rdilc: the Notification.*, SystemToast.*
    and Work.* builtins and the Notification facts, case for case.

.DESCRIPTION
    Runs rdilc on every cases\*.dil. A case's first line says what must happen:

        // expect: ok             rdilc succeeds without a warning (the Rust it wrote is
                                  compiled by the suite's crate for ok_builtins.dil)
        // expect: <text>         rdilc fails, and <text> is part of what it prints

    rdilc is built first unless -NoBuild. Generated files go to build\rdil-notify-cases\.

.EXAMPLE
    .\tests\runtime-notify\cases.ps1
#>
[CmdletBinding()]
param([switch] $NoBuild, [switch] $Quiet, [string] $Filter = '')

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$root = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$rdilc = Join-Path $rust 'target\debug\rdilc.exe'
$out = Join-Path $root 'build\rdil-notify-cases'
New-Item -ItemType Directory -Force $out | Out-Null
if (-not $NoBuild) {
    Push-Location $rust
    $ErrorActionPreference = 'Continue'
    cargo build -q -p rdilc 2>&1 | Out-Host
    $ErrorActionPreference = 'Stop'
    Pop-Location
}

$passed = 0; $failed = 0
foreach ($case in Get-ChildItem (Join-Path $PSScriptRoot 'cases') -Filter '*.dil' | Where-Object { $_.Name -like "*$Filter*" }) {
    $first = (Get-Content $case.FullName -TotalCount 1)
    $want = ($first -replace '^//\s*expect:\s*', '').Trim()
    $ErrorActionPreference = 'Continue'
    $text = (& $rdilc $case.FullName -o $out 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $rc = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $ok = if ($want -eq 'ok') { $rc -eq 0 -and $text -notmatch 'warning' } else { $rc -ne 0 -and $text.Contains($want) }
    if ($ok) { $passed++ } else { $failed++ }
    if (-not $Quiet -or -not $ok) {
        Write-Host ("{0}  {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $case.Name)
        if (-not $ok) { $text -split "`n" | Select-Object -First 6 | ForEach-Object { Write-Host "      $_" } }
    }
}
Write-Host ("notify cases: {0} passed, {1} failed" -f $passed, $failed)
exit $failed
