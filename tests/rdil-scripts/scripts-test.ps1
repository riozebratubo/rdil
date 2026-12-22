<#
.SYNOPSIS
    R16's scripts without a build (the build-all discovery part of DIL's tests\build-manifest, and
    what build.ps1 / build.bat take): fast, nothing compiled but tools\rdil-install.

.DESCRIPTION
    In build\scripts-test, a fixture tree with apps under samples\, an apps folder beside it (one
    app nested two deep), a target\ folder holding a Cargo.toml that must be skipped, Manifest.json
    "platforms" lists, platform manifests and per-variant ones:

      * tools\rdil-apps.ps1 (build-all-windows/-android) and tools\rdil-apps.py (the POSIX
        build-all scripts) find the same builds, for each platform, and the expected ones: the
        samples, and with an apps folder (-AppsDir -AppsOnly / --apps --apps-only) its apps alone,
        labelled from it;
      * rdil-install variants: a list, ${DIL_STYLES} expanded, none listed;
      * build.ps1 says DIL's -Compiler and -Stl are ignored, takes -OpenGL for -Gl, and refuses to
        build with no app;
      * build.bat takes the app as a path, and says when it is not an app folder.

.EXAMPLE
    .\tests\rdil-scripts\scripts-test.ps1
#>
param([switch] $Quiet)

$ErrorActionPreference = 'Stop'
$rust = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$work = Join-Path $rust 'build\scripts-test'
if (Test-Path $work) { Remove-Item $work -Recurse -Force }
New-Item -ItemType Directory -Force $work | Out-Null

$script:passed = 0
$script:failed = 0
function Check([string] $what, [bool] $ok, [string] $detail = '') {
    if ($ok) { $script:passed++; if (-not $Quiet) { Write-Host "PASS   : $what" } }
    else { $script:failed++; Write-Host "FAIL   : $what $detail" }
}
function Write-File([string] $path, [string] $text) {
    [IO.Directory]::CreateDirectory((Split-Path -Parent $path)) | Out-Null
    [IO.File]::WriteAllText($path, $text, (New-Object Text.UTF8Encoding $false))
}
function App([string] $dir, [string] $name, [hashtable] $files = @{}) {
    Write-File (Join-Path $dir 'Cargo.toml') "[package]`nname = `"$name`"`nversion = `"1.0.0`"`n"
    foreach ($k in $files.Keys) { Write-File (Join-Path $dir $k) $files[$k] }
}

# --- the fixture -----------------------------------------------------------------------------------
$root = Join-Path $work 'tree'
App "$root\samples\plain" 'plain' @{ 'WindowsManifest.json' = '{}'; 'AndroidManifest.xml' = '<manifest/>' }
App "$root\samples\winonly" 'winonly' @{ 'WindowsManifest.json' = '{}'; 'WindowsManifest.lite.json' = '{}'; 'WindowsManifest.full.json' = '{}' }
App "$root\samples\central" 'central' @{ 'Manifest.json' = '{ "name": "C", "platforms": ["android", "linux"] }' }
App "$root\samples\nomanifest" 'nomanifest'
App "$root\samples\plain\target\junk" 'junk' @{ 'WindowsManifest.json' = '{}' }
# an apps folder beside the tree: its apps, not the samples, with -AppsOnly
$apps = Join-Path $work 'apps'
App "$apps\deck\android" 'deckandroid' @{ 'AndroidManifest.xml' = '<manifest/>' }
App "$apps\deck\server" 'deckserver' @{ 'Manifest.json' = '{ "platforms": ["windows", "linux", "macos"] }'; 'MacManifest.pro.json' = '{}' }
App "$apps\old" 'old' @{ 'LinuxManifest.json' = '{}' }
App "$apps\old\tests" 'oldtests' @{ 'LinuxManifest.json' = '{}' }

