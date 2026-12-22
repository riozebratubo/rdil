<#
.SYNOPSIS
    DIL's tests\runtime-fast-frames\cases.ps1 against rdilc: the Animator types and the
    animations rdilc runs in fast frames, case for case.

.DESCRIPTION
    Runs rdilc on every cases\*.dil (with the controls, as DIL's ran gen-controls). A
    case's first line says what must happen:

        // expect: ok             rdilc succeeds without a warning
        // expect: <text>         rdilc fails, and <text> is part of what it prints

    and, for an ok case, any number of lines after it, each a regular expression over the
    Rust rdilc wrote (DIL's were plain text over its C++; rewritten for rdil's emits:
    `.set_fast(dil_moves_, n, f)` is `cx.tree.anim_set_fast(it, &[n moves], f)`,
    `dil::fast_touch` and `::dil_fw` are `cx.tree.fast_touch(`):

        // has: <regex>           the generated .rs holds a match
        // lacks: <regex>         ...and none

    rdilc is built first unless -NoBuild. Generated files go to build\rdil-fast-cases\.

.EXAMPLE
    .\tests\runtime-fast-frames\cases.ps1
    .\tests\runtime-fast-frames\cases.ps1 -Filter notfast
#>
[CmdletBinding()]
param([switch] $NoBuild, [switch] $Quiet, [string] $Filter = '')

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$root = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$rdilc = Join-Path $rust 'target\debug\rdilc.exe'
$controls = Join-Path $rust 'controls'
$out = Join-Path $root 'build\rdil-fast-cases'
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
    $dir = Join-Path $out $case.BaseName
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    $ErrorActionPreference = 'Continue'
    $text = (& $rdilc $case.FullName --controls $controls -o $dir 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $rc = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $why = @()
    if ($want -eq 'ok') {
        if ($rc -ne 0 -or $text -match 'warning') { $why += $text }
        else {
            $rs = (Get-ChildItem $dir -Filter '*.rs' | ForEach-Object { Get-Content -Raw $_.FullName }) -join "`n"
            foreach ($l in $lines | Select-Object -Skip 1) {
                if ($l -match '^//\s*has:\s*(.+)$' -and $rs -notmatch $Matches[1]) { $why += "missing: $($Matches[1])" }
                elseif ($l -match '^//\s*lacks:\s*(.+)$' -and $rs -match $Matches[1]) { $why += "present: $($Matches[1])" }
            }
        }
    } elseif ($rc -eq 0 -or -not $text.Contains($want)) { $why += $text }
    $ok = $why.Count -eq 0
    if ($ok) { $passed++ } else { $failed++ }
    if (-not $Quiet -or -not $ok) {
        Write-Host ("{0}  {1}" -f $(if ($ok) { 'PASS' } else { 'FAIL' }), $case.Name)
        if (-not $ok) { ($why -join "`n") -split "`n" | Select-Object -First 6 | ForEach-Object { Write-Host "      $_" } }
    }
}
Write-Host ("fast-frame cases: {0} passed, {1} failed" -f $passed, $failed)
exit $failed
