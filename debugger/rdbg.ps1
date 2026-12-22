<#
.SYNOPSIS
    Builds rdbg and rdil-dap if they are not built (or -Build), and opens rdbg on a project.

.EXAMPLE
    .\debugger\rdbg.ps1 -Project samples\blank
    .\debugger\rdbg.ps1 -Project tests\debugger-lines -Break kinds\kinds.dil:51 -Run
#>
param([string] $Project = '', [string] $Break = '', [switch] $Run, [switch] $Build)
$ErrorActionPreference = 'Stop'
$rust = Split-Path $PSScriptRoot -Parent
$exe = Join-Path $rust 'target\debug\rdbg.exe'
if ($Build -or -not (Test-Path $exe) -or -not (Test-Path (Join-Path $rust 'target\debug\rdil-dap.exe'))) {
    Push-Location $rust
    try { cargo build -p rdbg -p rdil-dap; if ($LASTEXITCODE) { throw 'cargo build failed' } } finally { Pop-Location }
}
$a = @()
if ($Project) { $a += (Resolve-Path $Project).Path }
if ($Break) {
    $file, $line = $Break -split ':(?=\d+$)'
    if ($Project -and -not [IO.Path]::IsPathRooted($file)) { $file = Join-Path (Resolve-Path $Project).Path $file }
    $a += "--break=$((Resolve-Path $file).Path):$line"
}
if ($Run) { $a += '--run' }
Start-Process $exe -ArgumentList $a
