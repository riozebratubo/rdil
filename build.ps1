<#
.SYNOPSIS
    Builds an rdil app: an APK (the default), or a Windows exe folder. DIL's build.ps1, with its
    switches, its defaults and its output folders (DECISIONS D70, D76); Linux and macOS are
    build.sh's.

.DESCRIPTION
    An app is a folder with a Cargo.toml, its .dil files and its platforms' manifests:
    -Project (or the first argument) is the app's folder, relative to the current folder or full;
    nothing is looked up by name, and there is no default. A release build unless -Debug.

    Which rdil it builds against (RDIL_VERSIONS.md): a member of this repository's workspace builds
    against this working tree. An app elsewhere names rdil's crates by version (rdil = "1")
    and picks the version in its Manifest.json ("rdil": "1.0", a selector, or "local");
    tools\rdil-install resolves it, installs it under RDIL_HOME when it is not yet, and writes
    the cargo config that patches the crates to that tree. -LocalRdil (or RDIL_LOCAL=1)
    builds against this working tree whatever the manifest says.

    -Platform android   tools\android\build-android.ps1: cargo with the NDK's clang and the
                        standard library built again small, aapt2, zipalign, apksigner; no
                        Gradle. -> out\<app>.apk (-Debug: out\<app>-debug.apk, debuggable,
                        and out\<app>-debug-symbols\). -Armv7 adds an armeabi-v7a lane
                        (an app's AndroidManifest.json lists the ABIs it always ships,
                        "abis": ["arm64-v8a", "armeabi-v7a"]; -Abi replaces them),
                        -Aab the App Bundle Play takes. The key is keys\debug.keystore
                        (kept out of the repository: the build says what to put there
                        when it is missing) unless RDIL_KEYSTORE (with RDIL_KEY_ALIAS, RDIL_STORE_PASS,
                        RDIL_KEY_PASS) names a release one.
    -Platform windows   cargo; the app's build script writes the manifest, the version
                        resource and the link arguments. -> out\<app>-win64\<id>.exe, with
                        what the app's modules ship beside it (pdfium.dll, FFmpeg's DLLs,
                        OCR models); -Debug: out\<app>-win64-debug\ with the PDB and the
                        .dilmap files in dilmap\. -Zip zips the folder, -SignCert signs the
                        exe and DLLs with signtool.

    -Variant <name>     AndroidManifest.<name>.xml / WindowsManifest.<name>.json, or the plain
                        one with the identity suffixed; the build script and the app's code
                        get it as RDIL_APP_VARIANT. Out as out\<app>-<name>.apk or
                        out\<app>-<name>-win64\. -Variant all builds every variant the
                        Cargo.toml lists ([package.metadata.rdil] variants) and prints a table.

    DIL's -Compiler and -Stl are taken and ignored: rustc and Rust's own standard library are
    what rdil builds with.

.EXAMPLE
    .\build.ps1 samples\blank -Install
    .\build.ps1 samples\blank -Armv7 -Install -Serial emulator-5554
    .\build.ps1 samples\blank -Debug -Install
    .\build.ps1 samples\blank -Aab
    .\build.ps1 samples\multiwin -Platform windows
    .\build.ps1 samples\blank -Platform windows -Gl -HybridCrt -Zip
    .\build.ps1 -Project D:\work\my-rdil-app -Platform windows -LocalRdil
    .\build.ps1 -Project D:\work\themed -Variant all -Platform windows
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    # the app: its folder, relative to the current folder or full (also the first argument)
    [Parameter(Position = 0)]
    [string] $Project = '',
    [ValidateSet('android', 'windows')] [string] $Platform = 'android',
    [switch] $Clean,
    # cargo features of the app's, as well as the switches' below
    [string[]] $Features = @(),
    # ACCESSIBILITY: TalkBack's bridge, UI Automation for Narrator
    [switch] $Accessibility,
    # where the APK or the exe folder goes, relative to the repository; out\ unless said
    [string] $OutDir = '',
    # AndroidManifest.<variant>.xml / WindowsManifest.<variant>.json, or the plain one with the
    # identity suffixed; 'all': every variant the Cargo.toml lists
    [string] $Variant = '',
    # this working tree's rdil, whatever the app's Manifest.json names (RDIL_LOCAL=1 too)
    [switch] $LocalRdil,

    # ---- Android ----
    [ValidateSet('arm64-v8a', 'armeabi-v7a', 'x86_64')] [string] $Abi = 'arm64-v8a',
    [int] $MinSdk = 24,
    [switch] $Install,
    # as `adb devices` prints it; ANDROID_SERIAL unless said
    [string] $Serial = $env:ANDROID_SERIAL,
    [switch] $Aab,
    [switch] $Armv7,
    # the API level targeted; 0 is the app's target_sdk, else the newest installed
    [int] $TargetSdk = 0,
    # DIL's C++ standard library choice: ignored (Rust's own is linked)
    [string] $Stl = '',

    # ---- Windows ----
    # OPENGL_FALLBACK: the OpenGL renderer beside Direct3D 11 (-OpenGL is DIL's name)
    [Alias('OpenGL')] [switch] $Gl,
    # HYBRID_CRT: a static vcruntime, the UCRT from the system
    [switch] $HybridCrt,
    # start the exe when it is built
    [switch] $Run,
    # sign the exe (and the DLLs beside it) with signtool and this .pfx, and its password
    [string] $SignCert = '',
    [string] $SignPassword = '',
    # also zip the exe folder (out\<app>-win64.zip)
    [switch] $Zip,
    # DIL's C++ compiler choice: ignored (rustc and MSVC's linker)
    [string] $Compiler = '',
    # the rdil checkout that builds the app, when it is not this one: its own build.ps1 takes the
    # build over. Without it: RDIL_ROOT, the app's rdil-root.txt, else this checkout
    # (RDIL_VERSIONS.md, "Which rdil checkout builds an app").
    [string] $RdilRoot = ''
)

