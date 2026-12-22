<#
.SYNOPSIS
    Compiles every example in the beginners' guides (docs\beginners\) and in From DIL to rdil
    (docs\FROM_DIL_TO_RDIL.md): DIL's tests\guide-beginners\beginners-docs-test.ps1.

.DESCRIPTION
    A thin wrapper over tests\guide-docs\doc_examples.py, which does the work: every ```dil
    block is checked by rdilc (the language), and those with Rust native bodies are built in
    scratch apps (rustc); every ```req and ```qry block is checked. A block marked `fragment`
    is skipped. -NoBuild: rdilc's checks only.

.EXAMPLE
    .\tests\guide-beginners\beginners-docs-test.ps1
    .\tests\guide-beginners\beginners-docs-test.ps1 -NoBuild
#>
[CmdletBinding()]
param([switch] $NoBuild)

$ErrorActionPreference = 'Stop'
$rust = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$docs = @(Get-ChildItem (Join-Path $rust 'docs\beginners') -Filter '*.md' | Sort-Object Name | ForEach-Object { $_.FullName })
$docs += Join-Path $rust 'docs\FROM_DIL_TO_RDIL.md'
$a = @()
if ($NoBuild) { $a += '--no-build' }
& python (Join-Path $rust 'tests\guide-docs\doc_examples.py') @a @docs
exit $LASTEXITCODE
