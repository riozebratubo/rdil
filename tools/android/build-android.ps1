<#
.SYNOPSIS
    Builds an rdil app's APK without Gradle (DIL's build.ps1, its Android half). Called by
    build.ps1, whose parameters these are; not meant to be run by itself.

.DESCRIPTION
    cargo -> llvm-strip -> aapt2 link -> inject lib/<abi>/libmain.so -> zipalign -> apksigner.

    The app's own build script (rdilc::build::app and android_app) has written what goes in
    beside the code, under its OUT_DIR: dil_assets.txt (pictures and fonts), and
    dil_android\ (the version, the target SDK, the Java of the APK's own classes.dex, the
    manifest fragments).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $ProjectDir,
    # the cargo package (the manifest's is another thing, and PowerShell's names ignore case)
    [Parameter(Mandatory)] [string] $CargoPackage,
    # '': the app's AndroidManifest.json "abis", else arm64-v8a
    [string] $Abi = '',
    [int] $MinSdk = 24,
    [switch] $Clean,
    [switch] $Install,
    [string] $Variant = '',
    [string] $Serial = '',
    [string] $OutDir = '',
    [switch] $Aab,
    [switch] $Armv7,
    [int] $TargetSdk = 0,
    [string[]] $Features = @(),
    [switch] $DebugBuild,
    # the example (cdylib) target to build: an app's is `main`
    [string] $Target = 'main'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$modeSuffix = if ($DebugBuild) { '-debug' } else { '' }

# ---------------------------------------------------------------------------
# The SDK, the NDK, the build-tools, a JDK
# ---------------------------------------------------------------------------
. (Join-Path $PSScriptRoot 'sdk.ps1')
$t = Find-AndroidTools
$aapt2 = $t.Aapt2; $zipalign = $t.ZipAlign; $apksigner = $t.ApkSigner; $strip = $t.Strip
$androidJar = $t.AndroidJar; $javac = $t.Javac; $d8 = $t.D8
$sdk = $t.Sdk
$newestSdk = $t.PlatformLevel
# (names ignore case: the parameter is kept before the variable is assigned)
$targetSdkAsked = $TargetSdk
$targetSdk = $newestSdk

