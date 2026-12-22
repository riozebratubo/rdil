<#
.SYNOPSIS
    Installs the rdil integration for Zed (zed, DIL's zed/ for rdil): the rdilc
    language server (dilc's for a DIL project), the grammars, Zed's debug adapter and the
    project's Zed settings, tasks and debug scenarios.

.DESCRIPTION
    1. Stages the newest rdilc.exe (target\release or debug), rdil-dap.exe and, when
       DIL's build has one, dilc.exe under zed\bin (stable paths the settings name;
       a rebuild is picked up by running this again). Which one serves a worktree: its
       build file (DECISIONS.md D75), or `lsp.dil-lsp.settings.server`.
    2. Generates the tree-sitter parsers (needs `npm install` in zed\, done here).
    3. Commits the grammars into zed\.grammar-repo, a local git repository Zed
       builds them from, and writes zed\extension\extension.toml with its address.
    4. Writes <Project>\.zed\settings.json and tasks.json (default: the repository
       root), merging into settings that are already there.

    What is left is one step only Zed can do: command palette ->
    "zed: install dev extension" -> choose <repo>\rust\zed\extension. Zed compiles the
    extension and the grammars itself (it installs the wasm Rust target on its own).

.EXAMPLE
    .\zed\install.ps1
    .\zed\install.ps1 -Project ..\myapp
#>
[CmdletBinding()]
param(
    # The folder opened in Zed, which gets the .zed\ directory.
    [string] $Project = '',

    # Skip regenerating the parsers (they are only rebuilt when a grammar changed).
    [switch] $NoGrammars,

    # Also add the DIL key bindings (zed\keymap.json) to your user keymap.
    [switch] $Keymap
)

# The settings merge needs PowerShell 7 (ConvertFrom-Json -AsHashtable). Windows
# PowerShell 5.1 -- what `zed/install.ps1` runs in from a plain `powershell`
# prompt -- would fail there with a misleading "not plain JSON": run again in pwsh.
if ($PSVersionTable.PSVersion.Major -lt 7) {
    $pwsh = Get-Command pwsh -ErrorAction SilentlyContinue
    if (-not $pwsh) { throw 'zed\install.ps1 needs PowerShell 7 (pwsh); install it from https://aka.ms/powershell' }
    $again = @('-NoProfile', '-File', $PSCommandPath)
    if ($Project)    { $again += @('-Project', $Project) }
    if ($NoGrammars) { $again += '-NoGrammars' }
    if ($Keymap)     { $again += '-Keymap' }
    & $pwsh.Source @again
    exit $LASTEXITCODE
}

$ErrorActionPreference = 'Stop'
$zed  = $PSScriptRoot
$rust = Split-Path $zed -Parent
$root = Split-Path $rust -Parent
if (-not $Project) { $Project = $rust }
$Project = (Resolve-Path $Project).Path

function Fwd([string] $p) { return ($p -replace '\\', '/') }

# ---- 1. rdilc, rdil-dap, dilc ------------------------------------------------
$bin = Join-Path $zed 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
Get-ChildItem $bin -Filter '*-*.old' -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item $_.FullName -Force -ErrorAction SilentlyContinue }
function Stage([string] $name, [System.IO.FileInfo] $from) {
    $to = Join-Path $bin "$name.exe"
    try { Copy-Item $from.FullName $to -Force -ErrorAction Stop }
    catch {
        # Zed runs it: Windows lets a running exe be renamed, so the old one keeps serving
        # until the server is restarted, and the new one is in place.
        Rename-Item $to ("$name-{0}.old" -f (Get-Date -Format 'HHmmss')) -Force
        Copy-Item $from.FullName $to -Force
        Write-Host "$name was running (Zed): the new one is in place; restart the language server."
    }
    Write-Host ("{0,-10} $to  (from $($from.FullName))" -f "${name}:")
    return $to
}
function Newest([string[]] $paths) {
    $paths | Where-Object { Test-Path $_ } | ForEach-Object { Get-Item $_ } | Sort-Object LastWriteTime | Select-Object -Last 1
}
$rdilcExe = Newest @((Join-Path $rust 'target\release\rdilc.exe'), (Join-Path $rust 'target\debug\rdilc.exe'))
if (-not $rdilcExe) { throw 'no rdilc.exe: cargo build -p rdilc --release, in this repository' }
$stagedRdilc = Stage 'rdilc' $rdilcExe
$dapExe = Newest @((Join-Path $rust 'target\release\rdil-dap.exe'), (Join-Path $rust 'target\debug\rdil-dap.exe'))
$stagedDap = if ($dapExe) { Stage 'rdil-dap' $dapExe } else { Write-Host 'rdil-dap:  not built (cargo build -p rdil-dap): no debugger in Zed'; '' }
$dilcExe = Get-ChildItem (Join-Path $root 'build') -Recurse -Filter 'dilc.exe' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
$stagedDilc = if ($dilcExe) { Stage 'dilc' $dilcExe } else { Write-Host 'dilc:      none built: DIL projects are served by rdilc'; '' }

