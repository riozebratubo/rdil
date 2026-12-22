<#
.SYNOPSIS
    Builds rdil's desktop preview for an app and runs it (DIL's tools/preview.ps1).

.DESCRIPTION
    The preview is two binaries (DECISIONS D68): rdil-preview.exe, the shell (the window,
    the file watcher, the rebuild), and rdil_preview_world.dll, the world (the runtime, the
    app's screens, the panel), built again whenever one of the app's .dil files is saved.

    Which app: -App names a folder; the files its build.rs gives rdilc::build::app are
    compiled in, with the requests, queries, routes, modules, style and accessibility it
    names (or every .dil in the folder, or in its ui folder, without one), or -Files names
    them.
    They reach the world's build script through the environment, which the shell passes
    on to every rebuild.

    The device's face is looked for where DIL's preview keeps it (build\preview at the
    repository's root); without it the preview draws with Windows' faces and says so in
    its title bar.

    Anything this script does not recognise goes to the preview. Do not separate them with
    `--`: PowerShell reads a bare `--` itself.

.EXAMPLE
    .\tools\preview.ps1 -App samples\blank
    .\tools\preview.ps1 -App samples\multiwin --device 1
    .\tools\preview.ps1 -App samples\blank -NoBuild --shot shot.bmp
    .\tools\preview.ps1 -App samples\blank -Style fluent --list
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    # The app's folder, relative to the current folder or full (nothing is looked up by name,
    # and there is no default): every .dil in it is compiled in (in its ui\ folder when it has none
    # of its own, as the guides' samples keep them; a folder under ui\ is not taken).
    [string] $App = '',
    # ...or the .dil files themselves.
    [string[]] $Files = @(),
    # The controls' style (material when not said).
    [string] $Style = '',
    # Opt-in element sets (nav, audio, ...).
    [string[]] $Modules = @(),
    # The app's .req files (with -App, every .req in its folder unless named here).
    [string[]] $Requests = @(),
    # The app's .qry files (with -App, every .qry in its folder unless named here).
    [string[]] $Queries = @(),
    # The app's .nav files (DIL's ROUTES).
    [string[]] $Routes = @(),
    # The app runs on Android's own SQLite (SQLITE system): its .qry files are checked
    # against SQLite 3.22.
    [switch] $SqliteSystem,
    # Accessible.* kept, and the window answers Narrator.
    [switch] $Accessibility,
    # A release build of both.
    [switch] $Release,
    # Run what was built last.
    [switch] $NoBuild,
    # Build, do not run.
    [switch] $BuildOnly,
    # the rdil checkout that builds and previews the app, when it is not this one: its own
    # tools\preview.ps1 takes over. Without it: RDIL_ROOT, the app's rdil-root.txt, else this
    # checkout (RDIL_VERSIONS.md, "Which rdil checkout builds an app").
    [string] $RdilRoot = '',
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $PreviewArgs = @()
)

$ErrorActionPreference = 'Stop'
$rust = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'rdil-root.ps1')
$rdilRootFound = Resolve-RdilRoot $RdilRoot $App $rust
if ($rdilRootFound -ne (Get-RdilFullPath $rust)) { exit (Invoke-RdilAt $rdilRootFound 'tools\preview.ps1' $PSBoundParameters) }