$expect = @{
    windows = @('samples\plain', 'samples\winonly', 'samples\winonly (full)', 'samples\winonly (lite)')
    android = @('samples\plain', 'samples\central')
    linux   = @('samples\central')
    macos   = @()
}
$expectApps = @{
    windows = @('deck\server')
    android = @('deck\android')
    linux   = @('deck\server', 'old')
    macos   = @('deck\server', 'deck\server (pro)')
}
. (Join-Path $rust 'tools\rdil-apps.ps1')
$py = (Get-Command python -ErrorAction SilentlyContinue).Source
foreach ($plat in 'windows', 'android', 'linux', 'macos') {
    $ps = @(Find-RdilApps $root $plat | ForEach-Object { $_.Name } | Sort-Object)
    $pyNames = @(& $py -I (Join-Path $rust 'tools\rdil-apps.py') $plat $root | ForEach-Object { ("$_" -split "`t")[2] } | Sort-Object)
    $want = @($expect[$plat] | Sort-Object)
    Check "build-all discovery ($plat): the samples and their variants" (($ps -join '|') -eq ($want -join '|')) "got $($ps -join ', ')"
    Check "build-all discovery ($plat): rdil-apps.py finds the same" (($pyNames -join '|') -eq ($ps -join '|')) "py $($pyNames -join ', ')"
    $ps = @(Find-RdilApps $root $plat $apps -AppsOnly | ForEach-Object { $_.Name } | Sort-Object)
    $pyNames = @(& $py -I (Join-Path $rust 'tools\rdil-apps.py') $plat $root --apps $apps --apps-only | ForEach-Object { ("$_" -split "`t")[2] } | Sort-Object)
    $want = @($expectApps[$plat] | Sort-Object)
    Check "build-all discovery ($plat, apps folder): its apps alone, labelled from it" (($ps -join '|') -eq ($want -join '|')) "got $($ps -join ', ')"
    Check "build-all discovery ($plat, apps folder): rdil-apps.py finds the same" (($pyNames -join '|') -eq ($ps -join '|')) "py $($pyNames -join ', ')"
}

# --- variants --------------------------------------------------------------------------------------
. (Join-Path $rust 'tools\variants.ps1')
App "$work\v1" 'v1' @{ 'Cargo.toml' = "[package]`nname = `"v1`"`nversion = `"1.0.0`"`n`n[package.metadata.rdil]`nvariants = [`"lite`", `"full`", `"lite`"]`n" }
App "$work\v2" 'v2' @{ 'Cargo.toml' = "[package]`nname = `"v2`"`nversion = `"1.0.0`"`n`n[package.metadata.rdil]`nvariants = [`"`${DIL_STYLES}`", `"extra`"]`n" }
$v = @(Get-RdilVariants "$work\v1")
Check 'variants: as listed, once each' (($v -join ',') -eq 'lite,full') ($v -join ',')
$v = @(Get-RdilVariants "$work\v2")
Check 'variants: ${DIL_STYLES} is every style' (($v -join ',') -eq 'material,simple,material2,fluent,cupertino,materialyou,extra') ($v -join ',')
$said = ''
try { Get-RdilVariants "$root\samples\plain" | Out-Null } catch { $said = "$_" }
Check 'variants: none listed, said' ($said -match 'lists no variants') $said

# --- build.ps1's switches (each stops before cargo: a bad project) --------------------------------
$build = Join-Path $rust 'build.ps1'
$out = (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $build -Project "$work\none" -Compiler msvc -Stl c++_static 2>&1 | ForEach-Object { "$_" }) -join "`n"
Check "build.ps1: -Compiler and -Stl taken, said to be ignored" ($out -match '-Compiler msvc is DIL''s' -and $out -match '-Stl c\+\+_static is DIL''s') $out
$out = (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $build 2>&1 | ForEach-Object { "$_" }) -join "`n"
Check 'build.ps1: no app, refused (nothing looked up, no default)' ($out -match 'name the app') $out
$cmd = Get-Command $build
Check 'build.ps1: -OpenGL is -Gl, as DIL names it' ($cmd.Parameters['Gl'].Aliases -contains 'OpenGL')
foreach ($p in 'LocalRdil', 'Variant', 'SignCert', 'SignPassword', 'Zip', 'Run', 'HybridCrt', 'Aab', 'Armv7', 'TargetSdk', 'Serial', 'Abi', 'MinSdk', 'Install', 'OutDir', 'Clean', 'Features', 'Accessibility') {
    Check "build.ps1 takes -$p" ($cmd.Parameters.ContainsKey($p))
}

# --- build.bat: the app is a path ----------------------------------------------------------------------
$out = (& cmd.exe /c "`"$(Join-Path $rust 'build.bat')`" blank" 2>&1 | ForEach-Object { "$_" }) -join "`n"
Check 'build.bat: a bare name is not looked up: not an app folder' ($out -match 'is not an app folder') $out
$out = (& cmd.exe /c "`"$(Join-Path $rust 'build.bat')`"" 2>&1 | ForEach-Object { "$_" }) -join "`n"
Check 'build.bat: with no app, the usage (a path)' ($out -match 'Usage: build\.bat <path\\to\\app>') $out

Write-Host ("Totals: {0} passed, {1} failed" -f $script:passed, $script:failed)
exit ([int]($script:failed -ne 0))