# ---- 2 + 3. grammars ---------------------------------------------------------
$repo = Join-Path $zed '.grammar-repo'
if (-not $NoGrammars) {
    Push-Location $zed
    try {
        if (-not (Test-Path (Join-Path $zed 'node_modules\.bin'))) { npm install --no-audit --no-fund | Out-Null }
        foreach ($g in 'tree-sitter-dil', 'tree-sitter-dilblocks', 'tree-sitter-dilnav') {
            Push-Location (Join-Path $zed $g)
            try { npx tree-sitter generate 2>&1 | Where-Object { $_ -match 'rror' } | ForEach-Object { throw "generate $g failed: $_" } }
            finally { Pop-Location }
        }
    } finally { Pop-Location }
}

New-Item -ItemType Directory -Force $repo | Out-Null
foreach ($g in 'tree-sitter-dil', 'tree-sitter-dilblocks', 'tree-sitter-dilnav') {
    $dst = Join-Path $repo $g
    if (Test-Path $dst) { Remove-Item $dst -Recurse -Force }
    New-Item -ItemType Directory -Force $dst | Out-Null
    Copy-Item (Join-Path $zed "$g\src") (Join-Path $dst 'src') -Recurse
    Copy-Item (Join-Path $zed "$g\grammar.js") $dst
    Copy-Item (Join-Path $zed "$g\tree-sitter.json") $dst
}
Push-Location $repo
try {
    if (-not (Test-Path '.git')) { git init -q; git config user.email 'dil@localhost'; git config user.name 'dil' }
    git add -A
    git diff --cached --quiet
    if ($LASTEXITCODE -ne 0) { git commit -q -m 'grammars' }
    $rev = (git rev-parse HEAD).Trim()
} finally { Pop-Location }
Write-Host "grammars:  $repo @ $rev"

$toml = Get-Content (Join-Path $zed 'extension\extension.toml.in') -Raw
$toml = $toml.Replace('@GRAMMAR_REPO@', 'file:///' + (Fwd $repo)).Replace('@GRAMMAR_REV@', $rev)
Set-Content (Join-Path $zed 'extension\extension.toml') $toml -Encoding utf8

# ---- 4. the project's .zed ---------------------------------------------------------
$dotZed = Join-Path $Project '.zed'
New-Item -ItemType Directory -Force $dotZed | Out-Null

$settingsPath = Join-Path $dotZed 'settings.json'
$settings = @{}
if (Test-Path $settingsPath) {
    try { $settings = Get-Content $settingsPath -Raw | ConvertFrom-Json -AsHashtable }
    catch { throw "$settingsPath could not be read as JSON ($($_.Exception.Message)); add the entries from zed\project\settings.json by hand." }
}
$template = Get-Content (Join-Path $zed 'project\settings.json') -Raw
$template = $template.Replace('@RDILC@', (Fwd $stagedRdilc)).Replace('@DILC@', (Fwd $stagedDilc))
$tpl = $template | ConvertFrom-Json -AsHashtable
if ($stagedDap) { $tpl['lsp']['dil-lsp']['settings']['rdilDap'] = (Fwd $stagedDap) }
foreach ($k in $tpl.Keys) {
    if ($settings.ContainsKey($k) -and $settings[$k] -is [System.Collections.IDictionary]) {
        foreach ($k2 in $tpl[$k].Keys) { $settings[$k][$k2] = $tpl[$k][$k2] }
    } else { $settings[$k] = $tpl[$k] }
}
$settings | ConvertTo-Json -Depth 20 | Set-Content $settingsPath -Encoding utf8
Write-Host "settings:  $settingsPath"

