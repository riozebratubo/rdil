<#
.SYNOPSIS
    R0's size floor: builds the empty programs (floor-exe, floor-android) two ways and
    writes the sizes to RESULTS.md beside this script.

    plain  release profile (opt-level z, fat LTO, 1 codegen unit, panic=abort, strip),
           with the prebuilt std
    bstd   the same, plus -Zbuild-std=std,panic_abort, -Cpanic=immediate-abort,
           -Zlocation-detail=none, -Zfmt-debug=none: what rdil's release builds use

    Windows and Android here; tools/size-floor/measure.sh does Linux, macOS and iOS
    on their machines.
#>
param([switch] $Quiet)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
Push-Location $here
try {
    $sdk = $env:ANDROID_SDK_ROOT
    if (-not $sdk) { $sdk = $env:ANDROID_HOME }
    if (-not $sdk) { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
    $ndk = Get-ChildItem (Join-Path $sdk 'ndk') -Directory | Sort-Object { [version]($_.Name) } | Select-Object -Last 1
    $clang = Join-Path $ndk.FullName 'toolchains\llvm\prebuilt\windows-x86_64\bin\clang.exe'
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
    $env:CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER = $clang

    $bstdFlags = '-Zunstable-options -Cpanic=immediate-abort -Zlocation-detail=none -Zfmt-debug=none'
    $rows = @()
    $cases = @(
        @{ Name = 'Windows exe';           Pkg = 'floor-exe';     Target = 'x86_64-pc-windows-msvc';  Link = '';                                         File = 'floor.exe' },
        @{ Name = 'Android arm64-v8a .so'; Pkg = 'floor-android'; Target = 'aarch64-linux-android';   Link = '-Clink-arg=--target=aarch64-linux-android24'; File = 'libmain.so' },
        @{ Name = 'Android armeabi-v7a .so'; Pkg = 'floor-android'; Target = 'armv7-linux-androideabi'; Link = '-Clink-arg=--target=armv7a-linux-androideabi24'; File = 'libmain.so' }
    )
    foreach ($c in $cases) {
        $sizes = @{}
        foreach ($mode in 'plain', 'bstd') {
            $dir = "target/$mode-$($c.Target)"
            $env:RUSTFLAGS = if ($mode -eq 'plain') { $c.Link } else { "$($c.Link) $bstdFlags".Trim() }
            $cargoArgs = @('build', '--release', '-p', $c.Pkg, '--target', $c.Target, '--target-dir', $dir)
            if ($mode -eq 'bstd') { $cargoArgs += '-Zbuild-std=std,panic_abort' }
            & cargo @cargoArgs 2>&1 | Where-Object { -not $Quiet -or $_ -match 'error' } | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "cargo failed: $($c.Name) $mode" }
            $sizes[$mode] = (Get-Item "$dir/$($c.Target)/release/$($c.File)").Length
        }
        $rows += "| $($c.Name) | $($sizes.plain) | $($sizes.bstd) |"
    }
    $env:RUSTFLAGS = $null

    $toolchain = (& rustc --version)
    $out = @(
        '# Size floor (R0)', '',
        "What Rust costs before rdil adds anything. $toolchain, measured $(Get-Date -Format 'yyyy-MM-dd') by measure.ps1.",
        'Bytes, stripped. DIL''s `samples/blank` for comparison: libmain.so 448,896 (arm64, stripped, 2026-10-19), APK 256 KB.', '',
        '| binary | plain (prebuilt std) | bstd (build-std, immediate-abort) |',
        '|---|---|---|'
    ) + $rows
    $out | Set-Content -Encoding utf8 (Join-Path $here 'RESULTS.md')
    $out | Out-Host
}
finally { Pop-Location }
