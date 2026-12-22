# The controls library against DIL's (R8; DECISIONS D25, D58, D59): every screen in
# controls.txt compiled by dilc against dil/controls (C++ bodies) and by rdilc against
# controls (Rust bodies), in one style, both run headless through the same scripts;
# the item frames and draw lists are hashed and compared, as run.ps1 does for the
# screens that use no control.
#   .\controls.ps1 [-Style material] [-Count 40] [-Seed 1] [-NoBuild] [-List controls.txt]
#   .\controls.ps1 -Style all      every style, one after the other
# A runner pair a style (out-controls\<style>): a style's Theme registers fonts, toast
# and pull looks for the whole process in DIL, so two styles do not share one.
# Differences screen by screen: python by_screen.py --style <style>.
param([string]$Style = 'material', [int]$Count = 40, [int]$Seed = 1, [switch]$NoBuild, [string]$List = 'controls.txt', [string]$Work = 'out-controls')
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
if ($Style -eq 'all') {
    foreach ($s in 'material', 'simple', 'fluent', 'cupertino', 'materialyou', 'material2', 'materialp') {
        "== $s"
        & (Join-Path $here 'controls.ps1') -Style $s -Count $Count -Seed $Seed -NoBuild:$NoBuild -List $List -Work $Work
    }
    return
}
$rust = Resolve-Path (Join-Path $here '..\..')
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
# (-Work: another folder, out\controls say, which git does not keep)
$work = Join-Path $here "$Work\$Style"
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
$said = python (Join-Path $here 'gen.py') $repo $work $dilc $rdilc $Count $Seed --style $Style --list $List
if ($LASTEXITCODE -ne 0) { throw 'gen.py failed' }
$rsExe = Join-Path $rust "target\screen-parity-controls\release\screen_run_$Style.exe"
if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    # configured again each time: the list of generated screens may have changed
    & $cmake -S $here -B $cb -A x64 "-DOUT=$($work -replace '\\', '/')" "-DDIL_ROOT=$($repo -replace '\\', '/')" "-DSTYLE=$Style" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not configure' }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not build' }
    # one target folder for every style: the crates under the runners are built once
    $env:CARGO_TARGET_DIR = Join-Path $rust 'target\screen-parity-controls'
    Push-Location (Join-Path $work 'rs')
    cargo build --release
    $ok = $LASTEXITCODE
    Pop-Location
    $env:CARGO_TARGET_DIR = $null
    if ($ok -ne 0) { throw 'the Rust runner did not build' }
}
$list = Join-Path $work 'list.txt'
$a = @(Get-Content $list | & (Join-Path $work 'cpp\Release\screen_run.exe'))
$b = @(Get-Content $list | & $rsExe)
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 20) { "$((($a[$i] ?? $b[$i]) -split ' ')[0..1] -join ' ')" }
    }
}
$said
"$Style`: $($a.Count) scripts, $differ differ"
