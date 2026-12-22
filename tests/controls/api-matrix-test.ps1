<#
.SYNOPSIS
    rdil's API matrix (DIL's tests\controls-core\api-matrix-test.ps1): which of the
    members the shipped controls share each control of controls takes, compiled
    with rdilc alone (api_matrix.py) and held to api-matrix.txt -- DIL's table, so a
    member a control takes in DIL and not in rdil fails here.

.EXAMPLE
    .\tests\controls\api-matrix-test.ps1
    .\tests\controls\api-matrix-test.ps1 -Update
#>
[CmdletBinding()]
param([switch] $Quiet, [switch] $Update)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$rdilc = if ($env:RDILC) { $env:RDILC } else { Join-Path $rust 'target\release\rdilc.exe' }
if (-not (Test-Path $rdilc)) { throw "no rdilc at $rdilc; cargo build --release -p rdilc" }
$work = Join-Path $rust 'target\api-matrix'
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force -Path $work | Out-Null

$more = @()
if ($Update) { $more += '--update' }
$out = & python -B (Join-Path $PSScriptRoot 'api_matrix.py') $rdilc (Join-Path $rust 'controls') $work `
    (Join-Path $PSScriptRoot 'api-matrix.txt') @more 2>&1 | ForEach-Object { "$_" }
$code = $LASTEXITCODE
if ($code -ne 0 -or -not $Quiet) { $out | Write-Host }
exit $code
