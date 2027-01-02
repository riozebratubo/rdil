<#
.SYNOPSIS
    Builds and runs an app's tests (<app>\tests, a crate of its own beside the app), wherever the app's
    folder is.

.DESCRIPTION
    The test crate names rdil's crates by version (rdil-test = "1"), as an app does; this hands cargo
    the config that patches them to an rdil tree, as build.ps1 does for the app (RDIL_VERSIONS.md). The
    checkout is -RdilRoot, RDIL_ROOT, the rdil-root.txt at or above the app, else this one; its working
    tree is what the tests build against, and its target\ is shared.

    (tests\rdil-test.ps1 runs the suites of rdil itself.)

.EXAMPLE
    .\tools\test-app.ps1 samples\habits
    .\tools\test-app.ps1 samples\testingguide -Test split_test
    .\tools\test-app.ps1 ..\myapp -Test split_test -TestArgs '-silent','-o','out.xml,junit'
#>
[CmdletBinding()]
param(
    # the app's folder (or its test crate's), relative to the current folder or full
    [Parameter(Mandatory, Position = 0)] [string] $App,
    # the [[test]] programs to run; every one unless said
    [string[]] $Test = @(),
    # cargo features of the test crate's
    [string[]] $Features = @(),
    # handed to the test programs
    [string[]] $TestArgs = @(),
    [string] $RdilRoot = ''
)
$ErrorActionPreference = 'Stop'
$here = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'rdil-root.ps1')
$found = Resolve-RdilRoot $RdilRoot $App $here
if ($found -ne (Get-RdilFullPath $here)) { exit (Invoke-RdilAt $found 'tools\test-app.ps1' $PSBoundParameters) }

. (Join-Path $PSScriptRoot 'rdil-install\use.ps1')
$dir = (Resolve-Path -LiteralPath $App).Path
if (Test-Path -LiteralPath (Join-Path $dir 'tests\Cargo.toml')) { $dir = Join-Path $dir 'tests' }
$u = Get-RdilUse -App $dir -Local
$cargo = @('test') + (Get-RdilCargoArgs $u) + @('--target-dir', $u.Target)
foreach ($t in $Test) { $cargo += @('--test', $t) }
if ($Features) { $cargo += @('--features', ($Features -join ',')) }
if ($TestArgs) { $cargo += @('--') + $TestArgs }
# from the tree, for its toolchain
Push-Location $u.Tree
try {
    $ErrorActionPreference = 'Continue'
    & cargo @cargo 2>&1 | ForEach-Object { "$_" } | Where-Object { -not (Test-RdilPatchNoise $_) }
    $code = $LASTEXITCODE
} finally { Pop-Location }
exit $code
