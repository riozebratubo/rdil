# Dot-sourced by the Android scripts (build-android.ps1, rdil-test-device.ps1): where the
# SDK's tools are, and cargo run for an Android ABI.

# (Test-RdilPatchNoise, for an app built against another rdil tree: DECISIONS D76)
. (Join-Path $PSScriptRoot '..\rdil-install\use.ps1')

function Get-NewestVersion([string] $dir) {
    # A stray directory (a partial download) must not kill the [version] cast; a one-part
    # name ("27") gets a ".0" so the cast takes it.
    $best = Get-ChildItem $dir -Directory -ErrorAction SilentlyContinue | ForEach-Object {
        $v = $_.Name -replace '[^0-9.].*$', ''
        if ($v -and $v -notmatch '\.') { $v = "$v.0" }
        $parsed = $null
        if ($v -and [version]::TryParse($v, [ref]$parsed)) { [pscustomobject]@{ Version = $parsed; Path = $_.FullName } }
    } | Sort-Object Version | Select-Object -Last 1
    if (-not $best) { throw "nothing installed under $dir`: run .\install-deps-windows.ps1, which installs what is missing" }
    $best.Path
}

# javac: JAVA_HOME's, or a JDK where one usually is. $null without one.
function Find-Javac {
    $c = @()
    if ($env:JAVA_HOME) { $c += Join-Path $env:JAVA_HOME 'bin\javac.exe' }
    $c += @((Join-Path $env:LOCALAPPDATA 'Programs\Android Studio\jbr\bin\javac.exe'), 'C:\Program Files\Android\Android Studio\jbr\bin\javac.exe')
    $c += @(Get-ChildItem -ErrorAction SilentlyContinue -Path @(
        'C:\Program Files\Java\*\bin\javac.exe', 'C:\Program Files\Java\*\*\bin\javac.exe',
        'C:\Program Files\Eclipse Adoptium\*\bin\javac.exe', 'C:\Program Files\Microsoft\jdk*\bin\javac.exe') | ForEach-Object { $_.FullName })
    foreach ($p in $c) { if ($p -and (Test-Path $p)) { return $p } }
    $null
}

