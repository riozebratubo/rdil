# rdilc's emitter against dilc's (DECISIONS D25): every screen in screens.txt compiled by
# dilc into C++ and by rdilc into Rust, both run headless through the same scripts of
# property writes and frames; the item frames and draw lists are hashed and compared.
#   .\run.ps1 [-Count 40] [-Seed 1] [-NoBuild] [-List some.txt -Work out\some]
# -List: another file beside screens.txt naming the screens; -Work: its own folder here, so the
# whole list's build stays as it is.
# Lists the scripts that differ, and the screens rdilc cannot emit yet with what is missing.
# SCREEN_DETAIL=1 makes both runners print every frame, vertex and command to stderr.
param([int]$Count = 40, [int]$Seed = 1, [switch]$NoBuild, [string]$List = 'screens.txt', [string]$Work = 'out')
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$rust = Resolve-Path (Join-Path $here '..\..')
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$work = Join-Path $here $Work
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
if (Test-Path (Join-Path $work 'scripts')) { Remove-Item -Recurse -Force (Join-Path $work 'scripts') }
$said = python (Join-Path $here 'gen.py') $repo $work $dilc $rdilc $Count $Seed --list $List
if ($LASTEXITCODE -ne 0) { throw 'gen.py failed' }
if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    # configured again each time: the list of generated screens may have changed
    & $cmake -S $here -B $cb -A x64 "-DOUT=$($work -replace '\\', '/')" "-DDIL_ROOT=$($repo -replace '\\', '/')" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not configure' }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not build' }
    $env:CARGO_TARGET_DIR = Join-Path $rust 'target\screen-parity'
    Push-Location (Join-Path $work 'rs')
    cargo build --release
    $ok = $LASTEXITCODE
    Pop-Location
    $env:CARGO_TARGET_DIR = $null
    if ($ok -ne 0) { throw 'the Rust runner did not build' }
}
$list = Join-Path $work 'list.txt'
$a = @(Get-Content $list | & (Join-Path $work 'cpp\Release\screen_run.exe'))
$b = @(Get-Content $list | & (Join-Path $rust 'target\screen-parity\release\screen_run.exe'))
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 20) { "$((($a[$i] ?? $b[$i]) -split ' ')[0..1] -join ' ')" }
    }
}
$said
"$($a.Count) scripts, $differ differ"
