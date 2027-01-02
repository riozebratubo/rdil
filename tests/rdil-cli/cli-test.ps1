<#
.SYNOPSIS
    The rdil command-line tool (tools/rdil-cli): --create, --add-db, --from-skeleton, --set-rdil-root, --list,
    --install, --install-local.

.DESCRIPTION
    Works in build\rdil-cli-test-<part>, never in C:\RDIL, this repository's tags or the network:

      * the tool, built by cargo and copied there;
      * --create: every file, the names in them, no @WORD@ left, nothing written over a folder in use, the
        names it refuses; --add-db; --from-skeleton from a small app written here, and from samples\habits;
        rdil-root.txt only for an app whose folder does not lead up to the checkout;
      * --list over a made-up RDIL_HOME, in version order;
      * --install and --install-local's refusals, with a throwaway clone for GitHub's (RDIL_GITHUB_REPO);
      * (-Part installs) the two installs, side by side: the working tree as 9.8.7.6 and the clone's tag (the
        last commit's files), each with its rdilc built and saying its version, and the checkout's own index,
        tags and rdil_version.txt as they were;
      * (-Part apps) the apps --create makes, plain, with a database and from samples\habits and
        samples\appskeleton, built for Windows through their own build.ps1.

    (The tool's own unit tests: cargo test -p rdil-cli -p rdil-install.)

.EXAMPLE
    .\tests\rdil-cli\cli-test.ps1 -Part quick
    .\tests\rdil-cli\cli-test.ps1
#>
param(
    [switch] $Quiet,
    # quick: no installs, no apps built. installs, apps: the quick ones and that half; each part has a
    # work folder of its own, so the two can run at the same time.
    [ValidateSet('all', 'quick', 'installs', 'apps')] [string] $Part = 'all'
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$work = Join-Path $repo "build\rdil-cli-test-$Part"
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
function Write-Text([string] $path, [string] $text) {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $path) | Out-Null
    [IO.File]::WriteAllText($path, $text, (New-Object Text.UTF8Encoding $false))
}
function Read-Text([string] $path) {
    if (Test-Path -LiteralPath $path) { return [IO.File]::ReadAllText($path) }
    return ''
}

Push-Location $repo
try {
    $ErrorActionPreference = 'Continue'   # cargo's progress is on stderr
    $log = (& cargo build --offline --release -q -p rdil-cli 2>&1 | ForEach-Object { "$_" }) -join "`n"
    $code = $LASTEXITCODE
} finally { Pop-Location; $ErrorActionPreference = 'Stop' }
if ($code) { Write-Host $log; Write-Host '0 passed, 1 failed'; exit 1 }
# (run from there: an update of the checkout's own does not meet it)
$rdil = Join-Path $work 'rdil.exe'
Copy-Item -LiteralPath (Join-Path $repo 'target\release\rdil-cli.exe') -Destination $rdil

# rdil with these arguments: its exit code, and what it said with the line breaks flattened.
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
function Rdil {
    $ErrorActionPreference = 'Continue'   # 5.1 makes an error of each stderr line
    $said = (& $rdil @args 2>&1 | ForEach-Object { "$_" }) -join "`n"
    return @{ Code = $LASTEXITCODE; Said = ($said -replace '\s+', ' ') }
}

$version = (Read-Text (Join-Path $repo 'rdil_version.txt')).Trim()
$names = 'RDIL_HOME', 'RDIL_ROOT', 'RDIL_GITHUB_REPO', 'RDIL_INSTALL_REPO', 'RDIL_SKELETON', 'RDIL_LOCAL'
$saved = @{}
foreach ($n in $names) { if (Test-Path "Env:$n") { $saved[$n] = (Get-Item "Env:$n").Value; Remove-Item "Env:$n" } }
$away = Join-Path ([IO.Path]::GetTempPath()) "rdil-cli-test-$PID"
Push-Location $work
try {
    $r = Rdil --version
    Check '--version' ($r.Code -eq 0 -and $r.Said -eq "rdil $version") $r.Said

    foreach ($a in @('--help'), @('--create'), @('--create', '--help')) {
        $r = Rdil @a
        $gone = '--add-db', '--from-skeleton', '--name', '--id', '--rdil' | Where-Object { -not $r.Said.Contains(" $_ ") }
        Check "rdil $($a -join ' '): lists --create's options" (-not $gone -and $r.Code -eq $(if ($a[-1] -eq '--help') { 0 } else { 2 })) "$($r.Code) $gone"
    }

    # --- --create -------------------------------------------------------------------------------------
    $r = Rdil --create clitplain
    $app = Join-Path $work 'clitplain'
    Check '--create' ($r.Code -eq 0) $r.Said
    $want = '.gitattributes', '.gitignore', 'android.rs', 'AndroidManifest.xml', 'build.bat', 'build.ps1', 'build.rs', 'build.sh',
            'Cargo.toml', 'LinuxManifest.json', 'MacManifest.json', 'main.rs', 'Manifest.json', 'README.md', 'WindowsManifest.json',
            'ui\main.dil'
    $has = @(Get-ChildItem $app -Recurse -File -Force | ForEach-Object { $_.FullName.Substring($app.Length + 1) })
    Check '...its files, and no rdil-root.txt inside the checkout' (-not (Compare-Object $want $has)) ($has -join ' ')
    $m = Read-Text (Join-Path $app 'Manifest.json') | ConvertFrom-Json
    Check '...local rdil, every platform' ($m.rdil -eq 'local' -and ($m.platforms -join ' ') -eq 'android windows linux macos')
    Check '...named after the folder' ($m.name -eq 'Clitplain' -and $m.id -eq 'com.example.clitplain')
    Check '...build.sh with LF, build.bat with CRLF' (-not (Read-Text "$app\build.sh").Contains("`r") -and
        ((Read-Text "$app\build.bat") -replace "`r`n", '').Contains("`n") -eq $false)
    Check '...build.ps1 parses' ($null -ne [scriptblock]::Create((Read-Text "$app\build.ps1")))

    $title = 'Minhas anota' + [char]0xE7 + [char]0xF5 + 'es'
    $r = Rdil --create Clit-Notes --name $title --id org.example.notes --rdil 1.0 --add-db
    $app = Join-Path $work 'Clit-Notes'
    Check '--create with every option' ($r.Code -eq 0) $r.Said
    $m = Read-Text (Join-Path $app 'Manifest.json') | ConvertFrom-Json
    Check '...the title, the id, the version' ($m.name -ceq $title -and $m.id -eq 'org.example.notes' -and $m.rdil -eq '1.0') "$($m.name) $($m.id) $($m.rdil)"
    Check '...Android has the id' ((Read-Text "$app\AndroidManifest.xml").Contains('package="org.example.notes"'))
    Check '...a folder with other characters: a cargo package of letters and digits' ((Read-Text "$app\Cargo.toml") -match '(?m)^name = "clitnotes"')
    Check '--add-db: the queries and who runs them' ((Test-Path "$app\src\store.qry") -and (Test-Path "$app\src\store.rs") -and
        (Read-Text "$app\build.rs").Contains('src/store.qry') -and (Read-Text "$app\Cargo.toml").Contains('rdil-sql') -and (Read-Text "$app\ui\main.dil").Contains('Store.notes'))
    $left = Get-ChildItem 'clitplain', 'Clit-Notes' -Recurse -File -Force |
        Select-String -Pattern '@(SLUG|TITLE|ID|RDIL)@' -List
    Check 'no template word left anywhere' (-not $left) "$left"

    $r = Rdil --create clitplain
    Check 'a folder in use: refused' ($r.Code -eq 1 -and $r.Said -match 'not an empty folder; nothing was written') $r.Said
    New-Item -ItemType Directory 'clitempty' | Out-Null
    $r = Rdil --create clitempty
    Check 'an empty folder: used' ($r.Code -eq 0 -and (Test-Path 'clitempty\main.rs')) $r.Said
    foreach ($bad in @(@('class'), @('9lives'), @('a+b'), @('app'), @('mod'), @('ok1', '--id', 'notdotted'), @('ok1', '--id', 'org.new.app'),
                       @('ok1', '--name', 'a<b'), @('ok1', '--rdil', 'v1'), @('ok1', '--force'), @('ok1', '--list'), @('ok1', '--nonsense'))) {
        $r = Rdil --create @bad
        Check "refused: --create $($bad -join ' ')" ($r.Code -eq 2 -and -not (Test-Path $bad[0])) "$($r.Code) $($r.Said)"
    }
    $r = Rdil --add-db
    Check '--add-db alone: says what it goes with' ($r.Code -eq 2 -and $r.Said -match 'nothing to do') $r.Said

    # Outside the checkout's folders: rdil-root.txt names it, and build.ps1 finds it there.
    $r = Rdil --create (Join-Path $away 'clitaway')
    Check 'an app elsewhere: rdil-root.txt names the checkout' ($r.Code -eq 0 -and (Read-Text "$away\clitaway\rdil-root.txt").Contains($repo)) $r.Said

    # --- --from-skeleton ------------------------------------------------------------------------------
    $sk = Join-Path $work 'oldskel'
    Write-Text "$sk\Manifest.json" '{ "version": "2.0.0", "rdil": "1.0.0", "platforms": ["windows"], "name": "Old Skeleton", "id": "org.old.oldskel" }'
    Write-Text "$sk\WindowsManifest.json" '{ "id": "oldskel" }'
    Write-Text "$sk\AndroidManifest.xml" '<manifest package="org.old.oldskel"/>'
    $cargo = "[package]`nname = `"oldskel`"`nversion = `"2.0.0`"`n[workspace]`n[[bin]]`nname = `"oldskel`"`npath = `"main.rs`"`n[dependencies]`nrdil = `"1`"`n"
    Write-Text "$sk\Cargo.toml" $cargo
    Write-Text "$sk\build.rs" "fn main() { rdilc::build::app(&[`"ui/oldskel.dil`"], &rdilc::build::Options::default()); }`n"
    Write-Text "$sk\main.rs" "mod oldskel_x {}`nfn oldskel() {}`nuse oldskel::Oldskel;`n"
    Write-Text "$sk\ui\oldskel.dil" "Oldskel : Item { property string t: `"Old Skeleton`" }`n"
    Write-Text "$sk\Cargo.lock" 'x'
    Write-Text "$sk\target\junk.txt" 'junk'
    Write-Text "$sk\build\junk.txt" 'junk'
    [IO.File]::WriteAllBytes("$sk\icon.png", [byte[]](0x89, 0x50, 0, 0x0D, 0x0A, 0x1A, 0x0A, 255, 111))
    $r = Rdil --create clitskel --name 'New One' --from-skeleton oldskel
    $app = Join-Path $work 'clitskel'
    Check '--from-skeleton' ($r.Code -eq 0) $r.Said
    $m = Read-Text "$app\Manifest.json" | ConvertFrom-Json
    Check '...new names, local rdil, the rest of the manifest kept' ($m.name -eq 'New One' -and $m.id -eq 'com.example.clitskel' -and
        $m.rdil -eq 'local' -and $m.version -eq '2.0.0') "$($m.name) $($m.id) $($m.rdil)"
    Check '...files named after the app renamed, with what names them' ((Test-Path "$app\ui\clitskel.dil") -and
        (Read-Text "$app\build.rs").Contains('"ui/clitskel.dil"') -and
        (Read-Text "$app\main.rs") -eq "mod oldskel_x {}`nfn clitskel() {}`nuse clitskel::Oldskel;`n") (Read-Text "$app\main.rs")
    Check '...the title in a screen; the component as it was' ((Read-Text "$app\ui\clitskel.dil") -eq "Oldskel : Item { property string t: `"New One`" }`n")
    Check '...the cargo package and its program' ((Read-Text "$app\Cargo.toml") -eq $cargo.Replace('oldskel', 'clitskel')) (Read-Text "$app\Cargo.toml")
    Check '...pictures byte for byte, build\, target\ and Cargo.lock left behind' (-not (Test-Path "$app\build") -and
        -not (Test-Path "$app\target") -and -not (Test-Path "$app\Cargo.lock") -and
        (Get-FileHash "$app\icon.png").Hash -eq (Get-FileHash "$sk\icon.png").Hash)
    $r = Rdil --create clitskel2 --from-skeleton oldskel --add-db
    Check '--add-db over a skeleton with no database: refused, nothing written' ($r.Code -eq 1 -and -not (Test-Path 'clitskel2')) $r.Said
    Write-Text "$work\member\Cargo.toml" $cargo.Replace('rdil = "1"', 'rdil = { path = "../crates/rdil" }')
    Write-Text "$work\member\build.rs" (Read-Text "$sk\build.rs")
    $r = Rdil --create clitskel2 --from-skeleton member
    Check '--from-skeleton one with crates from outside its folder: refused' ($r.Code -eq 1 -and $r.Said -match 'outside its own folder' -and -not (Test-Path 'clitskel2')) $r.Said
    $env:RDIL_SKELETON = $sk
    $r = Rdil --create clitskel3 --from-skeleton
    Check '--from-skeleton alone: RDIL_SKELETON' ($r.Code -eq 0 -and (Test-Path 'clitskel3\ui\clitskel3.dil')) $r.Said
    Remove-Item Env:RDIL_SKELETON
    Write-Text "$work\sub\rdil-skeleton.txt" "# the skeleton`n../oldskel`n"
    Push-Location sub
    $r = Rdil --create ../clitskel4 --from-skeleton
    Pop-Location
    Check '--from-skeleton alone: the nearest rdil-skeleton.txt' ($r.Code -eq 0 -and (Test-Path 'clitskel4\ui\clitskel4.dil')) $r.Said
    $r = Rdil --create clitown --from-skeleton --name 'My Own' --id org.example.clitown
    $left = Get-ChildItem clitown -Recurse -File | Where-Object { $_.Extension -notin '.png', '.ttf' } | Select-String 'appskeleton|App Skeleton'
    Check "--from-skeleton alone: rdil's own, renamed all through" ($r.Code -eq 0 -and -not $left -and (Test-Path 'clitown\ui\fonts\LICENSE-Apache-2.0.txt')) "$($r.Said) $left"
    $r = Rdil --create clithabits --from-skeleton (Join-Path $repo 'samples\habits') --add-db
    Check '--from-skeleton a sample' ($r.Code -eq 0 -and $r.Said -match 'has a database already') $r.Said

    # --- --set-rdil-root: into a registry key of the test's own, never the user's variables ------------------
    $key = "Software\rdil-cli-test-$PID"
    $env:RDIL_CLI_ENV_KEY = $key
    $real = [Environment]::GetEnvironmentVariable('RDIL_ROOT', 'User')
    try {
        $env:RDIL_ROOT = Join-Path $work 'nowhere'   # a stale one does not stop it from being replaced
        foreach ($flag in '--set-rdil-root', '-set-rdil-root') {
            $r = Rdil $flag
            Check "$flag`: this checkout" ($r.Code -eq 0 -and (Get-ItemProperty "HKCU:\$key").RDIL_ROOT -eq $repo) $r.Said
            Remove-ItemProperty "HKCU:\$key" RDIL_ROOT -ErrorAction SilentlyContinue
        }
        $odd = Join-Path $work ('d' + [char]0xED + "l's copy")
        foreach ($f in 'rust-toolchain.toml', 'rdilc\Cargo.toml', 'crates\rdil\Cargo.toml') { Write-Text "$odd\$f" '' }
        $r = Rdil --set-rdil-root $odd
        Check '--set-rdil-root <folder>: kept as typed' ($r.Code -eq 0 -and (Get-ItemProperty "HKCU:\$key").RDIL_ROOT -ceq $odd) $r.Said
        $r = Rdil --set-rdil-root $work
        Check '--set-rdil-root: not a checkout, left as it was' ($r.Code -eq 1 -and (Get-ItemProperty "HKCU:\$key").RDIL_ROOT -ceq $odd) $r.Said
        Check "...the user's own RDIL_ROOT untouched" ([Environment]::GetEnvironmentVariable('RDIL_ROOT', 'User') -eq $real)
    } finally {
        Remove-Item Env:RDIL_ROOT
        Remove-Item Env:RDIL_CLI_ENV_KEY
        Remove-Item "HKCU:\$key" -Recurse -ErrorAction SilentlyContinue
    }

    # --- --list ---------------------------------------------------------------------------------------
    $env:RDIL_HOME = Join-Path $work 'home-list'
    $r = Rdil --list
    Check '--list: nothing installed' ($r.Code -eq 0 -and $r.Said -match 'no rdil versions installed') $r.Said
    foreach ($v in '1.2.10', '1.2.9', '1.10.0.1') {
        Write-Text "$env:RDIL_HOME\$v\installed.txt" "version $v`ncommit 0123456789abcdef`ninstalled 2026-01-02T03:04:05`nfrom D:/somewhere`n"
    }
    Write-Text "$env:RDIL_HOME\1.3.0\installed.txt" "version 1.3.0`ncommit 0123456789abcdef`ninstalled 2026-01-02T03:04:05`nfrom D:/here`nsource local`nchanged yes`n"
    New-Item -ItemType Directory "$env:RDIL_HOME\2.0.0", "$env:RDIL_HOME\junk" | Out-Null
    $r = Rdil --list
    Check '--list: in version order, where each is from, a half-made one' ($r.Said -match (
        '1\.2\.9 2026-01-02 012345678 D:/somewhere 1\.2\.10 .* 1\.3\.0 .* the files of D:/here, with uncommitted changes 1\.10\.0\.1 .* 2\.0\.0 incomplete') -and
        $r.Said -notmatch 'junk') $r.Said

    # --- installing: the refusals -----------------------------------------------------------------------
    # "GitHub": a bare clone of this repository, its last commit tagged with the version that commit says.
    $gh = Join-Path $work 'github.git'
    $ghv = (git -C $repo show HEAD:rdil_version.txt | Out-String).Trim()
    $ErrorActionPreference = 'Continue'
    git clone -q --bare --no-tags $repo $gh 2>&1 | Out-Null
    foreach ($t in @(git -C $gh tag -l)) { git -C $gh tag -d $t 2>&1 | Out-Null }
    foreach ($t in $ghv, '0.5.0', 'v3.0.0') { git -C $gh tag $t 2>&1 | Out-Null }
    $ErrorActionPreference = 'Stop'
    # (a file:// address, as a network one: git then fetches the one tag and not every commit)
    $gh = 'file:///' + $gh.Replace('\', '/')
    $env:RDIL_GITHUB_REPO = $gh
    $inst = Join-Path $work 'home'
    $env:RDIL_HOME = $inst
    $r = Rdil --install 7.7.7.7
    Check '--install: a version GitHub does not have, and the ones it has' ($r.Code -ne 0 -and $r.Said -match 'no such version' -and
        $r.Said -match ([regex]::Escape("It has: 0.5.0, $ghv."))) $r.Said
    $env:RDIL_GITHUB_REPO = Join-Path $work 'nowhere'
    $r = Rdil --install $ghv
    Check '--install: a repository that does not answer' ($r.Code -ne 0 -and $r.Said -match 'could not read the versions') $r.Said
    $env:RDIL_GITHUB_REPO = $gh
    foreach ($bad in 'v1.0.0', '1.02') {
        $r = Rdil --install $bad
        Check "--install $bad`: refused" ($r.Code -eq 2) $r.Said
    }
    $r = Rdil --install-local 1.0
    Check '--install-local: a whole version only' ($r.Code -eq 2) $r.Said
    $r = Rdil --install-local 1.0.100
    Check '--install-local: parts under 100' ($r.Code -ne 0 -and $r.Said -match 'under 100') $r.Said
    Write-Text "$inst\9.8.7\installed.txt" "version 9.8.7`ncommit 0`n"
    $r = Rdil --install-local 9.8.7
    Check '--install-local: one there already is kept' ($r.Code -ne 0 -and $r.Said -match 'installed already') $r.Said

    if ($Part -in 'all', 'installs') {
        # --- the two installs, side by side -------------------------------------------------------------
        $before = (git -C $repo status --porcelain) -join "`n"
        $index = (git -C $repo ls-files -s | Out-String).GetHashCode()
        $tags = (git -C $repo tag -l) -join ' '
        $runs = foreach ($a in @(@('--install-local', '9.8.7.6'), @('--install', $ghv))) {
            $o = Join-Path $work "install$($a[0]).txt"
            $p = Start-Process -FilePath $rdil -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput $o -RedirectStandardError "$o.err"
            [void]$p.Handle   # so ExitCode is there afterwards
            @{ P = $p; Out = $o; Args = $a }
        }
        foreach ($x in $runs) {
            $x.P.WaitForExit()
            $v = $x.Args[1]
            $said = (Read-Text $x.Out) + (Read-Text "$($x.Out).err")
            Check "$($x.Args -join ' ')" ($x.P.ExitCode -eq 0) $said
            $rdilc = "$inst\$v\bin\rdilc.exe"
            $says = if (Test-Path $rdilc) { (& $rdilc --version | Out-String).Trim() } else { '<no rdilc>' }
            Check '...its rdilc says the version' ($says -eq "rdilc $v") $says
        }
        $mark = (Read-Text "$inst\9.8.7.6\installed.txt") -replace "`r", ''
        Check '...the local one: says so, and the commit it was on' ($mark -match '(?m)^source local$' -and $mark -match "commit $(git -C $repo rev-parse HEAD)") $mark
        Check '...with a file not committed yet, if there is one' (Test-Path "$inst\9.8.7.6\rust\tools\rdil-cli\src\main.rs")
        $mark = (Read-Text "$inst\$ghv\installed.txt") -replace "`r", ''
        Check "...GitHub's: says where from" ($mark -match '(?m)^source github$' -and $mark.Contains("from $gh")) $mark
        Check "...the checkout's index and tags as they were" ((git -C $repo ls-files -s | Out-String).GetHashCode() -eq $index -and
            ((git -C $repo tag -l) -join ' ') -eq $tags)
        Check "...its version files too" ((Read-Text (Join-Path $repo 'rdil_version.txt')).Trim() -eq $version -and
            -not (Read-Text (Join-Path $repo 'crates\rdil\src\lib.rs')).Contains('9.8.7.6'))
        Check "...the installed copy's say 9.8.7.6" ((Read-Text "$inst\9.8.7.6\rust\rdil_version.txt").Trim() -eq '9.8.7.6' -and
            (Read-Text "$inst\9.8.7.6\rust\crates\rdil\src\lib.rs").Contains('VERSION_STRING: &str = "9.8.7.6";'))
        if (((git -C $repo status --porcelain) -join "`n") -ne $before) { Write-Host 'note   : files of the checkout changed during the installs (someone at work in it?)' }
        $r = Rdil --install $ghv
        Check '--install again: there already' ($r.Code -eq 0 -and $r.Said -match 'is installed already') $r.Said
        $left = @(Get-ChildItem ([IO.Path]::GetTempPath()) -Directory -Filter 'rdil-install-*')
        Check 'no temporary folder left' (-not $left) "$left"

    }
    if ($Part -in 'all', 'apps') {
        # --- the apps build ------------------------------------------------------------------------------
        # One at a time: cargo locks the target folder they share.
        foreach ($a in 'clitplain', 'Clit-Notes', 'clithabits', 'clitown') {
            $slug = ($a -replace '-', '').ToLowerInvariant()
            $out = Join-Path $repo "out\$a-win64"
            if (Test-Path $out) { Remove-Item -LiteralPath $out -Recurse -Force }
            $o = Join-Path $work "build-$slug.txt"
            $p = Start-Process -FilePath powershell.exe -PassThru -WindowStyle Hidden -RedirectStandardOutput $o -RedirectStandardError "$o.err" `
                -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$work\$a\build.ps1`" -Platform windows -LocalRdil"
            [void]$p.Handle   # so ExitCode is there afterwards
            $p.WaitForExit()
            Check "$a builds for Windows through its build.ps1" ($p.ExitCode -eq 0 -and (Test-Path "$out\$slug.exe")) (
                (Read-Text $o) + (Read-Text "$o.err"))
        }
    }
} finally {
    Pop-Location
    foreach ($n in $names) { Remove-Item "Env:$n" -ErrorAction SilentlyContinue }
    foreach ($n in $saved.Keys) { Set-Item "Env:$n" $saved[$n] }
    if (Test-Path $away) { Remove-Item $away -Recurse -Force }
}
Write-Host "$script:passed passed, $script:failed failed"
exit ([int]($script:failed -gt 0))