# A pinned target (-TargetSdk, or the app's target_sdk): aapt2 links against that
# platform's jar when it is installed, else against the newest one, which still knows every
# attribute the pinned level does.
function Set-TargetSdk([int] $level, [string] $from) {
    if ($level -lt $MinSdk) { throw "$from asks for target SDK $level, below minSdk $MinSdk" }
    if ($level -gt $newestSdk) { throw "$from asks for target SDK $level; the newest platform installed is android-$newestSdk (sdkmanager `"platforms;android-$level`")" }
    $script:targetSdk = $level
    $pinned = Join-Path $sdk "platforms\android-$level\android.jar"
    if (Test-Path $pinned) { $script:androidJar = $pinned }
}
if ($targetSdkAsked -gt 0) { Set-TargetSdk $targetSdkAsked '-TargetSdk' }

Write-Host "SDK         $sdk"
Write-Host "NDK         $(Split-Path $t.Ndk -Leaf)"
Write-Host "build-tools $(Split-Path $t.BuildTools -Leaf)"
Write-Host "platform    android-$targetSdk   minSdk $MinSdk"
Write-Host "ime bridge  $(if ($javac) { "javac $javac" } else { 'off: no JDK found (set JAVA_HOME)' })"
Write-Host ''

# ---------------------------------------------------------------------------
# What signing, -Aab and -Install need, before anything is compiled
# ---------------------------------------------------------------------------
# keys\ is not in the repository: each machine has its own copy. A build that made a new key
# whenever the file was missing would sign with another key than the one the apps on your phone
# were installed with, and Android refuses such an update.
$debugKey = Join-Path $root 'keys\debug.keystore'
if ($env:RDIL_KEYSTORE) {
    if (-not (Test-Path $env:RDIL_KEYSTORE)) { throw "RDIL_KEYSTORE names no file: $env:RDIL_KEYSTORE" }
    if (-not $env:RDIL_KEY_ALIAS -or -not $env:RDIL_STORE_PASS) { throw 'RDIL_KEYSTORE needs RDIL_KEY_ALIAS and RDIL_STORE_PASS (and RDIL_KEY_PASS when it differs)' }
} elseif (-not (Test-Path $debugKey) -and $env:RDIL_MAKE_DEBUG_KEY -ne '1') {
    throw @"
no signing key: $debugKey is missing.

Android builds sign the APK with a keystore that is kept out of the repository. Put this
file in place:

    $debugKey
        a Java keystore (JKS or PKCS12) holding one key:
        alias "androiddebugkey", store password "android", key password "android"

Use the copy you already sign with if you have one (apps installed with another key cannot
be updated by this build). To make a new one:

    keytool -genkeypair -keystore "$debugKey" -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"

or set RDIL_MAKE_DEBUG_KEY=1 and the build makes it. To sign with a release key instead, set
RDIL_KEYSTORE, RDIL_KEY_ALIAS, RDIL_STORE_PASS (and RDIL_KEY_PASS).
"@
}
if ($Aab) {
    $bundletool = $env:BUNDLETOOL_JAR
    if (-not $bundletool -or -not (Test-Path $bundletool)) {
        throw '-Aab needs bundletool: download bundletool-all-<version>.jar from https://github.com/google/bundletool/releases and set BUNDLETOOL_JAR to its path.'
    }
    if (-not $javac) { throw '-Aab needs a JDK (java and jarsigner): set JAVA_HOME' }
}
if ($Install) { $dev = @(Select-Device $t.Adb $Serial) }

# ---------------------------------------------------------------------------
# The app: its name, its manifest
# ---------------------------------------------------------------------------
# A variant with no AndroidManifest.<variant>.xml of its own builds from the plain one, its
# package and label suffixed with the variant.
$manifestLeaf = if ($Variant) { "AndroidManifest.$Variant.xml" } else { 'AndroidManifest.xml' }
$variantFallback = $false
if ($Variant -and -not (Test-Path (Join-Path $ProjectDir $manifestLeaf))) {
    $manifestLeaf = 'AndroidManifest.xml'
    $variantFallback = $true
}
$manifest = Join-Path $ProjectDir $manifestLeaf
if (-not (Test-Path $manifest)) { throw "$ProjectDir has no $manifestLeaf" }
# out\<app>.apk names the app as DIL's build.ps1 does: its folder's name
$appBase = Split-Path $ProjectDir -Leaf
# (<name>\app, an app beside its core: named <name>)
if ($appBase -eq 'app') { $appBase = Split-Path (Split-Path $ProjectDir -Parent) -Leaf }
$appFull = if ($Variant) { "$appBase-$Variant" } else { $appBase }
$mx      = [xml](Get-Content $manifest -Raw -Encoding UTF8)
$andns   = 'http://schemas.android.com/apk/res/android'
$package = $mx.manifest.GetAttribute('package')
if (-not $package) { throw "$manifest declares no package" }
$label   = $mx.manifest.application.GetAttribute('label', $andns)
$changed = $false
# AndroidManifest[.<variant>].json, Android's optional platform manifest: its keys over
# Manifest.json's (the central manifest every platform reads first), and "abis", the ABIs
# this app ships. rdilc's build script checks the file's other keys (rdilc::build_android).
$centralName = ''
$manifestAbis = @()
$central = Join-Path $ProjectDir 'Manifest.json'
if (Test-Path -LiteralPath $central) {
    $centralName = [string](Get-Content -LiteralPath $central -Raw -Encoding UTF8 | ConvertFrom-Json).name
}
$androidLeaf = if ($Variant) { "AndroidManifest.$Variant.json" } else { 'AndroidManifest.json' }
if ($Variant -and -not (Test-Path -LiteralPath (Join-Path $ProjectDir $androidLeaf))) { $androidLeaf = 'AndroidManifest.json' }
$androidPath = Join-Path $ProjectDir $androidLeaf
if (Test-Path -LiteralPath $androidPath) {
    $own = Get-Content -LiteralPath $androidPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($own -isnot [System.Management.Automation.PSCustomObject]) { throw "${androidLeaf}: not a JSON object" }
    if ($own.PSObject.Properties['name'] -and $own.name) { $centralName = [string]$own.name }
    if ($own.PSObject.Properties['abis']) {
        $known = 'arm64-v8a', 'armeabi-v7a', 'x86_64'
        $manifestAbis = @($own.abis)
        $bad = @($manifestAbis | Where-Object { $_ -isnot [string] -or $_ -cnotin $known })
        if ($own.abis -isnot [array] -or $manifestAbis.Count -lt 1 -or $bad.Count -gt 0 -or
            @($manifestAbis | Select-Object -Unique).Count -ne $manifestAbis.Count) {
            throw "${androidLeaf}: abis is a list of one or more of $($known -join ', '), each once; the first is the main lane"
        }
    }
}
if (-not $label -and $centralName) {
    # the manifest's android:label, else the name those two give, else the app's own
    $label = $centralName
    # aapt2 takes a value starting with @ or ? as a resource reference: a name is text
    $text = if ($label -match '^[@?]') { '\' + $label } else { $label }
    [void]$mx.manifest.application.SetAttribute('label', $andns, $text)
    $changed = $true
}
# The lanes: -Abi's, else the manifest's "abis", else arm64-v8a; -Armv7 adds armeabi-v7a to
# any of them. The first is the main lane.
$abis = @($(if ($Abi) { $Abi } else { 'arm64-v8a' }))
if ($manifestAbis.Count -gt 0) {
    if ($Abi) {
        Write-Host "note: -Abi $Abi replaces ${androidLeaf}'s abis ($($manifestAbis -join ' '))"
    } else {
        $abis = $manifestAbis
    }
}
if ($Armv7 -and $abis -notcontains 'armeabi-v7a') { $abis += 'armeabi-v7a' }
$Abi = $abis[0]
Write-Host "abi         $($abis -join ' ')"
if (-not $label) { $label = $appFull }
$renameArgs = @()
if ($variantFallback) {
    $segment = $Variant -replace '[^A-Za-z0-9_]', '_'
    if ($segment -match '^[0-9]') { $segment = "v$segment" }
    $package = "$package.$segment"
    $renameArgs = @('--rename-manifest-package', $package)
    if (-not $label.StartsWith('@')) {
        $label = "$label ($Variant)"
        [void]$mx.manifest.application.SetAttribute('label', $andns, $label)
        $changed = $true
    }
}

$work = Join-Path $root "target\apk\$Abi-$appFull$modeSuffix"
$out  = if ($OutDir) { [IO.Path]::GetFullPath((Join-Path $root $OutDir)) } else { Join-Path $root 'out' }
if ($Clean -and (Test-Path $work)) { Remove-Item $work -Recurse -Force }
New-Item -ItemType Directory -Force -Path $out, $work | Out-Null
Write-Host "app         $appFull   $package   `"$label`""
if ($DebugBuild) { Write-Host 'mode        debug (dev profile, debuggable)' }
Write-Host "project     $ProjectDir"
Write-Host ''
if ($changed) {
    $manifest = Join-Path $work 'AndroidManifest.variant.xml'
    $mx.Save($manifest)
}

# ---------------------------------------------------------------------------
# 1. Compile and strip, a lane an ABI. Only libmain.so comes from a second lane: the
#    manifest, the dex and the assets are the first's.
# ---------------------------------------------------------------------------
$lanes = @()
foreach ($a in $abis) {
    $lane = Build-RustAndroid -Tools $t -Root $root -CargoPackage $CargoPackage -Abi $a -MinSdk $MinSdk -Features $Features -DebugBuild:$DebugBuild -Clean:$Clean -Target $Target
    $dir = Join-Path $work $a
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    # (the next app's build writes the same libmain.so: kept symbolised here for ndk-stack)
    $so = Join-Path $dir 'libmain.so'
    Copy-Item $lane.Library $so -Force
    $stripped = Join-Path $dir 'libmain.stripped.so'
    & $strip --strip-all -o $stripped $so
    if ($LASTEXITCODE) { throw "strip failed ($a)" }
    # The prebuilt shared libraries a crate asked to ship beside it (rdil-pdfium's
    # libpdfium.so: DIL's gen/dil_shared_libs.txt), from rdil_shared_libs/ in the profile
    # folder -- the library's own, or its parent's for an example's -- and only those the
    # library names, as the folder is shared by every app built there.
    $extra = @()
    foreach ($up in @((Split-Path $lane.Library), (Split-Path (Split-Path $lane.Library)))) {
        $shared = Join-Path $up 'rdil_shared_libs'
        if (Test-Path $shared) {
            # (Latin-1, a character a byte; by number, as Windows PowerShell has no Encoding.Latin1)
            $needs = [System.Text.Encoding]::GetEncoding(28591).GetString([System.IO.File]::ReadAllBytes($lane.Library))
            $extra = @(Get-ChildItem $shared -Filter '*.so' | Where-Object { $needs.Contains($_.Name + [char]0) } | ForEach-Object { $_.FullName })
            break
        }
    }
    $lanes += @{ Abi = $a; So = $stripped; Unstripped = $so; OutDir = $lane.OutDir; Extra = $extra }
}
$genDir = Join-Path $lanes[0].OutDir 'dil_android'
function Read-Lines([string] $file) {
    if (-not (Test-Path $file)) { return @() }
    @(Get-Content $file -Encoding UTF8 | Where-Object { $_.Trim() })
}

# ---------------------------------------------------------------------------
# 2. The APK's own classes.dex: classes the system instantiates from the manifest before
#    any native code runs (a ContentProvider, the result activity)
# ---------------------------------------------------------------------------
$appDex = @()
$java = @(Read-Lines (Join-Path $genDir 'java.txt'))
if ($java.Count) {
    if (-not $javac) {
        Write-Warning 'the app asks for Java in its APK (file_provider, result_activity), but no JDK was found (set JAVA_HOME): what its manifest names will not resolve'
    } else {
        $classes = Join-Path $work 'classes'; $dex = Join-Path $work 'dex'
        foreach ($d in $classes, $dex) {
            if (Test-Path $d) { Remove-Item $d -Recurse -Force }
            New-Item -ItemType Directory -Force -Path $d | Out-Null
        }
        # libraries the app's Java is written against and packs (PUSH: Firebase's jars)
        $jars = @(Read-Lines (Join-Path $genDir 'jars.txt'))
        $cp = if ($jars.Count) { @('-classpath', ($jars -join ';')) } else { @() }
        & $javac -source 8 -target 8 '-Xlint:-options' -nowarn -encoding UTF-8 -bootclasspath $androidJar @cp -d $classes @java
        if ($LASTEXITCODE) { throw 'javac (the APK''s classes) failed' }
        # long argument lists go through a file
        $d8Args = Join-Path $work 'd8-args.txt'
        # (UTF-8 without a byte order mark, which d8 reads: a path may have an accent)
        [IO.File]::WriteAllLines($d8Args, [string[]](@('--release', '--min-api', "$MinSdk", '--lib', $androidJar, '--output', $dex) + @(Get-ChildItem $classes -Recurse -Filter '*.class' | ForEach-Object { $_.FullName }) + $jars))
        & $d8 "@$d8Args"
        if ($LASTEXITCODE) { throw 'd8 (the APK''s classes) failed' }
        $appDex = @(Get-ChildItem $dex -Filter 'classes*.dex' | Sort-Object { if ($_.BaseName -eq 'classes') { 1 } else { [int]($_.BaseName -replace 'classes', '') } })
    }
}

# ---------------------------------------------------------------------------
# 3. Resources + manifest -> base APK
# ---------------------------------------------------------------------------
# What the app's features need in the manifest, merged into a copy of it; nothing is
# written back to the app's. An element already there has its children merged.
function Merge-Manifest([string] $Base, [string[]] $Fragments, [string] $Package, [bool] $HasCode, [string] $Out) {
    $toolsNs = 'http://schemas.android.com/tools'
    $doc = New-Object System.Xml.XmlDocument
    $doc.PreserveWhitespace = $false
    $doc.Load($Base)
    $man = $doc.DocumentElement
    $app = $man.SelectSingleNode('application')
    if (-not $app) { throw "$Base has no <application>" }

    function Key($e) { "$($e.LocalName)|$($e.GetAttribute('name', $andns))" }
    $have = @{}
    foreach ($e in @($man.ChildNodes) + @($app.ChildNodes)) {
        if ($e.NodeType -eq 'Element') { $have[(Key $e)] = $e }
    }
    function Clean($e) {
        # tools: attributes are Gradle's merge instructions; ${applicationId} is the package
        foreach ($a in @($e.Attributes)) {
            if ($a.NamespaceURI -eq $toolsNs -or $a.Name -eq 'xmlns:tools') { [void]$e.Attributes.Remove($a); continue }
            if ($a.Value -like '*${applicationId}*') { $a.Value = $a.Value.Replace('${applicationId}', $Package) }
        }
        foreach ($c in @($e.ChildNodes)) { if ($c.NodeType -eq 'Element') { Clean $c } }
    }
    function Merge-Children($from, $into) {
        $there = @{}
        foreach ($c in @($into.ChildNodes)) { if ($c.NodeType -eq 'Element') { $there[(Key $c)] = $c } }
        foreach ($c in @($from.ChildNodes)) {
            if ($c.NodeType -ne 'Element') { continue }
            # an intent-filter has no name: compared whole
            $k = if ($c.LocalName -eq 'intent-filter') { 'intent-filter|' + $c.InnerXml } else { Key $c }
            if ($there.ContainsKey($k)) { continue }
            $n = $doc.ImportNode($c, $true)
            Clean $n
            [void]$into.AppendChild($n)
            $there[$k] = $n
        }
    }
    function Add-All($from, $to) {
        foreach ($e in @($from)) {
            if ($e.NodeType -ne 'Element' -or $e.GetAttribute('node', $toolsNs) -eq 'remove') { continue }
            $k = Key $e
            if ($have.ContainsKey($k)) { Merge-Children $e $have[$k]; continue }
            $n = $doc.ImportNode($e, $true)
            Clean $n
            [void]$to.AppendChild($n)
            $have[$k] = $n
        }
    }
    foreach ($f in $Fragments) {
        $fd = New-Object System.Xml.XmlDocument
        $fd.Load($f)
        $r = $fd.DocumentElement
        if ($r.LocalName -eq 'manifest') {
            # a library's own AndroidManifest.xml (PUSH: Firebase's AARs): its entries
            # beside the app's, the application's into the app's
            Add-All @($r.ChildNodes | Where-Object { $_.LocalName -ne 'application' -and $_.LocalName -ne 'uses-sdk' }) $man
            $a = $r.SelectSingleNode('application'); if ($a) { Add-All $a.ChildNodes $app }
            continue
        }
        if ($r.LocalName -ne 'dil-manifest-additions') { throw "$f`: not a manifest fragment" }
        $m = $r.SelectSingleNode('manifest'); if ($m) { Add-All $m.ChildNodes $man }
        $a = $r.SelectSingleNode('application'); if ($a) { Add-All $a.ChildNodes $app }
    }
    # <application> must come after the permissions it uses, as aapt2 wants
    [void]$man.RemoveChild($app)
    [void]$man.AppendChild($app)
    if ($HasCode) { [void]$app.SetAttribute('hasCode', $andns, 'true') }
    $doc.Save($Out)
}

if ($DebugBuild) {
    # run-as, and lldb-server running as the app's user, need a debuggable app
    $dbg = New-Object System.Xml.XmlDocument
    $dbg.Load($manifest)
    [void]$dbg.DocumentElement.SelectSingleNode('application').SetAttribute('debuggable', $andns, 'true')
    $manifest = Join-Path $work 'AndroidManifest.debug.xml'
    $dbg.Save($manifest)
}
$linkManifest = $manifest
$fragments = @(Read-Lines (Join-Path $genDir 'manifest_additions.txt'))
if ($fragments.Count) {
    $linkManifest = Join-Path $work 'AndroidManifest.merged.xml'
    Merge-Manifest -Base $manifest -Fragments $fragments -Package $package -HasCode ($appDex.Count -gt 0) -Out $linkManifest
    Write-Host "manifest    merged with $($fragments.Count) fragment(s)"
}

$sdkLine = @(Read-Lines (Join-Path $genDir 'target_sdk.txt'))
if ($targetSdkAsked -le 0 -and $sdkLine.Count) { Set-TargetSdk ([int]$sdkLine[0].Trim()) '[package.metadata.rdil] target_sdk' }
Write-Host "targetSdk   $targetSdk$(if ($targetSdk -ne $newestSdk) { "   (pinned; newest installed android-$newestSdk)" })   jar $androidJar"

# The version wins over any versionName/versionCode in the manifest.
$versionArgs = @()
$versionName = $null; $versionCode = $null
$v = @(Read-Lines (Join-Path $genDir 'version.txt'))
if ($v.Count) {
    $versionName, $versionCode = $v[0] -split "`t", 2
    $versionArgs = @('--version-name', $versionName, '--version-code', $versionCode)
    Write-Host "version     $versionName ($versionCode)"
}

# An app's own res\ (the launcher icon), compiled first: aapt2 link takes compiled
# resources. A variant with its own icon names a res.<variant>\.
$resDir = if ($Variant -and (Test-Path (Join-Path $ProjectDir "res.$Variant"))) { Join-Path $ProjectDir "res.$Variant" } else { Join-Path $ProjectDir 'res' }
$resArgs = @()
if (Test-Path $resDir) {
    $compiledRes = Join-Path $work 'compiled-res.zip'
    & $aapt2 compile --dir $resDir -o $compiledRes
    if ($LASTEXITCODE) { throw 'aapt2 compile (resources) failed' }
    $resArgs = @('-R', $compiledRes)
    Write-Host "resources   $resDir"
}

$apkRaw = Join-Path $work 'raw.apk'; $apkAligned = Join-Path $work 'aligned.apk'
$apk = Join-Path $out "$appFull$modeSuffix.apk"
Remove-Item $apkRaw, $apkAligned, $apk -ErrorAction SilentlyContinue
# Library resources (PUSH: Firebase's AARs), "<package>TAB<res dir>" a line in
# aar_res.txt: compiled, linked as overlays under the app's, and their R classes
# generated and dexed -- library code reads its own strings and integers through R,
# which Gradle would have generated.
$aarRes = @(Read-Lines (Join-Path $genDir 'aar_res.txt'))
$rJavaDir = Join-Path $work 'r-java'
if ($aarRes.Count) {
    $libCompiled = Join-Path $work 'compiled-lib-res'
    New-Item -ItemType Directory -Force -Path $libCompiled | Out-Null
    $pkgs = @(); $i = 0
    foreach ($line in $aarRes) {
        $p = $line -split "`t", 2
        $flat = Join-Path $libCompiled ("lib{0:D3}.zip" -f $i); $i++
        & $aapt2 compile --dir $p[1] -o $flat
        if ($LASTEXITCODE) { throw "aapt2 compile failed for $($p[1])" }
        $resArgs += @('-R', $flat)
        $pkgs += $p[0]
    }
    if (Test-Path $rJavaDir) { Remove-Item $rJavaDir -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $rJavaDir | Out-Null
    $resArgs += @('--auto-add-overlay', '--java', $rJavaDir, '--extra-packages', (($pkgs | Select-Object -Unique) -join ':'))
    Write-Host "resources   $($aarRes.Count) librar$(if ($aarRes.Count -eq 1) { 'y' } else { 'ies' }) (AAR)"
}

& $aapt2 link -o $apkRaw -I $androidJar --manifest $linkManifest --min-sdk-version $MinSdk --target-sdk-version $targetSdk @versionArgs @renameArgs @resArgs
if ($LASTEXITCODE) { throw 'aapt2 link failed' }

# the R classes the link wrote, dexed as one more classes<N>.dex after the app's
if ($aarRes.Count) {
    if (-not $javac) { throw 'PUSH needs a JDK for the libraries'' R classes (set JAVA_HOME)' }
    $rClasses = Join-Path $work 'r-classes'; $rDex = Join-Path $work 'r-dex'
    foreach ($d in $rClasses, $rDex) {
        if (Test-Path $d) { Remove-Item $d -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $d | Out-Null
    }
    $rSources = @(Get-ChildItem $rJavaDir -Recurse -Filter 'R.java' | ForEach-Object { $_.FullName })
    & $javac -source 8 -target 8 '-Xlint:-options' -nowarn -encoding UTF-8 -d $rClasses @rSources
    if ($LASTEXITCODE) { throw 'javac (R classes) failed' }
    $rArgs = Join-Path $work 'r-d8-args.txt'
    [IO.File]::WriteAllLines($rArgs, [string[]](@('--release', '--min-api', "$MinSdk", '--lib', $androidJar, '--output', $rDex) + @(Get-ChildItem $rClasses -Recurse -Filter '*.class' | ForEach-Object { $_.FullName })))
    & $d8 "@$rArgs"
    if ($LASTEXITCODE) { throw 'd8 (R classes) failed' }
    $appDex += @(Get-ChildItem $rDex -Filter 'classes*.dex')
}

# ---------------------------------------------------------------------------
# 4. The native library, the pictures and fonts, the dex
#    (libmain.so deflated: extractNativeLibs=true in the manifest, so the smallest APK wins
#    over uncompressed-and-page-aligned)
# ---------------------------------------------------------------------------
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$assets = [ordered]@{}
foreach ($line in (Read-Lines (Join-Path $lanes[0].OutDir 'dil_assets.txt'))) {
    $path, $file = $line -split "`t", 2
    if (-not (Test-Path $file)) { throw "there is no file at $file (asset $path)" }
    $assets[$path] = $file
}
$best = [System.IO.Compression.CompressionLevel]::Optimal
$stored = [System.IO.Compression.CompressionLevel]::NoCompression
function Add-Entry($zip, [string] $file, [string] $name, $level = $best) {
    [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $file, $name, $level)
}
$apkZip = [System.IO.Compression.ZipFile]::Open($apkRaw, 'Update')
try {
    foreach ($lane in $lanes) {
        Add-Entry $apkZip $lane.So "lib/$($lane.Abi)/libmain.so"
        foreach ($x in $lane.Extra) { Add-Entry $apkZip $x "lib/$($lane.Abi)/$(Split-Path $x -Leaf)" }
    }
    foreach ($path in $assets.Keys) {
        # a font is stored, not deflated: rdil reads it straight out of the mapped APK
        Add-Entry $apkZip $assets[$path] "assets/$path" $(if ($path -match '\.(ttf|otf|ttc)$') { $stored } else { $best })
    }
    for ($i = 0; $i -lt $appDex.Count; ++$i) {
        Add-Entry $apkZip $appDex[$i].FullName $(if ($i -eq 0) { 'classes.dex' } else { "classes$($i + 1).dex" })
    }
} finally { $apkZip.Dispose() }
if ($assets.Count) { Write-Host "packed $($assets.Count) asset(s) into assets/" }
if ($appDex.Count) { Write-Host ('packed {0} dex file(s): {1:N0} bytes' -f $appDex.Count, (($appDex | Measure-Object Length -Sum).Sum)) }

# ---------------------------------------------------------------------------
# 5. Align, then sign (apksigner preserves alignment, so this order matters)
# ---------------------------------------------------------------------------
& $zipalign -f 4 $apkRaw $apkAligned
if ($LASTEXITCODE) { throw 'zipalign failed' }

$ks = $debugKey
$ksAlias = 'androiddebugkey'; $ksPass = 'android'; $keyPass = 'android'
if ($env:RDIL_KEYSTORE) {
    # a release key: RDIL_KEYSTORE, RDIL_KEY_ALIAS, RDIL_STORE_PASS, RDIL_KEY_PASS
    # (checked before the build)
    $ks = $env:RDIL_KEYSTORE
    $ksAlias = $env:RDIL_KEY_ALIAS; $ksPass = $env:RDIL_STORE_PASS
    $keyPass = if ($env:RDIL_KEY_PASS) { $env:RDIL_KEY_PASS } else { $ksPass }
}
if (-not (Test-Path $ks)) {
    # only with RDIL_MAKE_DEBUG_KEY=1: the check before the build stopped it otherwise
    $keytool = if ($javac) { Join-Path (Split-Path $javac) 'keytool.exe' } else { $null }
    if (-not $keytool -or -not (Test-Path $keytool)) { throw 'keytool not found: it ships with any JDK (set JAVA_HOME), or put a keystore at keys\debug.keystore (storepass and keypass "android", alias "androiddebugkey")' }
    Write-Host 'generating keys\debug.keystore'
    New-Item -ItemType Directory -Force (Split-Path $ks) | Out-Null
    & $keytool -genkeypair -keystore $ks -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Android Debug,O=Android,C=US'
    if ($LASTEXITCODE) { throw 'keytool failed' }
}
# The passwords go through this process's environment, never on a command line, where a log
# that echoes commands -- or anyone listing processes -- would see them.
$env:RDIL_SIGN_KS_PASS_ = $ksPass
$env:RDIL_SIGN_KEY_PASS_ = $keyPass
# v1 (JAR) signing off: it would add META-INF entries, and minSdk 24 verifies v2
& $apksigner sign --ks $ks --ks-key-alias $ksAlias --ks-pass env:RDIL_SIGN_KS_PASS_ --key-pass env:RDIL_SIGN_KEY_PASS_ --min-sdk-version $MinSdk --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled false --out $apk $apkAligned
if ($LASTEXITCODE) { throw 'apksigner failed' }

Write-Host ''
foreach ($lane in $lanes) { Write-Host ('{0,-28} {1,10:N0} bytes' -f "libmain.so ($($lane.Abi))", (Get-Item $lane.So).Length) }
Write-Host ('{0,-28} {1,10:N0} bytes' -f 'APK', (Get-Item $apk).Length)
Write-Host ''
Write-Host "-> $apk"

if ($DebugBuild) {
    # the unstripped libraries LLDB reads (paired by build id), and where the sources are
    $symDir = Join-Path $out "$appFull-debug-symbols"
    if (Test-Path $symDir) { Remove-Item $symDir -Recurse -Force }
    foreach ($lane in $lanes) {
        $d = Join-Path $symDir $lane.Abi
        New-Item -ItemType Directory -Force -Path $d | Out-Null
        Copy-Item $lane.Unstripped (Join-Path $d 'libmain.so')
    }
    @{ package = $package; project = $ProjectDir; abi = $Abi; apk = $apk } | ConvertTo-Json | Set-Content -Path (Join-Path $symDir 'debug-target.json') -Encoding UTF8
    Write-Host "-> $symDir"
}

# ---------------------------------------------------------------------------
# 6. -Aab: the App Bundle, and the native debug symbols
#    The base module is the APK's content in other places: the manifest and the resource
#    table as protobuf, dex/ for the classes, lib/ and assets/ as in the APK.
# ---------------------------------------------------------------------------
if ($Aab) {   # (bundletool and the JDK: found before the build)
    if (-not $versionCode -and -not (Select-String -Path $linkManifest -Pattern 'android:versionCode' -Quiet)) { throw '-Aab needs a version: version_name and version_code in Cargo.toml''s [package.metadata.rdil]' }
    $jdk = Split-Path $javac
    $protoApk = Join-Path $work 'proto.apk'; $baseZip = Join-Path $work 'base.zip'
    Remove-Item $protoApk, $baseZip -ErrorAction SilentlyContinue
    & $aapt2 link --proto-format -o $protoApk -I $androidJar --manifest $linkManifest --min-sdk-version $MinSdk --target-sdk-version $targetSdk @versionArgs @renameArgs @resArgs
    if ($LASTEXITCODE) { throw 'aapt2 link --proto-format failed' }
    $src = [System.IO.Compression.ZipFile]::OpenRead($protoApk)
    $dst = [System.IO.Compression.ZipFile]::Open($baseZip, 'Create')
    try {
        foreach ($e in $src.Entries) {
            $n = $dst.CreateEntry($(if ($e.FullName -eq 'AndroidManifest.xml') { 'manifest/AndroidManifest.xml' } else { $e.FullName }), $best)
            $in = $e.Open(); $outS = $n.Open()
            try { $in.CopyTo($outS) } finally { $in.Dispose(); $outS.Dispose() }
        }
        foreach ($lane in $lanes) {
            Add-Entry $dst $lane.So "lib/$($lane.Abi)/libmain.so"
            foreach ($x in $lane.Extra) { Add-Entry $dst $x "lib/$($lane.Abi)/$(Split-Path $x -Leaf)" }
        }
        foreach ($path in $assets.Keys) { Add-Entry $dst $assets[$path] "assets/$path" }
        for ($i = 0; $i -lt $appDex.Count; ++$i) { Add-Entry $dst $appDex[$i].FullName $(if ($i -eq 0) { 'dex/classes.dex' } else { "dex/classes$($i + 1).dex" }) }
    } finally { $src.Dispose(); $dst.Dispose() }
    # native libraries kept compressed (extractNativeLibs), fonts stored, ABI splits only
    $aabFile = Join-Path $out "$appFull.aab"
    & (Join-Path $jdk 'java.exe') -jar $bundletool build-bundle "--modules=$baseZip" "--output=$aabFile" "--config=$(Join-Path $PSScriptRoot 'BundleConfig.json')" --overwrite
    if ($LASTEXITCODE) { throw 'bundletool build-bundle failed' }
    & (Join-Path $jdk 'jarsigner.exe') -keystore $ks -storepass:env RDIL_SIGN_KS_PASS_ -keypass:env RDIL_SIGN_KEY_PASS_ -sigalg SHA256withRSA -digestalg SHA-256 $aabFile $ksAlias | Out-Null
    if ($LASTEXITCODE) { throw 'jarsigner failed' }
    # the unstripped libraries, <abi>/<name>.so, as Play's "native debug symbols" takes them
    $symbols = Join-Path $out "$appFull-native-debug-symbols.zip"
    Remove-Item $symbols -ErrorAction SilentlyContinue
    $sz = [System.IO.Compression.ZipFile]::Open($symbols, 'Create')
    try { foreach ($lane in $lanes) { Add-Entry $sz $lane.Unstripped "$($lane.Abi)/libmain.so" } } finally { $sz.Dispose() }
    Write-Host ('{0,-28} {1,10:N0} bytes' -f 'AAB', (Get-Item $aabFile).Length)
    Write-Host "-> $aabFile"
}

# ---------------------------------------------------------------------------
# 7. -Install
# ---------------------------------------------------------------------------
if ($Install) {
    $adb = $t.Adb   # (the device: picked before the build)
    Write-Host ''
    Write-Host "installing to $($dev[1])"
    & $adb @dev install -r $apk
    if ($LASTEXITCODE) { throw 'adb install failed' }
    if ($versionName) {
        # the installed package must report the version this build was given
        $dump = (& $adb @dev shell dumpsys package $package) -join "`n"
        $gotName = if ($dump -match 'versionName=(\S+)') { $Matches[1] } else { '' }
        $gotCode = if ($dump -match 'versionCode=(\d+)') { $Matches[1] } else { '' }
        if ($gotName -ne $versionName -or $gotCode -ne $versionCode) { throw "installed $package reports versionName=$gotName versionCode=$gotCode, expected $versionName ($versionCode)" }
        Write-Host "verified    dumpsys package: versionName=$gotName versionCode=$gotCode"
    }
    # the manifest's launcher activity
    $activity = 'android.app.NativeActivity'
    $acts = @($mx.manifest.application.activity)
    $launcher = $acts | Where-Object { $_.'intent-filter' | Where-Object { @($_.category) | Where-Object { $_.name -eq 'android.intent.category.LAUNCHER' } } } | Select-Object -First 1
    if ($launcher -and $launcher.name) { $activity = $launcher.name } elseif ($acts.Count -gt 0 -and $acts[0].name) { $activity = $acts[0].name }
    & $adb @dev shell am start -n "$package/$activity"
    if ($LASTEXITCODE) { throw 'adb am start failed' }
}
