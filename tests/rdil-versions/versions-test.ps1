<#
.SYNOPSIS
    Installed rdil versions end to end (tools\rdil-install, rdil-install.ps1, build.ps1): DIL's
    tests\dil-versions\versions-test.ps1 for rdil (DECISIONS.md D8, D76).

.DESCRIPTION
    Works in build\versions-test, never in C:\RDIL or this repository's tags:

      * rdil_version.txt, Cargo.toml's version, rdil's VERSION and dil_version.h agree
        (tools\check_version.py);
      * a throwaway git repository holding the working tree as it is now (tracked and new
        files), committed and tagged with the version rdil_version.txt says, and 9.9.9 and 9.9.9.9
        too; RDIL_INSTALL_REPO points the installer at it and RDIL_HOME at build\versions-test\home;
      * comparing, the newest of a list, selectors (RDIL_VERSIONS.md's tables);
      * the installer's refusals: not a version, a leading zero, five parts, a missing tag, a tag
        whose rdil_version.txt says another version (no folder left behind), a tag from before
        installable versions;
      * the install itself through rdil-install.ps1: the tag's tree (under the version's rust\), rdilc built and saying the
        version, installed.txt naming the commit, -List; asking again does nothing; a moved tag
        warned about;
      * resolving selectors against tags and installed folders together;
      * an app's choice (rdil-install use): a version (its tree, its shared target folder, the
        config's patches), a selector, "local", no "rdil", no Manifest.json, RDIL_LOCAL=1 and
        --local over a version, a workspace member, and the errors;
      * an app (samples\blank's sources outside the workspace, its Manifest.json naming the
        version) built for Windows with build.ps1: from the version's tree into its target folder;
        built again, nothing compiled; on the working tree (RDIL_LOCAL=1) and back; the exes the
        same size. -SkipApp leaves the app out (the slow half).

.EXAMPLE
    .\tests\rdil-versions\versions-test.ps1
    .\tests\rdil-versions\versions-test.ps1 -SkipApp
#>
param([switch] $Quiet, [switch] $SkipApp)

$ErrorActionPreference = 'Stop'
$rust = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$work = Join-Path $rust 'build\versions-test'
$appName = 'rdilversionsblank'
if (Test-Path $work) { Remove-Item $work -Recurse -Force }
New-Item -ItemType Directory -Force -Path $work | Out-Null

$script:passed = 0
$script:failed = 0
function Check([string] $what, [bool] $ok, [string] $detail = '') {
    if ($ok) {
        $script:passed++
        if (-not $Quiet) { Write-Host "PASS   : $what" }
    } else {
        $script:failed++
        Write-Host "FAIL   : $what $detail"
    }
}
function Join-Log($lines) { return (($lines | ForEach-Object { "$_" }) -join "`n") }
function Flat([string] $s) { return ($s -replace '\s+', ' ') }

# The tool, built once from the working tree and run as an exe (as use.ps1 runs it through cargo).
Push-Location $rust
try {
    $ErrorActionPreference = 'Continue'
    & cargo build -q -p rdil-install 2>&1 | ForEach-Object { "$_" } | Write-Host
    $ErrorActionPreference = 'Stop'
} finally { Pop-Location }
$tool = Join-Path $rust 'target\debug\rdil-install.exe'
function Tool { $ErrorActionPreference = 'Continue'; $o = Join-Log (& $tool @args 2>&1); $script:code = $LASTEXITCODE; return $o }

$version = ([IO.File]::ReadAllText((Join-Path $rust 'rdil_version.txt'))).Trim()
Check 'rdil_version.txt names a version' ($version -match '^\d+\.\d+\.\d+(\.\d+)?$') $version
$py = (Get-Command python -ErrorAction SilentlyContinue).Source
$log = Join-Log (& $py (Join-Path $rust 'tools\check_version.py') 2>&1)
Check "rdil_version.txt, Cargo.toml, rdil's VERSION and dil_version.h agree" ($LASTEXITCODE -eq 0) $log