$tasks = (Get-Content (Join-Path $zed 'project\tasks.json') -Raw).Replace('@RUST@', (Fwd $rust)).Replace('@RDILC@', (Fwd $stagedRdilc))
Set-Content (Join-Path $dotZed 'tasks.json') $tasks -Encoding utf8
Write-Host "tasks:     $(Join-Path $dotZed 'tasks.json')"

# ---- debugger: one launch scenario per rdil app built for it --------------------
# (Zed's debugger -> the extension's "rdil" adapter -> rdil-dap -> lldb-dap. An app is built
# for it with `cargo build -p <app> --profile rdbg`; its .dilmap files are found beside it.)
$scenarios = @()
$meta = $null
try { Push-Location $rust; $meta = cargo metadata --no-deps --format-version 1 2>$null | ConvertFrom-Json } finally { Pop-Location }
if ($meta) {
    foreach ($p in $meta.packages) {
        $build = Join-Path (Split-Path $p.manifest_path -Parent) 'build.rs'
        if (-not ((Test-Path $build) -and ((Get-Content $build -Raw) -match 'rdilc::build::app'))) { continue }
        foreach ($t in $p.targets | Where-Object { $_.kind -contains 'bin' }) {
            $exe = Join-Path $meta.target_directory "rdbg\$($t.name).exe"
            if (-not (Test-Path $exe)) { continue }
            $scenarios += [ordered]@{
                label   = "rdil: $($t.name)"
                adapter = 'rdil'
                request = 'launch'
                program = (Fwd $exe)
                cwd     = (Fwd (Split-Path $exe -Parent))
            }
        }
    }
}
if ($scenarios.Count -gt 0) {
    ConvertTo-Json -InputObject @($scenarios) -Depth 6 | Set-Content (Join-Path $dotZed 'debug.json') -Encoding utf8
    Write-Host "debugger:  $(Join-Path $dotZed 'debug.json')  ($($scenarios.Count) scenario(s))"
} else {
    Write-Host 'debugger:  no app built with --profile rdbg yet; build one, then re-run this script.'
}

# ---- snippets (Zed's user snippet folder) ---------------------------------------------
$snipDir = Join-Path $env:APPDATA 'Zed\snippets'
New-Item -ItemType Directory -Force $snipDir | Out-Null
Copy-Item (Join-Path $zed 'snippets\*.json') $snipDir -Force
Write-Host "snippets:  $snipDir  (dil, dil-requests, dil-queries)"

# ---- keymap: only when asked, and only by adding to the file ---------------------------
$keymapPath = Join-Path $env:APPDATA 'Zed\keymap.json'
if ($Keymap) {
    $ours = Get-Content (Join-Path $zed 'keymap.json') -Raw
    if ((Test-Path $keymapPath) -and ((Get-Content $keymapPath -Raw) -match 'rdil: check this file')) {
        Write-Host 'keymap:    already has the rdil bindings'
    } elseif (Test-Path $keymapPath) {
        Copy-Item $keymapPath "$keymapPath.bak" -Force
        $cur = (Get-Content $keymapPath -Raw).TrimEnd()
        $block = $ours.Trim().TrimStart('[').TrimEnd(']').Trim()
        $close = $cur.LastIndexOf(']')
        $head  = $cur.Substring(0, $close).TrimEnd()
        $sep   = if ($head.EndsWith('[') -or $head.EndsWith(',')) { '' } else { ',' }
        Set-Content $keymapPath ($head + $sep + "`n" + $block + "`n]`n") -Encoding utf8
        Write-Host "keymap:    added to $keymapPath (backup: keymap.json.bak)"
    } else {
        Copy-Item (Join-Path $zed 'keymap.json') $keymapPath
        Write-Host "keymap:    wrote $keymapPath"
    }
} else {
    Write-Host "keymap:    not touched (run with -Keymap to add zed\keymap.json to $keymapPath)"
}

Write-Host ''
Write-Host 'Last step, in Zed: command palette -> "zed: install dev extension" -> choose:'
Write-Host "    $(Join-Path $zed 'extension')"
Write-Host "then open $Project and a .dil file."
