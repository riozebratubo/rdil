<#
.SYNOPSIS
    Builds rdil test programs for Android, pushes them (and a data folder) to a phone
    and runs them there: the platform paths a desktop run cannot reach (bionic's libc,
    Android's tzdata bundle, system properties, 32-bit time_t).

    Release builds (opt-level z, LTO), as an app ships: what the phone runs is what
    rdil's users would run.

.PARAMETER Package
    The crate, e.g. rdil-text.
.PARAMETER Tests
    Its [[test]] programs, e.g. date_modern,date_modern_system.
.PARAMETER Data
    A folder (under rust/) pushed beside them; its phone path is given to the tests as
    the environment variable named by -DataVar.
.PARAMETER Targets
    aarch64-linux-android and/or armv7-linux-androideabi (a 64-bit phone with 32-bit
    support runs both).

.EXAMPLE
    .\tools\android\run-tests.ps1 -Package rdil-text -Tests date_modern,date_modern_system,date_basic `
        -Data crates\rdil-text\tests\data\date -DataVar RDIL_DATE_DATA
#>
param(
    [Parameter(Mandatory)] [string] $Package,
    [Parameter(Mandatory)] [string[]] $Tests,
    [string] $Data = '',
    [string] $DataVar = '',
    [string[]] $Targets = @('aarch64-linux-android', 'armv7-linux-androideabi'),
    [string] $Serial = $env:ANDROID_SERIAL
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Push-Location $rust
try {
    $sdk = $env:ANDROID_SDK_ROOT
    if (-not $sdk) { $sdk = $env:ANDROID_HOME }
    if (-not $sdk) { $sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
    $ndk = Get-ChildItem (Join-Path $sdk 'ndk') -Directory | Sort-Object { [version]($_.Name) } | Select-Object -Last 1
    $clang = Join-Path $ndk.FullName 'toolchains\llvm\prebuilt\windows-x86_64\bin\clang.exe'
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = $clang
    $env:CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER = $clang
    $clangTarget = @{ 'aarch64-linux-android' = 'aarch64-linux-android24'; 'armv7-linux-androideabi' = 'armv7a-linux-androideabi24' }

    $remote = '/data/local/tmp/rdil-tests'
    & adb -s $Serial shell "rm -rf $remote; mkdir -p $remote" | Out-Null
    $env_ = ''
    if ($Data) {
        & adb -s $Serial push (Join-Path $rust $Data) "$remote/data" | Out-Null
        if ($DataVar) { $env_ = "$DataVar=$remote/data " }
    }

    $failed = 0
    foreach ($t in $Targets) {
        $env:RUSTFLAGS = "-Clink-arg=--target=$($clangTarget[$t])"
        $cargoArgs = @('test', '--release', '--no-run', '-p', $Package, '--target', $t, '--message-format=json')
        foreach ($name in $Tests) { $cargoArgs += @('--test', $name) }
        $json = & cargo @cargoArgs 2>$null
        if ($LASTEXITCODE -ne 0) { & cargo @($cargoArgs[0..($cargoArgs.Count - 2)]) ; throw "cargo failed for $t" }
        $bins = $json | ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } |
            Where-Object { $_.reason -eq 'compiler-artifact' -and $_.executable -and $_.target.kind -contains 'test' }
        foreach ($b in $bins) {
            $name = $b.target.name
            $dst = "$remote/$t-$name"
            & adb -s $Serial push $b.executable $dst | Out-Null
            & adb -s $Serial shell "chmod 755 $dst" | Out-Null
            "==== $t $name"
            $out = & adb -s $Serial shell "cd $remote && ${env_}./$t-$name 2>&1; echo EXIT=`$?"
            $out | ForEach-Object { "$_" }
            if (-not ("$($out | Select-Object -Last 1)" -match '^EXIT=0')) { $failed++ }
        }
    }
    $env:RUSTFLAGS = $null
    & adb -s $Serial shell "rm -rf $remote" | Out-Null
    "$failed program(s) failed"
    exit $failed
}
finally { Pop-Location }
