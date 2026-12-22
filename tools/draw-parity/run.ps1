# rdil-render's DrawList against DIL's (dil/render/dil_draw.cpp; D16): gen.py's scripts
# through draw_run.cpp and the Rust twin (crates/rdil-render/examples/draw_run.rs); lists the
# scripts whose lines differ, with the parts that do.
#   .\run.ps1 [-Count 400] [-Seed 1] [-NoBuild]
#   .\run.ps1 -Paths     gen_paths.py's scripts instead: dil_path.cpp's building, fill, stroke
#   .\run.ps1 -Fonts     gen_fonts.py's: dil_font.cpp's faces, layout, drawing, hits, atlas,
#                        text as a path
#   .\run.ps1 -Fonts -Hyphen   the same with hyphenation on in both (DIL_TEXT_HYPHEN; the
#                        `hyphenation` feature and rdil-text's hyph-all)
#   .\run.ps1 -Fonts -Bidi     with TEXT bidi in both (DIL_TEXT_BIDI; the `text-bidi` feature)
#   .\run.ps1 -Fonts -Shaping  with TEXT shaping in both (HarfBuzz; `text-shaping`)
#   .\run.ps1 -Fonts -Emoji    with TEXT emoji in both (colour glyphs; `text-emoji`)
#   .\run.ps1 -Gl [-Fonts|-Paths]  the OpenGL backends instead of the null GPU: DIL's dil_gl.cpp
#                        and rdil's `gl` feature on hidden WGL contexts; every script's frame
#                        is drawn (twice) and its pixels compared too
#   .\run.ps1 -D3d [-Fonts|-Paths]  the Direct3D 11 backends: DIL's dil_d3d11.cpp and rdil's
#                        `d3d11` feature, both on the software rasteriser (WARP); the same
#                        frames, then each drawn into hidden windows' swap chains (whole,
#                        damaged, resized, see-through) and read back, and last a lost device
#   .\run.ps1 -Vulkan [-Fonts|-Paths]  the Vulkan backends, headless: DIL's dil_vulkan.cpp
#                        (built here with vk_setup.py's dlopen shim and Khronos' headers) and
#                        rdil's `vulkan` feature, on the same device (DIL_VULKAN_DEVICE picks)
param([int]$Count = 400, [int]$Seed = 1, [switch]$NoBuild, [switch]$Paths, [switch]$Fonts, [switch]$Hyphen, [switch]$Bidi, [switch]$Shaping, [switch]$Emoji, [switch]$Gl, [switch]$D3d, [switch]$Vulkan)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$rust = Resolve-Path (Join-Path $here '..\..')
$work = Join-Path $here 'out'
New-Item -ItemType Directory -Force $work | Out-Null

if (-not $NoBuild) {
    $vs    = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
    $cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
    $cb = Join-Path $work 'cpp'
    python (Join-Path $here 'd3d_setup.py') (Join-Path $work 'd3d-gen') | Out-Null
    python (Join-Path $here 'vk_setup.py') $work | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'vk_setup.py failed' }
    if (-not (Test-Path (Join-Path $cb 'CMakeCache.txt'))) {
        & $cmake -S $here -B $cb -A x64 | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not configure' }
    }
    & $cmake --build $cb --config Release -- /nologo /verbosity:minimal
    if ($LASTEXITCODE -ne 0) { throw 'the C++ runner did not build' }
    Push-Location $rust
    if ($Hyphen) { cargo build --release -p rdil-render --example draw_run --features hyphenation,rdil-text/hyph-all }
    elseif ($Bidi) { cargo build --release -p rdil-render --example draw_run --features text-bidi }
    elseif ($Shaping) { cargo build --release -p rdil-render --example draw_run --features text-shaping }
    elseif ($Emoji) { cargo build --release -p rdil-render --example draw_run --features text-emoji }
    elseif ($Gl) { cargo build --release -p rdil-render --example draw_run --features gl }
    elseif ($D3d) { cargo build --release -p rdil-render --example draw_run --features d3d11 }
    elseif ($Vulkan) { cargo build --release -p rdil-render --example draw_run --features vulkan }
    else { cargo build --release -p rdil-render --example draw_run }
    $ok = $LASTEXITCODE
    Pop-Location
    if ($ok -ne 0) { throw 'the Rust runner did not build' }
}

$sd = Join-Path $work 'scripts'
if (Test-Path $sd) { Remove-Item -Recurse -Force $sd }
python (Join-Path $here $(if ($Fonts) { 'gen_fonts.py' } elseif ($Paths) { 'gen_paths.py' } else { 'gen.py' })) $sd $Count $Seed $(if ($Hyphen) { 'hyphen' } elseif ($Bidi) { 'bidi' } elseif ($Shaping) { 'shaping' } elseif ($Emoji) { 'emoji' }) | Out-Null
$list = Join-Path $sd 'list.txt'
$cppOut  = Join-Path $work 'dil.txt'
$rustOut = Join-Path $work 'rdil.txt'
Get-Content $list | & (Join-Path $work $(if ($Hyphen) { 'cpp\Release\draw_run_hy.exe' } elseif ($Bidi) { 'cpp\Release\draw_run_bidi.exe' } elseif ($Shaping) { 'cpp\Release\draw_run_shape.exe' } elseif ($Emoji) { 'cpp\Release\draw_run_emoji.exe' } elseif ($Gl) { 'cpp\Release\draw_run_gl.exe' } elseif ($D3d) { 'cpp\Release\draw_run_d3d.exe' } elseif ($Vulkan) { 'cpp\Release\draw_run_vk.exe' } else { 'cpp\Release\draw_run.exe' })) | Set-Content -Encoding utf8NoBOM $cppOut
Get-Content $list | & (Join-Path $rust 'target\release\examples\draw_run.exe') | Set-Content -Encoding utf8NoBOM $rustOut

$a = Get-Content $cppOut
$b = Get-Content $rustOut
$differ = 0
for ($i = 0; $i -lt [Math]::Max($a.Count, $b.Count); $i++) {
    if ($a[$i] -ne $b[$i]) {
        $differ++
        if ($differ -le 25) {
            $ta = $a[$i] -split ' '; $tb = $b[$i] -split ' '
            $parts = for ($k = 1; $k + 1 -lt [Math]::Max($ta.Count, $tb.Count); $k += 2) { if ($ta[$k + 1] -ne $tb[$k + 1]) { $ta[$k] } }
            "$(Split-Path -Leaf $ta[0]): $($parts -join ' ')"
        }
    }
}
"$($a.Count) scripts, $differ differ"