# Which rdil checkout builds the app (RDIL_VERSIONS.md, "Which rdil checkout builds an app"):
# -RdilRoot, RDIL_ROOT, the app's rdil-root.txt, else this one. Another checkout's own build.ps1
# takes the build over, so its scripts and its crates go together.
. (Join-Path $PSScriptRoot 'tools\rdil-root.ps1')
$rdilRootFound = Resolve-RdilRoot $RdilRoot $Project $PSScriptRoot
if ($rdilRootFound -ne (Get-RdilFullPath $PSScriptRoot)) { exit (Invoke-RdilAt $rdilRootFound 'build.ps1' $PSBoundParameters) }


$ErrorActionPreference = 'Stop'
# -Debug is CmdletBinding's common parameter; here it is the build mode, and Write-Debug's
# prompts are not wanted.
$DebugBuild = $PSBoundParameters.ContainsKey('Debug') -and [bool]$PSBoundParameters['Debug']
$DebugPreference = 'SilentlyContinue'
# a debug build answers the live inspector (rdil_ui::inspect; DIL's DIL_INSPECT): rdilc's glue
# reads this. Set either way, so a release build after a debug one in the same shell has none.
$env:RDIL_INSPECT = if ($DebugBuild) { '1' } else { '' }

$here = $PSScriptRoot
. (Join-Path $here 'tools\rdil-install\use.ps1')
. (Join-Path $here 'tools\cargo-steps.ps1')
if ($Compiler) { Write-Host "-Compiler $Compiler is DIL's: rdil builds with rustc whatever it says (ignored)" }
if ($Stl) { Write-Host "-Stl $Stl is DIL's: rdil links Rust's own standard library (ignored)" }
if (-not $Project) { throw 'name the app: -Project <folder> (or the first argument), relative to the current folder or full -- samples\blank, ..\myapp' }
$dir = (Resolve-Path $Project).Path
if (-not (Test-Path (Join-Path $dir 'Cargo.toml'))) { throw "no Cargo.toml in $dir" }

# Options of the other platform's do nothing here: said, rather than left to be wondered about.
$notHere = if ($Platform -eq 'windows') { 'Abi', 'MinSdk', 'Install', 'Serial', 'Aab', 'Armv7', 'TargetSdk' }
           else { 'Gl', 'HybridCrt', 'Run', 'SignCert', 'SignPassword', 'Zip' }
foreach ($n in $notHere) {
    if ($PSBoundParameters.ContainsKey($n) -and "$($PSBoundParameters[$n])" -notin '', 'False') {
        Write-Warning "-$n does nothing for -Platform $Platform"
    }
}
# What -SignCert needs, before anything is compiled.
if ($SignCert -and $Platform -eq 'windows') {
    if (-not (Test-Path -LiteralPath $SignCert)) { throw "-SignCert names no file: $SignCert" }
    $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Sort-Object FullName | Select-Object -Last 1
    if (-not $signtool) { throw 'signtool.exe not found: install a Windows SDK (.\install-deps-windows.ps1)' }
}

