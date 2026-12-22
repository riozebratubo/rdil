<#
.SYNOPSIS
  D88: the README and guide examples run on both sides and compared (tools/docs/doc_parity.py).

.DESCRIPTION
  doc_parity.py extract writes each section's runnable examples as screens (rdil's block,
  with DIL's as its C++ twin); tools/screen-parity/gen.py --style material compiles them with
  dilc and rdilc against the controls; both runners drive the same scripts headless and the
  hashes of every frame are compared; doc_parity.py report turns the result into the rows.

    .\tools\docs\doc_parity.ps1 [-Count 12] [-NoBuild]
#>
param([int]$Count = 12, [int]$Seed = 1, [switch]$NoBuild, [string]$Style = 'material')
$ErrorActionPreference = 'Stop'
$rust = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$sp = Join-Path $rust 'tools\screen-parity'
$work = Join-Path $rust 'build\doc-parity\run'
New-Item -ItemType Directory -Force $work | Out-Null
$dilc = Join-Path $repo 'build\dilc\bin\dilc.exe'
if (-not (Test-Path $dilc)) { throw "no dilc at $dilc; build DIL's compiler first" }
if (-not $NoBuild) {
    Push-Location $rust
    cargo build --release -p rdilc
    $ok = $LASTEXITCODE
    Pop-Location
    if ($ok -ne 0) { throw 'rdilc did not build' }
}
$rdilc = Join-Path $rust 'target\release\rdilc.exe'
$listFile = Join-Path $rust 'build\doc-parity\list.txt'
$nolink = Join-Path $rust 'build\doc-parity\nolink.txt'
$rsExe = Join-Path $rust "target\doc-parity\release\screen_run_$Style.exe"
$vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
# Rounds: an example the C++ runner cannot link (a platform library of DIL's it does not
# link) is written to nolink.txt and left out of the next round.
for ($round = 1; $round -le 4; $round++) {
    python (Join-Path $PSScriptRoot 'doc_parity.py') extract
    if ($LASTEXITCODE -ne 0) { throw 'doc_parity.py extract failed' }
    if (Test-Path (Join-Path $work 'scripts')) { Remove-Item -Recurse -Force (Join-Path $work 'scripts') }
    $said = python (Join-Path $sp 'gen.py') $repo $work $dilc $rdilc $Count $Seed --style $Style --list $listFile
    if ($LASTEXITCODE -ne 0) { throw 'gen.py failed' }
    Set-Content -Path (Join-Path $work 'gen.txt') -Value $said
    if ($NoBuild) { break }
    $cb = Join-Path $work 'cpp'
    & $cmake -S $sp -B $cb -A x64 "-DOUT=$($work -replace '\\', '/')" "-DSTYLE=$Style" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not configure' }
    $log = & $cmake --build $cb --config Release -- /nologo /verbosity:minimal 2>&1
    if ($LASTEXITCODE -eq 0) { break }
    $found = @($log | ForEach-Object { if ("$_" -match '(doc\d+)\.dil\.obj : error LNK\d+: unresolved external symbol .*?dil::(\w+)::') { "$($matches[1]) $($matches[2])" } } | Sort-Object -Unique)
    if ($found.Count -eq 0) { $log | Where-Object { "$_" -match 'error' } | Select-Object -First 20 | ForEach-Object { "$_" }; throw 'the C++ runner did not build' }
    "round $round`: $($found.Count) example(s) need a library the runner does not link"
    Add-Content -Path $nolink -Value $found
}
if (-not $NoBuild) {
    $env:CARGO_TARGET_DIR = Join-Path $rust 'target\doc-parity'
    Push-Location (Join-Path $work 'rs')
    cargo build --release 2>&1 | Select-String -Pattern '^error' -Context 0,6 | Select-Object -First 20 | ForEach-Object { "$_" }
    $ok = $LASTEXITCODE
    Pop-Location
    $env:CARGO_TARGET_DIR = $null
    if ($ok -ne 0) { throw 'the Rust runner did not build' }
}
# (in Python: PowerShell's pipe to a native program re-encodes what it hands over)
python (Join-Path $PSScriptRoot 'doc_parity.py') run (Join-Path $work 'cpp\Release\screen_run.exe') $rsExe
if ($LASTEXITCODE -ne 0) { throw 'doc_parity.py run failed' }
python (Join-Path $PSScriptRoot 'doc_parity.py') report
