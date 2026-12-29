# rdil-search against DIL's dil/search: made-up names, needles and rules scored by both
# (search_dump.cpp and crates/rdil-search/examples/search_dump.rs); lists the lines that
# differ. Run it after a change to either engine.
#   .\run.ps1                      builds both dumpers, runs them
#   .\run.ps1 -NoBuild             reuses the last builds
#   .\run.ps1 -Count N -Seed S     how many cases, and which
# DIL's checkout is beside this one, or where $env:DIL_ROOT says.
param([switch]$NoBuild, [int]$Count = 200000, [uint32]$Seed = 1)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$rust = (Resolve-Path (Join-Path $here '..\..')).Path
$dil  = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }
$work = Join-Path $here 'build'
New-Item -ItemType Directory -Force $work | Out-Null

if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    & $cmake -S $here -B $cb -A x64 "-DDIL_ROOT=$($dil -replace '\\', '/')" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'the C++ dumper did not configure' }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ dumper did not build' }
    Push-Location $rust
    cargo build --release -p rdil-search --example search_dump
    $ok = $LASTEXITCODE
    Pop-Location
    if ($ok -ne 0) { throw 'the Rust dumper did not build' }
}

$a = @(& (Join-Path $work 'cpp\Release\search_dump.exe') $Count $Seed)
if ($LASTEXITCODE -ne 0) { throw 'the C++ dumper failed' }
$b = @(& (Join-Path $rust 'target\release\examples\search_dump.exe') $Count $Seed)
if ($LASTEXITCODE -ne 0) { throw 'the Rust dumper failed' }
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -cne $b[$i]) {
        $differ++
        if ($differ -le 10) { "dil   $($a[$i])"; "rdil  $($b[$i])" }
    }
}
"$($a.Count) cases, $differ differ"
exit [int]($differ -gt 0)