# -Variant all: each variant the Cargo.toml lists, exactly as -Variant <name> builds it, then a
# table of what came out.
if ($Variant -eq 'all') {
    $variants = @(Invoke-RdilInstall variants $dir)
    Write-Host "variants    $($variants -join ', ')"
    Write-Host ''
    $allOut = if ($OutDir) { [IO.Path]::GetFullPath((Join-Path $here $OutDir)) } else { Join-Path $here 'out' }
    # (out\<app>... is named after the app's folder, as DIL's build.ps1 names it)
    $pkgName = Split-Path $dir -Leaf
    # (<name>\app, an app beside its core: named <name>)
    if ($pkgName -eq 'app') { $pkgName = Split-Path (Split-Path $dir -Parent) -Leaf }
    $results = @()
    foreach ($v in $variants) {
        Write-Host "=== $pkgName -Variant $v ==="
        $one = @{} + $PSBoundParameters
        $one['Variant'] = $v
        $ok = $true; $why = ''
        try {
            $global:LASTEXITCODE = 0
            & $PSCommandPath @one
            if ($LASTEXITCODE) { $ok = $false; $why = "exit $LASTEXITCODE" }
        } catch { $ok = $false; $why = "$_" }
        $sfx = if ($DebugBuild) { '-debug' } else { '' }
        $made = if ($Platform -eq 'windows') { Join-Path $allOut "$pkgName-$v-win64$sfx" } else { Join-Path $allOut "$pkgName-$v$sfx.apk" }
        $results += [pscustomobject]@{ Variant = $v; Result = $(if ($ok) { 'ok' } else { "FAILED $why" }); Output = $(if ($ok) { $made } else { '' }) }
        Write-Host ''
    }
    $results | Format-Table -AutoSize | Out-String -Width 400 | Write-Host
    if (@($results | Where-Object { $_.Result -ne 'ok' }).Count) { exit 1 }
    exit 0
}

# Which rdil: this working tree, or an installed version (installed now when it is not).
$use = Get-RdilUse -App $dir -Local:$LocalRdil
$pkg = $use.Package
if ($Accessibility) { $Features += 'accessibility' }

# What every cargo below is given: the tree's toolchain, the variant, and for an app outside the
# workspace its manifest and the patches.
$saved = @{ RUSTUP_TOOLCHAIN = $env:RUSTUP_TOOLCHAIN; RDIL_APP_VARIANT = $env:RDIL_APP_VARIANT; RDIL_APP_MANIFEST = $env:RDIL_APP_MANIFEST; RDIL_CARGO_CONFIG = $env:RDIL_CARGO_CONFIG; RDIL_TARGET_DIR = $env:RDIL_TARGET_DIR; RUSTFLAGS = $env:RUSTFLAGS; RDIL_CLANG_CL = $env:RDIL_CLANG_CL }
function Restore-Env { foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) } }
if ($use.Toolchain) { $env:RUSTUP_TOOLCHAIN = $use.Toolchain }
$env:RDIL_APP_VARIANT = $Variant
if (-not $use.Member) {
    $env:RDIL_APP_MANIFEST = $use.Manifest
    $env:RDIL_CARGO_CONFIG = $use.Config
}

if ($Platform -eq 'android') {
    try {
        if ($use.Target -ne (Join-Path $here 'target') -and -not $env:RDIL_TARGET_DIR) { $env:RDIL_TARGET_DIR = Join-Path $use.Target 'android' }
        & (Join-Path $here 'tools\android\build-android.ps1') -ProjectDir $dir -CargoPackage $pkg -Abi $(if ($PSBoundParameters.ContainsKey('Abi')) { $Abi } else { '' }) -MinSdk $MinSdk `
            -Clean:$Clean -Install:$Install -Serial $Serial -Variant $Variant -OutDir $OutDir -Aab:$Aab -Armv7:$Armv7 `
            -TargetSdk $TargetSdk -Features $Features -DebugBuild:$DebugBuild
    } finally { Restore-Env }
    return
}

