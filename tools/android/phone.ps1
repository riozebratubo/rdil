<#
.SYNOPSIS
    Drives an rdil (or DIL) test app on the phone: what the R10 checks are made of.
.DESCRIPTION
    Dot-source it, then:
        Start-App com.example.rdil.blank        stopped, its log cleared, started
        App-Log [pattern]                       the app's own lines, by its pid
        Shot name                               target\phone\name.png
        Tap 540 900 ; Hold 540 900 800 ; Drag x0 y0 x1 y1 ms ; Key BACK ; Type-Text abc
        Prop debug.dil.frames 1                 set; '' clears it
        Assert-Front                            throws when the app is not in front
    A tap is a swipe of no length held 120 ms, so a frame sees the press. Every gesture
    checks first that the app is in front: none lands in another app.
#>
param([string] $Serial = $env:ANDROID_SERIAL)
$script:Adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
$script:Dev = @('-s', $Serial)
$script:App = ''
$script:ShotDir = Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'target\phone'
New-Item -ItemType Directory -Force $script:ShotDir | Out-Null

function Sh([string] $cmd) { & $script:Adb @script:Dev shell $cmd }
function Use-App([string] $package) { $script:App = $package }
function App-Pid { (Sh "pidof $($script:App)" | Out-String).Trim() }
function Wake-Phone {
    if ((Sh 'dumpsys power | grep mWakefulness=' | Out-String) -notmatch 'Awake') { Sh 'input keyevent KEYCODE_WAKEUP' | Out-Null; Start-Sleep -Milliseconds 700 }
}
function Assert-Front {
    Wake-Phone
    $top = (Sh "dumpsys window | grep mCurrentFocus" | Out-String)
    if ($top -notmatch [regex]::Escape($script:App + '/')) { throw "$($script:App) is not in front: $($top.Trim())" }
}
function Start-App([string] $package, [int] $wait = 2500) {
    $script:App = $package
    Wake-Phone
    Sh "am force-stop $package" | Out-Null
    & $script:Adb @script:Dev logcat -c
    Sh "am start -W -n $package/android.app.NativeActivity" | Out-Null
    Start-Sleep -Milliseconds $wait
}
function App-Log([string] $pattern = '.') {
    $p = App-Pid
    if (-not $p) { return @('(not running)') + @(Crash-Log) }
    & $script:Adb @script:Dev logcat -d -v brief --pid $p | Where-Object { $_ -match '^[VDIWEF]/(rdil|dil|i18n|RdilTest)' -and $_ -match $pattern }
}
# a native crash or an uncaught exception of the app's
function Crash-Log { & $script:Adb @script:Dev logcat -d -v brief -s DEBUG:F AndroidRuntime:E libc:F | Select-Object -Last 40 }
function Shot([string] $name) {
    $to = Join-Path $script:ShotDir "$name.png"
    Sh 'screencap -p /data/local/tmp/rdil-shot.png' | Out-Null
    & $script:Adb @script:Dev pull /data/local/tmp/rdil-shot.png $to 2>$null | Out-Null
    Sh 'rm /data/local/tmp/rdil-shot.png' | Out-Null
    $to
}
function Tap([int] $x, [int] $y) { Assert-Front; Sh "input swipe $x $y $x $y 120" | Out-Null; Start-Sleep -Milliseconds 500 }
function Hold([int] $x, [int] $y, [int] $ms) { Assert-Front; Sh "input swipe $x $y $x $y $ms" | Out-Null; Start-Sleep -Milliseconds 500 }
function Drag([int] $x0, [int] $y0, [int] $x1, [int] $y1, [int] $ms = 300) { Assert-Front; Sh "input swipe $x0 $y0 $x1 $y1 $ms" | Out-Null; Start-Sleep -Milliseconds 500 }
function Key([string] $key) { Assert-Front; Sh "input keyevent KEYCODE_$key" | Out-Null; Start-Sleep -Milliseconds 500 }
function Type-Text([string] $text) { Assert-Front; Sh "input text '$text'" | Out-Null; Start-Sleep -Milliseconds 500 }
function Prop([string] $name, [string] $value) { Sh "setprop $name '$value'" | Out-Null }
