<#
.SYNOPSIS
    Runs rdil's suites on a phone (DIL's tests\dil-test-device.ps1 and its test APK).

.DESCRIPTION
    Two ways, as DIL's:

    -Package <crate> -Tests a,b   plain programs, for suites that need no activity: built
                                  with the NDK, pushed to /data/local/tmp and run with adb
                                  shell, arm64 and 32-bit ARM. No install.
                                  (tools\android\run-tests.ps1 does it.)
    -Apk <folder>                 an APK whose screen is the runner, for suites that touch
                                  JNI, the dex, EGL or the phone's fonts: built -Debug (a
                                  failed check is a panic the runner catches), installed,
                                  started, and read through logcat. tests\android-device
                                  unless said.

.EXAMPLE
    .\tests\rdil-test-device.ps1 -Serial <serial>
    .\tests\rdil-test-device.ps1 -TestArgs Jni -NoBuild
    .\tests\rdil-test-device.ps1 -Abi armeabi-v7a
    .\tests\rdil-test-device.ps1 -Package rdil-text -Tests text_strings,text_layout

.NOTES
    Xiaomi's MIUI asks on the phone before a new package is installed: allow it.
#>
[CmdletBinding(DefaultParameterSetName = 'Apk')]
param(
    [Parameter(ParameterSetName = 'Apk')] [string] $Apk = '',
    [Parameter(ParameterSetName = 'Apk')] [ValidateSet('arm64-v8a', 'armeabi-v7a')] [string] $Abi = 'arm64-v8a',
    [Parameter(ParameterSetName = 'Apk')] [switch] $NoBuild,
    # the runner's own arguments (a filter, -v2, -shuffle, ...)
    [Parameter(ParameterSetName = 'Apk')] [string[]] $TestArgs = @(),
    [Parameter(ParameterSetName = 'Apk')] [int] $TimeoutSeconds = 300,
    # runtime permissions granted after the install (pm grant), e.g. BLUETOOTH_SCAN: the
    # cases that need one run only when it was granted
    [Parameter(ParameterSetName = 'Apk')] [string[]] $Grant = @(),

    [Parameter(ParameterSetName = 'Plain', Mandatory)] [string] $Package,
    [Parameter(ParameterSetName = 'Plain', Mandatory)] [string[]] $Tests,
    [Parameter(ParameterSetName = 'Plain')] [string] $Data = '',
    [Parameter(ParameterSetName = 'Plain')] [string] $DataVar = '',

    [string] $Serial = $env:ANDROID_SERIAL
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
. (Join-Path $rust 'tools\android\sdk.ps1')
$adb = (Find-AndroidTools).Adb
$dev = @(Select-Device $adb $Serial)

if ($PSCmdlet.ParameterSetName -eq 'Plain') {
    & (Join-Path $rust 'tools\android\run-tests.ps1') -Package $Package -Tests $Tests -Data $Data -DataVar $DataVar -Serial $dev[1]
    exit $LASTEXITCODE
}

if (-not $Apk) { $Apk = Join-Path $rust 'tests\android-device' }
$dir = (Resolve-Path $Apk).Path
$pkg = ([xml](Get-Content (Join-Path $dir 'AndroidManifest.xml') -Raw)).manifest.package
if (-not $NoBuild) {
    # what it says it made ("-> ...apk"): the name is build.ps1's to choose, and a stale APK
    # of another name would be tested instead
    $said = @(& (Join-Path $rust 'build.ps1') -Project $dir -Debug -Abi $Abi 6>&1) -split "\r?\n"
    $said | Select-Object -Last 5 | ForEach-Object { Write-Host $_ }
    $apkFile = $said | ForEach-Object { if ("$_" -match '-> ([^\x1b]+\.apk)') { $Matches[1] } } | Select-Object -Last 1
    if (-not $apkFile) { throw 'the test APK did not build' }
    & $adb @dev install -r $apkFile | Out-Host
    if ($LASTEXITCODE) { throw 'adb install failed (MIUI: allow it on the phone)' }
}
foreach ($g in $Grant) {
    $perm = if ($g -like '*.*') { $g } else { "android.permission.$g" }
    & $adb @dev shell pm grant $pkg $perm | Out-Host
}

& $adb @dev shell "input keyevent KEYCODE_WAKEUP; am force-stop $pkg" | Out-Null
# the arguments, a line each, in the app's own files (a debug build: run-as works)
$lines = ($TestArgs | ForEach-Object { $_ -replace "'", '' }) -join '\n'
& $adb @dev shell "run-as $pkg sh -c 'mkdir -p files; printf ""$lines\n"" > files/rdil_test_args.txt'" | Out-Null
& $adb @dev logcat -c
& $adb @dev shell "am start -n $pkg/android.app.NativeActivity" | Out-Null

$seen = 0; $failed = $null; $until = (Get-Date).AddSeconds($TimeoutSeconds); $started = Get-Date
while ($null -eq $failed -and (Get-Date) -lt $until) {
    Start-Sleep -Milliseconds 700
    $log = @(& $adb @dev logcat -d -v raw -s RdilTest:I)
    for (; $seen -lt $log.Count; ++$seen) {
        if ($log[$seen] -match '^RDIL_TEST_EXIT (\d+)') { $failed = [int]$Matches[1]; break }
        if ($log[$seen] -notmatch '^-+ beginning of') { Write-Host $log[$seen] }
    }
    if ($null -eq $failed -and ((Get-Date) - $started).TotalSeconds -gt 4 -and -not (& $adb @dev shell "pidof $pkg")) {
        # the process ended and never said how
        $crash = @(& $adb @dev logcat -d -v brief -s DEBUG:F AndroidRuntime:E libc:F rdil:E)
        $crash | Select-Object -Last 40 | ForEach-Object { Write-Host $_ }
        $failed = 127
    }
}
& $adb @dev shell "am force-stop $pkg" | Out-Null
if ($null -eq $failed) { Write-Host "no RDIL_TEST_EXIT within $TimeoutSeconds s"; $failed = 127 }
Write-Host "$failed test(s) failed on $($dev[1]) ($Abi)"
exit $failed