function Find-AndroidTools {
    $sdk = $env:ANDROID_SDK_ROOT
    if (-not $sdk) { $sdk = $env:ANDROID_HOME }
    if (-not $sdk) { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
    if (-not (Test-Path $sdk)) { throw 'Android SDK not found. Set ANDROID_SDK_ROOT, or run .\install-deps-windows.ps1 to install it.' }
    # ANDROID_NDK_HOME (or ANDROID_NDK_ROOT), else the newest in the SDK, as build_android.py has it
    $ndk = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME } else { $env:ANDROID_NDK_ROOT }
    if ($ndk -and -not (Test-Path (Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin\clang.exe'))) {
        Write-Warning "ANDROID_NDK_HOME is $ndk, which is not an NDK for Windows: using the newest one in the SDK"
        $ndk = $null
    }
    if (-not $ndk) { $ndk = Get-NewestVersion (Join-Path $sdk 'ndk') }
    $bt  = Get-NewestVersion (Join-Path $sdk 'build-tools')
    $bin = Join-Path $ndk 'toolchains\llvm\prebuilt\windows-x86_64\bin'
    # the highest numbered platform; a preview one ("android-Baklava") is named, and skipped
    $platform = Get-ChildItem (Join-Path $sdk 'platforms') -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^android-[0-9]+$' } |
        Sort-Object { [int]($_.Name -replace 'android-', '') } | Select-Object -Last 1 -ExpandProperty FullName
    if (-not $platform) { throw "no numbered android-<n> platform under $sdk\platforms: run .\install-deps-windows.ps1, which installs one" }
    $t = @{
        Sdk = $sdk; Ndk = $ndk; BuildTools = $bt
        Clang = Join-Path $bin 'clang.exe'; ClangXX = Join-Path $bin 'clang++.exe'; Ar = Join-Path $bin 'llvm-ar.exe'; Strip = Join-Path $bin 'llvm-strip.exe'
        Aapt2 = Join-Path $bt 'aapt2.exe'; ZipAlign = Join-Path $bt 'zipalign.exe'; ApkSigner = Join-Path $bt 'apksigner.bat'; D8 = Join-Path $bt 'd8.bat'
        Adb = Join-Path $sdk 'platform-tools\adb.exe'
        AndroidJar = Join-Path $platform 'android.jar'
        PlatformLevel = [int]((Split-Path $platform -Leaf) -replace 'android-', '')
    }
    foreach ($k in 'Clang', 'Ar', 'Strip', 'Aapt2', 'ZipAlign', 'ApkSigner', 'D8', 'AndroidJar') { if (-not (Test-Path $t[$k])) { throw "missing tool: $($t[$k]) (.\install-deps-windows.ps1 installs what is missing)" } }
    $t.Javac = Find-Javac
    $t
}

# The Rust target of an ABI, and clang's name for it.
function Get-RustTarget([string] $abi, [int] $minSdk) {
    switch ($abi) {
        'arm64-v8a'   { return @{ Rust = 'aarch64-linux-android'; Clang = "aarch64-linux-android$minSdk" } }
        'armeabi-v7a' { return @{ Rust = 'armv7-linux-androideabi'; Clang = "armv7a-linux-androideabi$minSdk" } }
        'x86_64'      { return @{ Rust = 'x86_64-linux-android'; Clang = "x86_64-linux-android$minSdk" } }
    }
    throw "no Rust target for $abi"
}

# cargo's environment for an ABI: the NDK's clang as the linker and, for the crates with C in
# them, as the compiler; and where the Java tools are, for rdil-host-android's build script.
function Set-CargoAndroidEnv($tools, [string] $abi, [int] $minSdk, [bool] $release) {
    $r = Get-RustTarget $abi $minSdk
    $under = $r.Rust -replace '-', '_'
    Set-Item "env:CARGO_TARGET_$($under.ToUpper())_LINKER" $tools.Clang
    Set-Item "env:CC_$under" $tools.Clang
    Set-Item "env:CXX_$under" $tools.ClangXX
    Set-Item "env:AR_$under" $tools.Ar
    # (RDIL_CFLAGS: more C/C++ flags to measure with, tools/size, as RDIL_RUSTFLAGS below)
    Set-Item "env:CFLAGS_$under" "--target=$($r.Clang) $env:RDIL_CFLAGS".TrimEnd()
    Set-Item "env:CXXFLAGS_$under" "--target=$($r.Clang) $env:RDIL_CFLAGS".TrimEnd()
    $env:RDIL_JAVAC = $tools.Javac
    $env:RDIL_D8 = if ($tools.Javac) { $tools.D8 } else { '' }
    $env:RDIL_ANDROID_JAR = if ($tools.Javac) { $tools.AndroidJar } else { '' }
    # 16 KB pages (Android 15 devices load nothing aligned to less), and the build id LLDB,
    # ndk-stack and Play pair the symbols by
    $flags = "-Clink-arg=--target=$($r.Clang) -Clink-arg=-Wl,-z,max-page-size=16384 -Clink-arg=-Wl,--build-id=sha1"
    # the standard library built again, small (DECISIONS D5; tools/size-floor measures it)
    if ($release) {
        $flags += ' -Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none'
        # a panic aborts, so nothing walks the stack; and the linker's share, all as DIL's
        # (dil/CMakeLists.txt): the release-sym library keeps its line tables for ndk-stack
        $flags += ' -Cforce-unwind-tables=no -Clink-arg=-Wl,--icf=all -Clink-arg=-Wl,--hash-style=gnu'
        if ($minSdk -ge 23) { $flags += ' -Clink-arg=-Wl,--pack-dyn-relocs=android' }
    }
    # more of them to measure with (tools/size)
    if ($env:RDIL_RUSTFLAGS) { $flags += " $env:RDIL_RUSTFLAGS" }
    $env:RUSTFLAGS = $flags
    $r
}

# Builds an app's cdylib; @{ Library; OutDir } -- the unstripped libmain.so, and the app's
# build script's OUT_DIR.
. (Join-Path $PSScriptRoot '..\cargo-steps.ps1')

function Build-RustAndroid {
    param($Tools, [string] $Root, [string] $CargoPackage, [string] $Abi, [int] $MinSdk, [string[]] $Features, [switch] $DebugBuild, [switch] $Clean, [string] $Target = 'main')
    $saved = $env:RUSTFLAGS
    $r = Set-CargoAndroidEnv $Tools $Abi $MinSdk (-not $DebugBuild)
    # a folder of its own: the flags above are every crate's
    $targetDir = if ($env:RDIL_TARGET_DIR) { $env:RDIL_TARGET_DIR } else { Join-Path $Root 'target\android' }
    $cargo = @('build', '-p', $CargoPackage, '--example', $Target, '--target', $r.Rust, '--target-dir', $targetDir, '--message-format', 'json-render-diagnostics')
    # an app outside this repository's workspace: its manifest, and the config patching rdil's crates to the
    # tree its Manifest.json picks (build.ps1 through tools\rdil-install, DECISIONS D76)
    if ($env:RDIL_APP_MANIFEST) { $cargo += @('--manifest-path', $env:RDIL_APP_MANIFEST) }
    if ($env:RDIL_CARGO_CONFIG) { $cargo += @('--config', $env:RDIL_CARGO_CONFIG) }
    if (-not $DebugBuild) { $cargo += @('--profile', 'release-sym', '-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size') }
    # (`android`: what the example asks for, so a desktop `cargo test` never builds it)
    $cargo += @('--features', ((@('android') + $Features) -join ','))
    Push-Location $Root
    try {
        if ($Clean) {
            $cleanArgs = @('clean', '-p', $CargoPackage, '--target-dir', $targetDir, '--target', $r.Rust)
            if ($env:RDIL_APP_MANIFEST) { $cleanArgs += @('--manifest-path', $env:RDIL_APP_MANIFEST) }
            if ($env:RDIL_CARGO_CONFIG) { $cleanArgs += @('--config', $env:RDIL_CARGO_CONFIG) }
            & cargo @cleanArgs 2>$null
        }
        # cargo writes its progress to stderr, which Windows PowerShell's 'Stop' would end on
        $ErrorActionPreference = 'Continue'
        # (what it says is kept and printed here, so it is not lost when this script throws)
        # RDIL_STEPS=1 (buildall): a "[n/N]" line per unit, tools\cargo-steps.ps1
        $steps = New-RdilSteps $cargo
        $json = & cargo @cargo 2>&1 | ForEach-Object {
            if ($_ -is [System.Management.Automation.ErrorRecord]) { if ("$_" -notmatch '^\s+Compiling |^\s+Fresh ' -and -not ($env:RDIL_CARGO_CONFIG -and (Test-RdilPatchNoise "$_"))) { Write-Host "$_" } } else { Write-RdilStep $steps "$_"; $_ }
        }
        $code = $LASTEXITCODE
        $ErrorActionPreference = 'Stop'
        if ($code) { throw "cargo build -p $CargoPackage failed ($Abi)" }
    } finally {
        Pop-Location
        $env:RUSTFLAGS = $saved
    }
    $lib = $null; $outDir = $null
    foreach ($line in $json) {
        if (-not $line.StartsWith('{')) { continue }
        if ($line -notmatch '"reason":"(compiler-artifact|build-script-executed)"') { continue }
        $m = $line | ConvertFrom-Json
        # ("path+file:///D:/.../samples/blank#1.0.0+6", or "...#name@1.0.0+6")
        $mine = $m.package_id -match "[/\\#]$([regex]::Escape($CargoPackage))(#|@|$)"
        if ($m.reason -eq 'build-script-executed' -and $mine) { $outDir = $m.out_dir }
        if ($m.reason -eq 'compiler-artifact' -and $mine -and $m.target.name -eq $Target -and $m.target.kind -contains 'example') {
            $lib = $m.filenames | Where-Object { $_ -match '\.so$' } | Select-Object -First 1
            if (-not $lib) { $lib = $m.filenames | Select-Object -First 1 }
        }
    }
    if (-not $lib) { throw "cargo built no library for $CargoPackage's example `"$Target`"" }
    @{ Library = $lib; OutDir = $outDir }
}

# adb's "-s <serial>": the one asked for, else the one device attached.
function Select-Device([string] $adb, [string] $serial) {
    if (-not (Test-Path $adb)) { throw "adb not found: $adb" }
    if ($serial) { return @('-s', $serial) }
    $attached = @(& $adb devices | Select-Object -Skip 1 | Where-Object { $_ -match '\sdevice\s*$' } | ForEach-Object { ($_ -split '\s+')[0] })
    if ($attached.Count -eq 0) { throw 'no device or emulator attached' }
    if ($attached.Count -gt 1) { throw "more than one device attached ($($attached -join ', ')): pass -Serial" }
    @('-s', $attached[0])
}