# ---------------------------------------------------------------------------
# Windows
# ---------------------------------------------------------------------------
if ($Gl) { $Features += 'rdil/opengl_fallback' }
if ($HybridCrt) { $Features += 'hybrid_crt' }
$cargo = @('build') + (Get-RdilCargoArgs $use) + @('--message-format', 'json-render-diagnostics')
if (-not $DebugBuild) { $cargo += '--release' }
if ($Features.Count -gt 0) { $cargo += @('--features', ($Features -join ',')) }

# HYBRID_CRT links the C runtime statically (its build script then swaps the UCRT for
# the system's): a flag for every crate, so a target folder of its own keeps the plain
# builds from being made again
$base = $use.Target
$target = $base
$extra = @($saved.RUSTFLAGS)
$under = ''
if ($HybridCrt) {
    $target = Join-Path $base 'hybrid'
    $extra += '-C target-feature=+crt-static'
}
if (-not $DebugBuild) {
    # the standard library built again, small, and no messages for a panic that aborts
    # (DECISIONS D5, as tools\android\sdk.ps1 has it): a target folder of its own again
    $target = if ($HybridCrt) { Join-Path $base 'small-hybrid' } else { Join-Path $base 'small' }
    $triple = 'x86_64-pc-windows-msvc'
    $under = "$triple\"
    $cargo += @('--target', $triple, '-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size')
    $extra += '-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none'
    # the vendored C (SQLite, HarfBuzz, the audio codecs) by Visual Studio's clang-cl at -Oz when
    # it is installed, as DIL's: a little smaller than MSVC's (DECISIONS D93). RDIL_CLANG_CL set
    # beforehand wins: another clang-cl.exe, or 'off' for MSVC.
    if (-not $env:RDIL_CLANG_CL) {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        if (Test-Path $vswhere) {
            $env:RDIL_CLANG_CL = & $vswhere -latest -products * -find 'VC\Tools\Llvm\x64\bin\clang-cl.exe' | Select-Object -First 1
        }
    }
    $byClang = $env:RDIL_CLANG_CL -and (Test-Path $env:RDIL_CLANG_CL -PathType Leaf)
    Write-Host "vendored C  $(if ($byClang) { $env:RDIL_CLANG_CL } else { 'MSVC (Visual Studio''s Clang tools are not installed, or RDIL_CLANG_CL is off)' })"
}
$cargo += @('--target-dir', $target)
$env:RUSTFLAGS = ($extra | Where-Object { $_ }) -join ' '

$json = @()
Push-Location $use.Tree
try {
    # cargo writes its progress to stderr, which Windows PowerShell's 'Stop' would end on
    $ErrorActionPreference = 'Continue'
    if ($Clean) {
        $cleanArgs = @('clean', '-p', $pkg, '--target-dir', $target)
        if (-not $use.Member) { $cleanArgs += @('--manifest-path', $use.Manifest, '--config', $use.Config) }
        & cargo @cleanArgs 2>$null
    }
    # RDIL_STEPS=1 (buildall): a "[n/N]" line per unit, tools\cargo-steps.ps1
    $steps = New-RdilSteps $cargo
    $json = & cargo @cargo 2>&1 | ForEach-Object {
        if ($_ -is [System.Management.Automation.ErrorRecord]) { if (-not (Test-RdilPatchNoise "$_")) { Write-Host "$_" } }
        elseif ("$_".StartsWith('{')) { Write-RdilStep $steps "$_"; "$_" }
        else { Write-Host "$_" }
    }
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code) { throw "cargo build -p $pkg failed" }
} finally {
    Pop-Location
    Restore-Env
}

# What cargo built: the exe, the app's build-script folder (the exe's id, the .dilmap files) and
# every build script's rdil_ship.txt (what goes beside the exe).
$exe = $null; $appOut = $null; $ship = [ordered]@{}
foreach ($line in $json) {
    if ($line -notmatch '"reason":"(compiler-artifact|build-script-executed)"') { continue }
    $m = $line | ConvertFrom-Json
    $mine = $m.package_id -match "[/\\#]$([regex]::Escape($pkg))(#|@|$)"
    if ($m.reason -eq 'build-script-executed') {
        if ($mine) { $appOut = $m.out_dir }
        $list = Join-Path $m.out_dir 'rdil_ship.txt'
        if (Test-Path -LiteralPath $list) {
            foreach ($l in (Get-Content -LiteralPath $list -Encoding UTF8)) {
                $p = "$l" -split "`t", 2
                if ($p.Count -eq 2 -and $p[0]) { $ship[$p[0]] = $p[1] }
            }
        }
    } elseif ($mine -and $m.target.kind -contains 'bin' -and $m.executable) {
        if (-not $exe -or $m.target.name -eq $pkg) { $exe = $m.executable }
    }
}
if (-not $exe -or -not (Test-Path $exe)) { throw "cargo built no program for $pkg" }
$id = $pkg
if ($appOut -and (Test-Path (Join-Path $appOut 'rdil_windows_id.txt'))) { $id = (Get-Content (Join-Path $appOut 'rdil_windows_id.txt') -Raw).Trim() }