if (-not $App -and $Files.Count -eq 0) { throw 'name the app: -App <folder> (relative to the current folder or full: samples\blank), or -Files' }
$list = @()
if ($Files.Count -gt 0) {
    $list = $Files | ForEach-Object { (Resolve-Path $_).Path }
} else {
    $dir = (Resolve-Path $App).Path
    # What the app's build.rs gives rdilc::build::app, as DIL's preview takes the app's
    # configured dil_app(): the files of its first literal list, and the requests, queries,
    # routes, modules, style and accessibility it names. Anything said here wins.
    $buildRs = Join-Path $dir 'build.rs'
    $fromBuild = @()
    if (Test-Path $buildRs) {
        $b = Get-Content $buildRs -Raw
        $strings = { param($text) @([regex]::Matches($text, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value }) }
        $m = [regex]::Match($b, 'rdilc::build::app\(\s*&\[([^\]]*)\]')
        if (-not $m.Success) { $m = [regex]::Match($b, 'vec!\[([^\]]*\.dil"[^\]]*)\]') }
        if ($m.Success) { $fromBuild = @(& $strings $m.Groups[1].Value | Where-Object { $_ -like '*.dil' } | ForEach-Object { Join-Path $dir $_ }) }
        $field = { param($name) $f = [regex]::Match($b, "$name\s*:\s*vec!\[([^\]]*)\]"); if ($f.Success) { @(& $strings $f.Groups[1].Value) } else { @() } }
        if ($Requests.Count -eq 0) { $Requests = @(& $field 'requests' | ForEach-Object { Join-Path $dir $_ }) }
        if ($Queries.Count -eq 0) { $Queries = @(& $field 'queries' | ForEach-Object { Join-Path $dir $_ }) }
        if ($Routes.Count -eq 0) { $Routes = @(& $field 'routes' | ForEach-Object { Join-Path $dir $_ }) }
        if ($Modules.Count -eq 0) { $Modules = @(& $field 'modules') }
        $st = [regex]::Match($b, 'style\s*:\s*"([^"]+)"')
        if (-not $Style -and $st.Success) { $Style = $st.Groups[1].Value }
        if (-not $Accessibility -and $b -match 'accessibility\s*:\s*true') { $Accessibility = [switch]$true }
    }
    $list = $fromBuild
    if ($list.Count -eq 0) { $list = @(Get-ChildItem $dir -Filter *.dil | ForEach-Object { $_.FullName }) }
    if ($list.Count -eq 0 -and (Test-Path (Join-Path $dir 'ui'))) {
        $list = @(Get-ChildItem (Join-Path $dir 'ui') -Filter *.dil | ForEach-Object { $_.FullName })
    }
    if ($list.Count -eq 0) { throw "no .dil files in $dir (nor in its ui folder)" }
    if ($Requests.Count -eq 0) { $Requests = @(Get-ChildItem $dir -Filter *.req | ForEach-Object { $_.FullName }) }
    if ($Queries.Count -eq 0) { $Queries = @(Get-ChildItem $dir -Filter *.qry | ForEach-Object { $_.FullName }) }
}
$reqs = @($Requests | Where-Object { $_ } | ForEach-Object { ((Resolve-Path $_).Path) -replace '\\', '/' })
$env:RDIL_PREVIEW_FILES = ($list | ForEach-Object { $_ -replace '\\', '/' }) -join '|'
$env:RDIL_PREVIEW_STYLE = $Style
$env:RDIL_PREVIEW_MODULES = $Modules -join '|'
$env:RDIL_PREVIEW_ACCESSIBILITY = if ($Accessibility) { '1' } else { '' }
$env:RDIL_PREVIEW_REQUESTS = $reqs -join '|' 
$qrys = @($Queries | Where-Object { $_ } | ForEach-Object { ((Resolve-Path $_).Path) -replace '\\', '/' })
$env:RDIL_PREVIEW_QUERIES = $qrys -join '|'
$env:RDIL_PREVIEW_SQLITE_SYSTEM = if ($SqliteSystem) { '1' } else { '' }
$navs = @($Routes | Where-Object { $_ } | ForEach-Object { ((Resolve-Path $_).Path) -replace '\\', '/' })
# The app's own Rust modules: what its main.rs declares (`mod x;`, with a #[path] if it
# gives one), which the native bodies call as crate::x.
$rustMods = @()
if ($App -and $Files.Count -eq 0) {
    $mainRs = Join-Path $dir 'main.rs'
    if (Test-Path $mainRs) {
        $pathAttr = ''
        foreach ($line in Get-Content $mainRs) {
            $p = [regex]::Match($line, '^\s*#\[path\s*=\s*"([^"]+)"\]')
            if ($p.Success) { $pathAttr = $p.Groups[1].Value; continue }
            $m = [regex]::Match($line, '^\s*(pub\s+)?mod\s+(\w+)\s*;')
            if ($m.Success) {
                $name = $m.Groups[2].Value
                $file = if ($pathAttr) { Join-Path $dir $pathAttr } elseif (Test-Path (Join-Path $dir "$name.rs")) { Join-Path $dir "$name.rs" } else { Join-Path $dir "$name\mod.rs" }
                if (Test-Path $file) { $rustMods += "$name=" + (((Resolve-Path $file).Path) -replace '\\', '/') }
            }
            if ($line.Trim() -and -not $line.Trim().StartsWith('#')) { $pathAttr = '' }
        }
    }
}
$env:RDIL_PREVIEW_RUST = $rustMods -join '|'
# the app's [package.metadata.rdil] (icons, assets, fonts), read by rdilc's build as the
# app's own build reads it
$env:RDIL_APP_DIR = if ($App -and $Files.Count -eq 0) { $dir } else { '' }
$env:RDIL_PREVIEW_ROUTES = $navs -join '|'
if (-not $env:RDIL_PREVIEW_FONT_DIR) { $env:RDIL_PREVIEW_FONT_DIR = Join-Path $rust 'build\preview' }

$profileDir = if ($Release) { 'release' } else { 'debug' }
$gl = $PreviewArgs -contains 'gl' -and $PreviewArgs -contains '--renderer'
if (-not $NoBuild) {
    $cargo = @('build', '-p', 'rdil-preview', '-p', 'rdil-preview-world')
    if ($Release) { $cargo += '--release' }
    if ($gl) { $cargo += @('--features', 'rdil-preview-world/gl') }
    Push-Location $rust
    try {
        # cargo writes its progress to stderr, which Windows PowerShell's 'Stop' would end on
        $ErrorActionPreference = 'Continue'
        & cargo @cargo 2>&1 | ForEach-Object { "$_" }
        $ErrorActionPreference = 'Stop'
        if ($LASTEXITCODE) { throw 'the preview build failed' }
    } finally { Pop-Location }
}
if ($BuildOnly) { return }

$exe = Join-Path $rust "target\$profileDir\rdil-preview.exe"
if (-not (Test-Path $exe)) { throw "$exe is not built yet; run without -NoBuild" }
& $exe @PreviewArgs
exit $LASTEXITCODE
