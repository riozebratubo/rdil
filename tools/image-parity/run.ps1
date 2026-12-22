# rdil-image against DIL's decoders, over every picture git knows of (README.md).
#   .\run.ps1            builds both dumpers, runs them, and lists the files that differ
#   .\run.ps1 -NoBuild   reuses the last builds
#   .\run.ps1 -Fuzz      the same over damaged copies (mutate.py) instead
#   .\run.ps1 -Svg       rdilc's compile_svg against dilc's, over every .svg (with -Fuzz:
#                        damaged copies of them)
#   .\run.ps1 -Rich      rdil-text's rich text against DIL's, over every .md (as Markdown
#                        and as markup)
#   .\run.ps1 -Glsl      rdilc's GLSL-subset front end against dilc's, over every shader in
#                        the .dil files and every .frag/.vert (with -Fuzz: damaged copies)
#   .\run.ps1 -Avif     the AVIF and HEIC files alone, as 400 damaged copies each (there are
#                       few of them: the general -Fuzz makes 12)
param([switch]$NoBuild, [switch]$Fuzz, [switch]$Svg, [switch]$Rich, [switch]$Glsl, [switch]$Avif)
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
        if ($LASTEXITCODE -ne 0) { throw 'the C++ dumpers did not configure' }
    }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ dumpers did not build' }
    Push-Location $rust
    cargo build --release -p rdil-image --example image_dump --features image-avif,image-heic
    $ok = $LASTEXITCODE
    if ($ok -eq 0) { cargo build --release -p rdilc --example svg_dump; $ok = $LASTEXITCODE }
    if ($ok -eq 0) { cargo build --release -p rdil-text --example rich_dump; $ok = $LASTEXITCODE }
    if ($ok -eq 0) { cargo build --release -p rdilc --example glsl_dump; $ok = $LASTEXITCODE }
    Pop-Location
    if ($ok -ne 0) { throw 'the Rust dumpers did not build' }
}

$list = Join-Path $work 'files.txt'
if ($Glsl) {
    $gd = Join-Path $work 'glsl'
    if (Test-Path $gd) { Remove-Item -Recurse -Force $gd }
    if ($Fuzz) { python (Join-Path $here 'shaders.py') $repo $gd 10 } else { python (Join-Path $here 'shaders.py') $repo $gd }
    $list = Join-Path $gd 'list.txt'
} else {
    Push-Location $repo
    $files = if ($Rich) { git ls-files '*.md' } elseif ($Svg) { git ls-files '*.svg' } elseif ($Avif) { git ls-files '*.avif' '*.heic' '*.heif' } else { git ls-files '*.png' '*.jpg' '*.jpeg' '*.gif' '*.webp' '*.avif' '*.heic' '*.heif' }
    Pop-Location
    $files | ForEach-Object { Join-Path $repo $_ } | Set-Content -Encoding utf8NoBOM $list
    if ($Fuzz -or $Avif) {
        $fz = Join-Path $work 'fuzz'
        if (Test-Path $fz) { Remove-Item -Recurse -Force $fz }
        if ($Avif) { python (Join-Path $here 'mutate.py') $list $fz 400 } else { python (Join-Path $here 'mutate.py') $list $fz }
        $list = Join-Path $fz 'list.txt'
    }
}

$tool = if ($Glsl) { 'glsl_dump' } elseif ($Rich) { 'rich_dump' } elseif ($Svg) { 'svg_dump' } else { 'image_dump' }
$cppOut  = Join-Path $work 'dil.txt'
$rustOut = Join-Path $work 'rdil.txt'
Get-Content $list | & (Join-Path $work "cpp\Release\$tool.exe") | Set-Content -Encoding utf8NoBOM $cppOut
Get-Content $list | & (Join-Path $rust "target\release\examples\$tool.exe") | Set-Content -Encoding utf8NoBOM $rustOut

$a = Get-Content $cppOut
$b = Get-Content $rustOut
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 40) { "DIL : $($a[$i])"; "rdil: $($b[$i])"; '' }
    }
}
"$($a.Count) files, $differ differ"