# out\<app>-win64 is named after the app's folder, as DIL's (the exe after its id)
$appBase = Split-Path $dir -Leaf
# (<name>\app, an app beside its core: named <name>)
if ($appBase -eq 'app') { $appBase = Split-Path (Split-Path $dir -Parent) -Leaf }
$appFull = if ($Variant) { "$appBase-$Variant" } else { $appBase }
$modeSuffix = if ($DebugBuild) { '-debug' } else { '' }
$out = if ($OutDir) { [IO.Path]::GetFullPath((Join-Path $here $OutDir)) } else { Join-Path $here 'out' }
$folder = Join-Path $out "$appFull-win64$modeSuffix"
$zipPath = Join-Path $out "$appFull-win64$modeSuffix.zip"
if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
New-Item -ItemType Directory -Force $folder | Out-Null
$to = Join-Path $folder "$id.exe"
Copy-Item $exe $to -Force
if ($DebugBuild) {
    # the PDB beside the exe (cargo names it after the crate), the .dilmap sidecars in dilmap\
    $pdb = [IO.Path]::ChangeExtension($exe, '.pdb')
    if (-not (Test-Path $pdb)) { $pdb = Join-Path (Split-Path $exe) (($pkg -replace '-', '_') + '.pdb') }
    if (Test-Path $pdb) { Copy-Item $pdb (Join-Path $folder "$id.pdb") -Force }
    if ($appOut) {
        $maps = @(Get-ChildItem -Path $appOut -Filter '*.dilmap' -Recurse -ErrorAction SilentlyContinue)
        if ($maps.Count) {
            $mapDir = Join-Path $folder 'dilmap'
            New-Item -ItemType Directory -Force $mapDir | Out-Null
            foreach ($mp in $maps) { Copy-Item $mp.FullName $mapDir -Force }
        }
    }
}
$besides = @()
foreach ($name in $ship.Keys) {
    $src = $ship[$name]
    $dest = Join-Path $folder ($name -replace '/', '\')
    $destDir = Split-Path $dest -Parent
    if (-not (Test-Path $destDir)) { New-Item -ItemType Directory -Force $destDir | Out-Null }
    if (Test-Path -LiteralPath $src -PathType Container) {
        # a folder the app ships (DIL's dil_ship)
        New-Item -ItemType Directory -Force $dest | Out-Null
        Copy-Item (Join-Path $src '*') $dest -Recurse -Force
    } elseif (Test-Path -LiteralPath $src) {
        Copy-Item -LiteralPath $src $dest -Force
        $besides += $name
    } else { throw "rdil_ship.txt: there is nothing at $src (for $name)" }
}

if ($SignCert) {
    $signArgs = @('sign', '/f', $SignCert, '/fd', 'SHA256', '/tr', 'http://timestamp.digicert.com', '/td', 'SHA256')
    if ($SignPassword) { $signArgs += @('/p', $SignPassword) }
    foreach ($f in (@("$id.exe") + @($besides | Where-Object { $_ -match '\.(exe|dll)$' }))) {
        & $signtool.FullName @signArgs (Join-Path $folder $f)
        if ($LASTEXITCODE) { throw "signtool failed on $f" }
    }
}
if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
if ($Zip) { Compress-Archive -Path (Join-Path $folder '*') -DestinationPath $zipPath -CompressionLevel Optimal }

Write-Host ''
Write-Host ('{0,-28} {1,12:N0} bytes' -f "$id.exe", (Get-Item $to).Length)
foreach ($b in $besides) { Write-Host ('{0,-28} {1,12:N0} bytes' -f $b, (Get-Item (Join-Path $folder $b)).Length) }
if ($Zip) { Write-Host ('{0,-28} {1,12:N0} bytes' -f (Split-Path $zipPath -Leaf), (Get-Item $zipPath).Length) }
Write-Host ''
Write-Host "-> $folder"
if ($Run) { Start-Process $to }