$home_ = Join-Path $work 'home'
$saved = @{ RDIL_HOME = $env:RDIL_HOME; RDIL_INSTALL_REPO = $env:RDIL_INSTALL_REPO; RDIL_LOCAL = $env:RDIL_LOCAL }
try {
    # --- comparing and selecting -------------------------------------------------------------------
    $pairs = @(
        @('1.0.0', '1.0.0.0', 'ON'), @('1.0.0.0', '1.0.0', 'ON'), @('1.2.3', '1.2.3', 'ON'),
        @('1.2.3.4', '1.2.3.4', 'ON'), @('1.0.0', '1.0.0.1', 'OFF'), @('1.0.0.1', '1.0.1', 'OFF'),
        @('1.0.0', '1.0.1', 'OFF'), @('', '1.0.0', 'OFF'), @('1.0', '1.0.0', 'OFF'), @('1.0.0.0.0', '1.0.0', 'OFF'),
        @('1.00.0', '1.0.0', 'OFF'), @('01.0.0', '1.0.0', 'OFF'), @('1.0.0', '1.0.0.00', 'OFF'), @('1.10.0', '1.10.0.0', 'ON'))
    foreach ($p in $pairs) {
        $o = Tool same $p[0] $p[1]
        Check "same version: '$($p[0])' vs '$($p[1])' is $($p[2])" ($o.Trim() -eq $p[2]) $o
    }
    $ord = @(
        @('1.2.3', '1.2.10', '-1'), @('1.10.0', '1.9.9.9', '1'), @('1.0.0', '1.0.0.0', '0'), @('1.0.0.1', '1.0.0', '1'),
        @('2.0.0', '10.0.0', '-1'), @('99999999999999999999.0.0', '99999999999999999998.0.0.5', '1'))
    foreach ($p in $ord) {
        $o = Tool compare $p[0] $p[1]
        Check "order: '$($p[0])' vs '$($p[1])' is $($p[2])" ($o.Trim() -eq $p[2]) $o
    }
    $maxes = @(
        @('1.0.0 1.0.0.0 0.9.9', '1.0.0.0'), @('1.0.0.0 1.0.0 0.9.9', '1.0.0.0'), @('1.2.10 1.2.9.99 1.10.0 1.9.0', '1.10.0'),
        @('3.0.0', '3.0.0'), @('', ''))
    foreach ($p in $maxes) {
        $vs = @($p[0] -split ' ' | Where-Object { $_ })
        $o = Tool max @vs
        Check "newest of '$($p[0])' is '$($p[1])'" ($o.Trim() -eq $p[1]) $o
    }
    $sels = @(
        @('1', '1'), @('1.', '1'), @('1.*', '1'), @('1.2', '1.2'), @('1.2.', '1.2'), @('1.2.*', '1.2'),
        @('1.2.3', '1.2.3'), @('1.2.3.', '1.2.3'), @('1.2.3.*', '1.2.3'), @('1.2.3.4', '1.2.3.4'))
    foreach ($p in $sels) {
        $o = Tool selector $p[0]
        Check "selector '$($p[0])' fixes '$($p[1])'" ($script:code -eq 0 -and $o.Trim() -eq $p[1]) $o
    }
    foreach ($bad in '1.2.3.4.', '1.2.3.4.*', '*', '01', '1.02', '1.*.3', '1..2', 'v1', '1.2.3.4.5') {
        $o = Tool selector $bad
        Check "selector '$bad' refused" ($script:code -ne 0 -and (Flat $o) -match 'a version is major\.minor\.patch') $o
    }

    # --- a repository with the working tree, tagged -------------------------------------------------
    $tr = Join-Path $work 'repo'
    New-Item -ItemType Directory -Force -Path $tr | Out-Null
    $files = @(git -C $rust ls-files -co --exclude-standard)
    foreach ($f in $files) {
        $src = Join-Path $rust $f
        if (-not (Test-Path -LiteralPath $src -PathType Leaf)) { continue }   # deleted, not yet staged
        $dst = Join-Path $tr $f
        [IO.Directory]::CreateDirectory((Split-Path -Parent $dst)) | Out-Null
        [IO.File]::Copy($src, $dst, $true)
    }
    git -C $tr init -q 2>&1 | Out-Null
    git -C $tr add -A 2>&1 | Out-Null
    git -C $tr -c user.name=versions-test -c user.email=versions-test@example.invalid -c core.autocrlf=false `
        commit -q -m 'rdil for versions-test' 2>&1 | Out-Null
    git -C $tr tag $version
    git -C $tr tag 9.9.9
    git -C $tr tag 9.9.9.9
    $commit = (git -C $tr rev-parse HEAD).Trim()
    Check 'throwaway repository tagged' ($LASTEXITCODE -eq 0 -and $commit.Length -eq 40) $commit

    $env:RDIL_HOME = $home_
    $env:RDIL_INSTALL_REPO = $tr
    Remove-Item env:RDIL_LOCAL -ErrorAction SilentlyContinue

    # --- the installer's refusals ------------------------------------------------------------------
    $o = Tool install 'v1.0'
    Check 'refuses a version that is not major.minor.patch' ($script:code -ne 0 -and (Flat $o) -match 'a version is major\.minor\.patch') $o
    $o = Tool install '7.7.7'
    Check 'refuses a version with no tag' ($script:code -ne 0 -and (Flat $o) -match 'rdil "7\.7\.7": no version matches it') $o
    # 9.9.9.0 is exact, and is the tag 9.9.9 (a bare 9.9.9 would select 9.9.9.9).
    $o = Tool install '9.9.9.0'
    Check "refuses a tag whose rdil_version.txt says another version" ($script:code -ne 0 -and (Flat $o) -match ([regex]::Escape('tag 9.9.9 (')) -and (Flat $o) -match ([regex]::Escape("is rdil `"$version`" by its rust/rdil_version.txt"))) $o
    Check '...and leaves no folder for it' (-not (Test-Path (Join-Path $home_ '9.9.9')))
    $o = Tool install '9.9.9.9'
    Check 'a four-part version: taken from its tag, checked against rdil_version.txt' ($script:code -ne 0 -and (Flat $o) -match ([regex]::Escape('tag 9.9.9.9 (')) -and -not (Test-Path (Join-Path $home_ '9.9.9.9'))) $o
    $o = Tool install '01.0.0'
    Check 'refuses a leading zero' ($script:code -ne 0 -and (Flat $o) -match 'no leading zeros') $o
    $o = Tool install '1.0.0.0.1'
    Check 'refuses a five-part version' ($script:code -ne 0 -and (Flat $o) -match 'a version is major\.minor\.patch\[\.build\]') $o
    # An rdil from before installed versions (no rdil_version.txt): refused.
    git -C $tr rm -q rdil_version.txt 2>&1 | Out-Null
    git -C $tr -c user.name=versions-test -c user.email=versions-test@example.invalid commit -q -m old 2>&1 | Out-Null
    git -C $tr tag 0.0.1
    git -C $tr checkout -q $commit 2>&1 | Out-Null
    $o = Tool install '0.0.1'
    Check 'refuses a tag from before installable versions' ($script:code -ne 0 -and (Flat $o) -match 'predates installable rdil versions' -and -not (Test-Path (Join-Path $home_ '0.0.1'))) $o
    Push-Location $work
    try { $o = Tool --home relhome list } finally { Pop-Location }
    Check 'a relative RDIL_HOME: refused' ($script:code -ne 0 -and (Flat $o) -match 'is relative') $o

    # --- the install ---------------------------------------------------------------------------------
    $t = [Diagnostics.Stopwatch]::StartNew()
    $log = Join-Log (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $rust 'rdil-install.ps1') $version 2>&1)
    $code = $LASTEXITCODE
    $root = Join-Path $home_ $version
    Check "rdil-install.ps1 $version" ($code -eq 0) $log
    if (-not $Quiet) { Write-Host "         (install: $([int]$t.Elapsed.TotalSeconds) s)" }
    Check 'the tag''s tree, under rust\' (Test-Path (Join-Path $root 'rust\rdil_version.txt'))
    $rdilc = Join-Path $root 'bin\rdilc.exe'
    $said = if (Test-Path $rdilc) { (& $rdilc --version | Out-String).Trim() } else { '<no rdilc>' }
    Check 'rdilc built and says the version' ($said -eq "rdilc $version") $said
    $mark = Join-Path $root 'installed.txt'
    $markText = if (Test-Path $mark) { [IO.File]::ReadAllText($mark) } else { '' }
    Check 'installed.txt names the version and the commit' ($markText -match "version $([regex]::Escape($version))" -and $markText -match "commit $commit") $markText
    $log = Join-Log (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $rust 'rdil-install.ps1') -List 2>&1)
    Check '-List shows it' ($log -match ([regex]::Escape("$version $commit"))) $log
    $before = if (Test-Path $mark) { (Get-Item $mark).LastWriteTimeUtc } else { $null }
    $t = [Diagnostics.Stopwatch]::StartNew()
    $o = Tool install $version
    Check 'asked again: nothing to do' ($script:code -eq 0 -and $before -and (Get-Item $mark).LastWriteTimeUtc -eq $before -and $t.Elapsed.TotalSeconds -lt 30) $o
    # The tag moved after the install: said, the install kept.
    git -C $tr -c user.name=versions-test -c user.email=versions-test@example.invalid commit -q --allow-empty -m moved 2>&1 | Out-Null
    git -C $tr tag -f $version 2>&1 | Out-Null
    $o = Tool install $version
    Check 'a moved tag: warned, the install kept' ($script:code -eq 0 -and (Flat $o) -match 'but the tag' -and $before -and (Get-Item $mark).LastWriteTimeUtc -eq $before) $o
    git -C $tr tag -f $version $commit 2>&1 | Out-Null
    # A lost rdilc makes the install half made.
    # (not removed here: the app below needs it; tools\rdil-install's ensure() has the branch)

    # --- resolving a selector against tags + installed versions ------------------------------------------
    foreach ($tg in '5.0.0', '5.0.0.0', '5.1.5', '5.1.10', '5.10.0', '5.2.0.4', 'v5.99.0', '05.0.0', 'release') {
        git -C $tr tag $tg $commit 2>&1 | Out-Null
    }
    $fake = Join-Path $home_ '6.0.0.7'
    New-Item -ItemType Directory -Force -Path (Join-Path $fake 'bin'), (Join-Path $home_ '6.0.0.9') | Out-Null
    [IO.File]::WriteAllText((Join-Path $fake 'installed.txt'), "version 6.0.0.7`ncommit 0`n")
    [IO.File]::WriteAllText((Join-Path $fake 'bin\rdilc.exe'), '')
    $res = @(
        @('5', '5.10.0'), @('5.', '5.10.0'), @('5.*', '5.10.0'), @('5.1', '5.1.10'), @('5.1.*', '5.1.10'),
        @('5.0', '5.0.0.0'), @('5.0.0', '5.0.0.0'), @('5.0.0.0', '5.0.0.0'), @('5.2.0', '5.2.0.4'), @('5.2.0.4', '5.2.0.4'),
        @('5.1.5', '5.1.5'), @('6', '6.0.0.7'), @('6.0.0.', '6.0.0.7'), @('9', '9.9.9.9'), @('9.9.9', '9.9.9.9'))
    foreach ($p in $res) {
        $o = Tool resolve $p[0]
        Check "resolve '$($p[0])' -> $($p[1])" ($script:code -eq 0 -and $o.Trim() -eq $p[1]) $o
    }
    foreach ($s in '5.2.0.0', '5.99', '7', '6.0.0.9') {
        $o = Tool resolve $s
        Check "resolve '$s': nothing matches" ($script:code -ne 0 -and (Flat $o) -match ([regex]::Escape("rdil `"$s`": no version matches it"))) $o
    }
    $log = Join-Log (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $rust 'rdil-install.ps1') -List 2>&1)
    Check '-List: a half-made folder said as one' ($log -match '6\.0\.0\.9 \(incomplete') $log
    Remove-Item $fake, (Join-Path $home_ '6.0.0.9') -Recurse -Force

    # --- an app's choice (rdil-install use) -----------------------------------------------------------------
    $n = 0
    # $manifest untyped: a [string] would turn $null ("no Manifest.json") into an empty file.
    function Use-Rdil($manifest, [hashtable] $envs = @{}, [string[]] $more = @()) {
        $script:n++
        $d = Join-Path $work "use$script:n"
        New-Item -ItemType Directory -Force -Path $d | Out-Null
        [IO.File]::WriteAllText((Join-Path $d 'Cargo.toml'),
            "[package]`nname = `"use$script:n`"`nversion = `"1.0.0`"`nedition = `"2024`"`n`n[workspace]`n`n[dependencies]`nrdil = `"1`"`nrdil-ui = { version = `"1`", features = [] }`nown = { path = `"../own`" }`n`n[build-dependencies]`nrdilc = `"1`"`n")
        if ($null -ne $manifest) {
            [IO.File]::WriteAllText((Join-Path $d 'Manifest.json'), $manifest, (New-Object Text.UTF8Encoding $false))
        }
        $was = @{}
        foreach ($k in $envs.Keys) { $was[$k] = [Environment]::GetEnvironmentVariable($k); Set-Item "env:$k" $envs[$k] }
        try { $out = Tool use $d @more } finally { foreach ($k in $envs.Keys) { [Environment]::SetEnvironmentVariable($k, $was[$k]) } }
        $r = @{ Ok = ($script:code -eq 0); Log = $out; Kv = @{}; Config = '' }
        foreach ($l in ($out -split "`n")) { if ($l -match '^([a-z]+)=(.*)$') { $r.Kv[$Matches[1]] = $Matches[2].Trim() } }
        if ($r.Kv['config'] -and (Test-Path $r.Kv['config'])) { $r.Config = [IO.File]::ReadAllText($r.Kv['config']) }
        return $r
    }
    $rootFwd = $root -replace '\\', '/'
    $treeFwd = $rust -replace '\\', '/'
    $r = Use-Rdil "{ `"name`": `"t`", `"rdil`": `"$version`" }"
    Check 'a version: its tree' ($r.Ok -and $r.Kv['tree'] -eq "$rootFwd/rust" -and $r.Kv['version'] -eq $version) $r.Log
    Check "a version: its shared target folder" ($r.Kv['target'] -eq "$rootFwd/target") $r.Kv['target']
    Check 'a version: the toolchain its tree pins' ($r.Kv['toolchain'] -match '^nightly-') $r.Kv['toolchain']
    Check "a version: the config patches the app's rdil crates to its tree" ($r.Config -match ([regex]::Escape("rdil = { path = `"$rootFwd/rust/crates/rdil`" }")) -and $r.Config -match ([regex]::Escape("rdil-ui = { path = `"$rootFwd/rust/crates/rdil-ui`" }")) -and $r.Config -match ([regex]::Escape("rdilc = { path = `"$rootFwd/rust/rdilc`" }"))) $r.Config
    Check "a version: ...not what it names by path" ($r.Config -notmatch '(?m)^own ') $r.Config
    Check "a version: ...the tree's own patches and profiles, offline" ($r.Config -match ([regex]::Escape("cc = { path = `"$rootFwd/rust/third_party/cc`" }")) -and $r.Config -match '\[profile\.release\]' -and $r.Config -match 'offline = true') $r.Config
    $r = Use-Rdil "{ `"name`": `"t`", `"rdil`": `"$version`" }" @{ RDIL_HOME = 'relhome' }
    Check 'a relative RDIL_HOME: an app on a version refuses it' ((-not $r.Ok) -and (Flat $r.Log) -match 'is relative') $r.Log
    $r = Use-Rdil '{ "name": "t", "rdil": "local" }' @{ RDIL_HOME = 'relhome' }
    Check 'a relative RDIL_HOME: no matter to an app on the working tree' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd) $r.Log
    $r = Use-Rdil '{ "name": "t", "rdil": "local" '
    Check 'error: Manifest.json not JSON, said at once' ((-not $r.Ok) -and (Flat $r.Log) -match 'not a JSON object') $r.Log
    $r = Use-Rdil '{ "name": "t", "rdil": "local" }'
    Check '"local": the working tree' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd -and $r.Kv['version'] -eq 'local' -and $r.Config -match ([regex]::Escape("rdil = { path = `"$treeFwd/crates/rdil`" }"))) $r.Log
    $r = Use-Rdil '{ "name": "t" }'
    Check 'no "rdil": the working tree' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd -and $r.Kv['version'] -eq 'local') $r.Log
    $r = Use-Rdil $null
    Check 'no Manifest.json: the working tree' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd) $r.Log
    $r = Use-Rdil "{ `"name`": `"t`", `"rdil`": `"$version`" }" @{ RDIL_LOCAL = '1' }
    Check 'RDIL_LOCAL=1 over a version: the working tree, and says so' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd -and $r.Log -match 'RDIL_LOCAL; Manifest.json asks for') $r.Log
    $r = Use-Rdil "{ `"name`": `"t`", `"rdil`": `"$version`" }" @{} @('--local')
    Check '--local (-LocalRdil) over a version: the working tree' ($r.Ok -and $r.Kv['tree'] -eq $treeFwd -and $r.Log -match '-LocalRdil; Manifest.json asks for') $r.Log
    $r = Use-Rdil ([string][char]0xFEFF + '{ "rdil": "local" }')
    Check 'a byte order mark before the JSON: read' ($r.Ok -and $r.Kv['version'] -eq 'local') $r.Log
    $r = Use-Rdil '{ "rdil": 5 }'
    Check 'error: "rdil" not a string' ((-not $r.Ok) -and (Flat $r.Log) -match '"rdil" is a version string') $r.Log
    $r = Use-Rdil '{ "rdil": "1.0.x" }'
    Check 'error: "rdil" neither a version nor a selector' ((-not $r.Ok) -and (Flat $r.Log) -match 'a version is major\.minor\.patch') $r.Log
    $sel = ($version -split '\.')[0..1] -join '.'
    $r = Use-Rdil "{ `"name`": `"t`", `"rdil`": `"$sel.*`" }"
    Check "a selector ($sel.*): the version it picks" ($r.Ok -and $r.Kv['version'] -eq $version -and $r.Kv['tree'] -eq "$rootFwd/rust" -and $r.Log -match ([regex]::Escape("for Manifest.json's `"$sel.*`""))) $r.Log
    $r = Use-Rdil '{ "rdil": "7.7.7" }'
    Check 'error: a version with no tag' ((-not $r.Ok) -and (Flat $r.Log) -match 'rdil "7\.7\.7": no version matches it') $r.Log
    $r = Use-Rdil '{ "rdil": "7.7.7.7.7" }'
    Check 'error: a five-part "rdil"' ((-not $r.Ok) -and (Flat $r.Log) -match 'a version is major\.minor\.patch\[\.build\]') $r.Log
    # A member of this repository's workspace is the working tree, whatever its manifest says.
    $o = Tool use (Join-Path $rust 'samples\blank')
    Check "a workspace member: the working tree, no config" ($script:code -eq 0 -and $o -match 'member=1' -and $o -match '(?m)^config=$' -and $o -match '(?m)^version=local') $o
    $o = Tool variants (Join-Path $rust 'samples\blank')
    Check 'variants: none listed, said' ($script:code -ne 0 -and (Flat $o) -match 'lists no variants') $o

    # --- an app on the version -------------------------------------------------------------------------
    if (-not $SkipApp) {
        $app = Join-Path $work $appName
        New-Item -ItemType Directory -Force -Path $app | Out-Null
        foreach ($f in 'blank.dil', 'build.rs', 'main.rs') { Copy-Item (Join-Path $rust "samples\blank\$f") $app }
        [IO.File]::WriteAllText((Join-Path $app 'Cargo.toml'),
            "[package]`nname = `"$appName`"`nversion = `"1.0.0`"`nedition = `"2024`"`npublish = false`n`n[workspace]`n`n" +
            "[[bin]]`nname = `"$appName`"`npath = `"main.rs`"`n`n[features]`nhybrid_crt = [`"rdil/hybrid_crt`"]`naccessibility = [`"rdil/accessibility`"]`n`n" +
            "[dependencies]`nrdil = `"1`"`nrdil-ui = `"1`"`nrdil-core = `"1`"`nrdil-render = `"1`"`n`n[build-dependencies]`nrdilc = `"1`"`n")
        [IO.File]::WriteAllText((Join-Path $app 'Manifest.json'),
            "{ `"version`": `"1.0`", `"rdil`": `"$version`", `"platforms`": [`"windows`"], `"name`": `"Versions Blank`", `"id`": `"$appName`" }",
            (New-Object Text.UTF8Encoding $false))
        $outDir = Join-Path $rust "out\$appName-win64"
        function Build-App([string] $what, [hashtable] $envs = @{}) {
            $was = @{}
            foreach ($k in $envs.Keys) { $was[$k] = [Environment]::GetEnvironmentVariable($k); Set-Item "env:$k" $envs[$k] }
            try {
                $t = [Diagnostics.Stopwatch]::StartNew()
                $console = Join-Log (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $rust 'build.ps1') -Project $app -Platform windows *>&1)
                $ok = ($LASTEXITCODE -eq 0)
            } finally {
                foreach ($k in $envs.Keys) { [Environment]::SetEnvironmentVariable($k, $was[$k]) }
            }
            $exe = Get-Item (Join-Path $outDir "$appName.exe") -ErrorAction SilentlyContinue
            if (-not $Quiet) { Write-Host "         (${what}: $([int]$t.Elapsed.TotalSeconds) s)" }
            return @{ Ok = $ok; Console = $console; Exe = $exe; Rdil = ($console -match 'Compiling rdil(c|-[a-z0-9-]+)? v'); Noise = ($console -match 'was not used in the crate graph') }
        }
        $b1 = Build-App 'build on the version'
        Check 'app on the version builds' ($b1.Ok -and $b1.Exe) $b1.Console
        Check "...from the version's tree" ($b1.Console -match ([regex]::Escape("rdil        $version (")) -and $b1.Console -match ([regex]::Escape("$root\rust\crates\rdil-ui"))) ''
        Check "...into the version's target folder" (Test-Path (Join-Path $root "target\small\x86_64-pc-windows-msvc\release\$appName.exe")) ''
        Check '...without the build-std patch noise' (-not $b1.Noise) ''
        $size1 = if ($b1.Exe) { $b1.Exe.Length } else { 0 }
        $b2 = Build-App 'again'
        Check 'built again: nothing of rdil compiled' ($b2.Ok -and -not $b2.Rdil) $b2.Console
        $b3 = Build-App 'the working tree' @{ RDIL_LOCAL = '1' }
        Check 'on the working tree (RDIL_LOCAL=1) it builds' ($b3.Ok -and $b3.Exe -and $b3.Console -match 'this working tree' -and $b3.Console -match 'RDIL_LOCAL; Manifest.json asks for') $b3.Console
        $size3 = if ($b3.Exe) { $b3.Exe.Length } else { 0 }
        Check 'the same exe size from the version and the working tree' ($size1 -gt 0 -and [Math]::Abs($size1 - $size3) -le 512) "$size1 vs $size3"
        $b4 = Build-App 'back on the version'
        Check 'back on the version: nothing of rdil compiled' ($b4.Ok -and -not $b4.Rdil) $b4.Console
        Remove-Item $outDir -Recurse -Force -ErrorAction SilentlyContinue
    }
} finally {
    foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
}

Write-Host ("Totals: {0} passed, {1} failed" -f $script:passed, $script:failed)
exit ([int]($script:failed -ne 0))
