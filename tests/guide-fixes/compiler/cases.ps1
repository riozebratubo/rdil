<#
.SYNOPSIS
    DIL's tests\guide-fixes\compiler\cases.ps1 against rdilc: the 2026-10-19 guide-bug
    fixes' regression cases, case for case.

.DESCRIPTION
    Runs rdilc on every cases\*.dil (with the controls; files under cases\lib\ are helpers
    a case imports). A case's first line says what must happen:

        // expect: ok             rdilc succeeds without a warning
        // expect: warning: <t>   rdilc succeeds and prints a warning containing <t>
        // expect: <text>         rdilc fails, and <text> is part of what it prints

    and a second line `// flags: <flags>` passes rdilc more (--accessibility). A file with
    a TestCase is compiled with --hooks, as a test crate builds it (rdil emits TestCases
    only there).

    DIL syntax-checked an ok case's C++ with the NDK's clang; here the
    rdil-test-guide-fixes crate compiles every ok case and runs c12's TestCase:

        cargo test -p rdil-test-guide-fixes

    rdilc is built first unless -NoBuild. Generated files go to build\rdil-guide-fixes\.

.EXAMPLE
    .\tests\guide-fixes\compiler\cases.ps1
    .\tests\guide-fixes\compiler\cases.ps1 -Filter c12
#>
[CmdletBinding()]
param([switch] $NoBuild, [switch] $Quiet, [string] $Filter = '')

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$root = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$rdilc = Join-Path $rust 'target\debug\rdilc.exe'
$controls = Join-Path $rust 'controls'
$out = Join-Path $root 'build\rdil-guide-fixes'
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
    $lines = Get-Content $case.FullName
    $want = ($lines[0] -replace '^//\s*expect:\s*', '').Trim()
    $flags = @()
    if ($lines.Count -gt 1 -and $lines[1] -match '^//\s*flags:\s*(.+)$') { $flags += ($Matches[1] -split '\s+') }
    if (($lines -join "`n") -match '(?m)^\w+\s*:\s*TestCase\b') { $flags += '--hooks' }
    $dir = Join-Path $out $case.BaseName
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    Push-Location (Split-Path $case.FullName)
    $ErrorActionPreference = 'Continue'
    $text = (& $rdilc $case.Name --controls $controls @flags -o $dir 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $rc = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    Pop-Location
    $warned = $text -match 'warning'
    $ok = if ($want -eq 'ok') { $rc -eq 0 -and -not $warned }
          elseif ($want.StartsWith('warning:')) { $rc -eq 0 -and $text.Contains($want.Substring(8).Trim()) }
          else { $rc -ne 0 -and $text.Contains($want) }
    if ($ok) { $passed++ } else { $failed++ }
    if (-not $Quiet -or -not $ok) {
        Write-Host ("{0}  {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $case.Name)
        if (-not $ok) { $text -split "`n" | Select-Object -First 6 | ForEach-Object { Write-Host "      $_" } }
    }
}
Write-Host ("guide-fixes compiler cases: {0} passed, {1} failed" -f $passed, $failed)
exit $failed
