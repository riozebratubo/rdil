# rdil-ui's layout against DIL's (dil/runtime: Item, Rectangle, anchors, the incremental
# pass): gen.py's scripts through ui_run.cpp and the Rust twin
# (crates/rdil-ui/examples/ui_run.rs); lists the scripts whose lines differ.
#   .\run.ps1 [-Count 300] [-Seed 1] [-NoBuild] [-Mode items|layout|paint|text|anim]
# -Mode leaves the later slices out of the scripts; `anim` adds AnimatedImages, whose ticks
# wait 25 ms each for the decode workers (slow: a few hundred scripts).
# UI_DETAIL=1 in the environment makes both runners print every frame to stderr
# (run one script by hand through each and diff).
param([int]$Count = 300, [int]$Seed = 1, [switch]$NoBuild, [string]$Mode = '')
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$rust = Resolve-Path (Join-Path $here '..\..')
$work = Join-Path $here 'out'
New-Item -ItemType Directory -Force $work | Out-Null
if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    if (-not (Test-Path (Join-Path $cb 'CMakeCache.txt'))) {
        & $cmake -S $here -B $cb -A x64 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not configure' }
    }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not build' }
    Push-Location $rust
    cargo build --release -p rdil-ui --example ui_run
    $ok = $LASTEXITCODE
    Pop-Location
    if ($ok -ne 0) { throw 'the Rust runner did not build' }
}
$sd = Join-Path $work 'scripts'
if (Test-Path $sd) { Remove-Item -Recurse -Force $sd }
python (Join-Path $here 'gen.py') $sd $Count $Seed $Mode | Out-Null
$list = Join-Path $sd 'list.txt'
$cppOut  = Join-Path $work 'dil.txt'
$rustOut = Join-Path $work 'rdil.txt'
Get-Content $list | & (Join-Path $work 'cpp\Release\ui_run.exe') | Set-Content -Encoding utf8NoBOM $cppOut
Get-Content $list | & (Join-Path $rust 'target\release\examples\ui_run.exe') | Set-Content -Encoding utf8NoBOM $rustOut
$a = @(Get-Content $cppOut)
$b = @(Get-Content $rustOut)
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 20) { "$(Split-Path -Leaf (($a[$i] ?? $b[$i]) -split ' ')[0])" }
    }
}
"$($a.Count) scripts, $differ differ"
