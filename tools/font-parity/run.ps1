# rdil-render's truetype + rect_pack against DIL's stb_truetype + stb_rect_pack (D16): every
# font git knows of, and Windows' own fonts, through font_dump.cpp and the Rust twin
# (crates/rdil-render/examples/font_dump.rs); lists the lines that differ.
#   .\run.ps1            builds both dumpers, runs them
#   .\run.ps1 -NoBuild   reuses the last builds
#   .\run.ps1 -RepoOnly  only the fonts in the repo
param([switch]$NoBuild, [switch]$RepoOnly)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent (Resolve-Path (Join-Path $here '..\..'))) 'dil' }   # DIL's checkout
$rust = Resolve-Path (Join-Path $here '..\..')
$work = Join-Path $here 'out'
New-Item -ItemType Directory -Force $work | Out-Null

if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    if (-not (Test-Path (Join-Path $cb 'CMakeCache.txt'))) {
        & $cmake -S $here -B $cb -A x64 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'the C++ dumper did not configure' }
    }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ dumper did not build' }
    Push-Location $rust
    cargo build --release -p rdil-render --example font_dump
    $ok = $LASTEXITCODE
    Pop-Location
    if ($ok -ne 0) { throw 'the Rust dumper did not build' }
}

# one copy of each font: the repo's (by content), then Windows'
Push-Location $repo
$files = @(git ls-files '*.ttf' '*.otf' '*.ttc' '*.TTF' '*.OTF' '*.TTC') | ForEach-Object { Join-Path $repo $_ }
Pop-Location
if (-not $RepoOnly) {
    $files += @(Get-ChildItem "$env:WINDIR\Fonts" -File | Where-Object { $_.Extension -match '^\.(ttf|otf|ttc)$' } | ForEach-Object FullName)
}
$seen = @{}
$unique = foreach ($f in $files) {
    $h = (Get-FileHash -Algorithm SHA256 $f).Hash
    if (-not $seen.ContainsKey($h)) { $seen[$h] = 1; $f }
}
$list = Join-Path $work 'files.txt'
$unique | Set-Content -Encoding utf8NoBOM $list

$cppOut  = Join-Path $work 'dil.txt'
$rustOut = Join-Path $work 'rdil.txt'
Get-Content $list | & (Join-Path $work 'cpp\Release\font_dump.exe') | Set-Content -Encoding utf8NoBOM $cppOut
Get-Content $list | & (Join-Path $rust 'target\release\examples\font_dump.exe') | Set-Content -Encoding utf8NoBOM $rustOut

$a = Get-Content $cppOut
$b = Get-Content $rustOut
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 30) {
            # the aspects that differ, by tag
            $ta = $a[$i] -split "`t"; $tb = $b[$i] -split "`t"
            $tags = for ($k = 1; $k -lt [Math]::Max($ta.Count, $tb.Count); $k++) { if ($ta[$k] -ne $tb[$k]) { ($ta[$k] -split ' ')[0] } }
            "$($ta[0]): $($tags -join ' ')"
        }
    }
}
"$($unique.Count) font files, $($a.Count) lines, $differ differ"
