<#
.SYNOPSIS
    rdil's Android host driven from outside on a phone (R10): the probe app's buttons
    pressed, its fields typed in, the phone turned, darkened and sent home, and what the app
    said of each checked in its log.

.DESCRIPTION
    One check a line, PASS or FAIL, and the number of failures as the exit code. The phone's
    rotation, night mode, font scale and debug properties are put back as they were. Nothing
    rings; the only buzz is 30 ms.

    What is left to a person is listed in README.md beside this file: what a share sheet or
    a camera does after it opens, TalkBack's voice, how a fling feels.

.EXAMPLE
    .\tests\android-host\android-host.ps1 -Serial <serial>
    .\tests\android-host\android-host.ps1 -NoBuild -Only ime,keys
#>
param(
    [string] $Serial = $env:ANDROID_SERIAL,
    [switch] $NoBuild,
    [string[]] $Only = @()
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. (Join-Path $rust 'tools\android\phone.ps1') -Serial $Serial
$pkg = 'com.example.rdil.hostprobe'
if (-not $NoBuild) {
    & (Join-Path $rust 'build.ps1') -Project $PSScriptRoot -Features accessibility | Select-Object -Last 4
    & $Adb @Dev install -r (Join-Path $rust 'out\hostprobe.apk') | Select-Object -Last 1
    if ($LASTEXITCODE) { throw 'adb install failed (MIUI: allow it on the phone)' }
}

$script:failed = 0
$script:mark = 0
function Check([string] $name, [bool] $ok, [string] $note = '') {
    if ($ok) { Write-Host "PASS   : $name" } else { Write-Host "FAIL!  : $name   $note" -ForegroundColor Red; $script:failed++ }
}
# the app's lines since the last Mark
function Mark { $script:mark = @(App-Log).Count }
function Said { @(App-Log) | Select-Object -Skip $script:mark | ForEach-Object { $_ -replace '^./\w+\s*\(\s*\d+\): ', '' } }
function Wait-Said([string] $pattern, [int] $ms = 4000) {
    $end = (Get-Date).AddMilliseconds($ms)
    do {
        $hit = Said | Where-Object { $_ -match $pattern } | Select-Object -Last 1
        if ($hit) { return $hit }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $end)
    return $null
}
function Expect([string] $name, [string] $pattern, [int] $ms = 4000) {
    $hit = Wait-Said $pattern $ms
    Check $name ($null -ne $hit) "wanted /$pattern/, got: $((Said | Select-Object -Last 4) -join ' | ')"
    $hit
}
function Section([string] $name) { $Only.Count -eq 0 -or $Only -contains $name }
$buttons = 'info', 'copy', 'paste', 'html', 'image', 'files', 'data', 'power', 'share', 'share2', 'openwith', 'handlers', 'pick', 'pickmany', 'save', 'folder', 'camera', 'permit', 'buzz', 'awake', 'full', 'nonav', 'edge', 'spin', 'back', 'url', 'dark', 'quit'
# portrait, 1080 px wide: four columns, a row every 115.6 px from 484
function Press([string] $name) {
    $i = [array]::IndexOf($buttons, $name)
    $script:mark = @(App-Log).Count
    Tap (120, 390, 674, 948)[$i % 4] ([int](484 + 115.6 * [math]::Floor($i / 4)))
}
function Front { (Sh 'dumpsys window | grep mCurrentFocus' | Out-String).Trim() }
# away from whatever the last button opened, back to the probe
function Return-ToApp {
    for ($n = 0; $n -lt 4 -and (Front) -notmatch [regex]::Escape("$pkg/android.app"); ++$n) { Sh 'input keyevent KEYCODE_BACK' | Out-Null; Start-Sleep -Milliseconds 900 }
    if ((Front) -notmatch [regex]::Escape("$pkg/android.app")) { Sh "am start -n $pkg/android.app.NativeActivity" | Out-Null; Start-Sleep -Milliseconds 900 }
}

$keep = @{
    accelerometer_rotation = (Sh 'settings get system accelerometer_rotation' | Out-String).Trim()
    user_rotation = (Sh 'settings get system user_rotation' | Out-String).Trim()
    font_scale = (Sh 'settings get system font_scale' | Out-String).Trim()
}
$night = if ((Sh 'cmd uimode night' | Out-String) -match 'night mode: (\w+)') { $Matches[1] } else { 'no' }
try {
    Sh 'settings put system accelerometer_rotation 0; settings put system user_rotation 0' | Out-Null
    Sh "pm clear $pkg" | Out-Null
    foreach ($p in 'frames', 'mem', 'theme', 'force', 'partial', 'fast', 'cache', 'flick') { Prop "debug.dil.$p" '' }
    Start-App $pkg 2500

    if (Section 'start') {
        [void](Expect 'the screen is told its size and its insets' 'screen: 39\dx[78]\d\d portrait')
        [void](Expect 'a persisted property starts anew' 'runs: 1$')
        [void](Expect 'the app is active' 'state: active')
        Check 'the picture is in the APK' (-not (Said | Where-Object { $_ -match 'no such image' }))
        Start-App $pkg 2500
        $script:mark = 0
        [void](Expect 'a persisted property survives a restart' 'runs: 2$')
    }
    if (Section 'info') {
        Press 'info'
        [void](Expect 'what system this is' 'info: Android \d+ \| \S+ \S+ \| arm64 \| Android .*\(\d+\.\d+\) \| sdk \d+')
        [void](Expect 'the folders' 'dirs: /data/\S+/files \| /data/\S+/cache \| /storage/\S+')
        [void](Expect 'the package and the languages' 'package: com\.example\.rdil\.hostprobe locales \["\w\w')
        Press 'power'
        [void](Expect 'the battery' 'power: known true plugged \w+ level \d+')
    }
    if (Section 'clipboard') {
        Press 'copy'; [void](Expect 'text is copied' 'copy: done')
        Press 'paste'; [void](Expect 'and pasted, emoji and all' 'paste: "ol. .* from rdil" formats \["text/plain"\]')
        Press 'html'; [void](Expect 'HTML and its plain text' 'html: true "<b>bold</b>')
        Press 'image'; [void](Expect 'a picture through the FileProvider' 'image: true has true read "\S+')
        Press 'files'; [void](Expect 'files, one of them from outside the served folder' 'files: true \[".*one\.txt=one", ".*two\.txt=two!"\]')
        Press 'data'; [void](Expect 'any MIME type' 'data: true \["0", "1", "98", "121", "116", "101", "115"\] formats \["application/x-rdil"\]')
    }
    if (Section 'intents') {
        Press 'handlers'; [void](Expect 'which apps open a text file' 'handlers: [1-9]\d* same label true gone "no\.such\.app"')
        Press 'url'; [void](Expect 'a URL nothing handles is refused' 'url: false')
        foreach ($b in 'share', 'share2', 'openwith') {
            Press $b
            [void](Expect "$b`: the system took it" "$b`: true")
            Start-Sleep -Milliseconds 1200
            Check "$b`: a chooser is in front" ((Front) -notmatch [regex]::Escape("$pkg/android.app")) (Front)
            Return-ToApp
        }
    }
    if (Section 'pick') {
        foreach ($b in @(@('pick', 'picked'), @('pickmany', 'picked many'), @('save', 'saved'), @('folder', 'folder picked'))) {
            Press $b[0]
            [void](Expect "$($b[0])`: asked" "$($b[0])`: asked true")
            Start-Sleep -Milliseconds 1500
            Return-ToApp
            [void](Expect "$($b[0])`: backed out of is a plain cancel" "$($b[1])`: ok false name `"`" error `"`"" 5000)
        }
    }
    if (Section 'permission') {
        Sh "pm revoke $pkg android.permission.CAMERA" | Out-Null   # (ends the process when it was granted)
        Start-App $pkg 2500
        Press 'permit'
        [void](Expect 'a permission is asked for' 'permit: asked')
        Start-Sleep -Milliseconds 1500
        Check 'the system''s dialog is in front' ((Front) -match 'permission') (Front)
        Sh 'input keyevent KEYCODE_BACK' | Out-Null
        Return-ToApp
        [void](Expect 'refused, the answer is no' 'permit: all granted false' 6000)
        Mark
        Sh "pm grant $pkg android.permission.CAMERA" | Out-Null
        Sh 'input keyevent KEYCODE_HOME' | Out-Null; Start-Sleep -Milliseconds 900
        Sh "am start -n $pkg/android.app.NativeActivity" | Out-Null
        [void](Expect 'a binding on a permission follows Settings' 'camera granted: true' 6000)
        Press 'permit'
        [void](Expect 'already granted: no dialog' 'permit: all granted true')
    }
    if (Section 'ime') {
        Start-App $pkg 2500
        Mark
        Tap 260 334
        Start-Sleep -Milliseconds 1200
        $kb = Expect 'the keyboard comes up and the screen is told its height' 'screen: .* kb [1-9]\d+'
        Check 'the system''s input method serves the editor' ((Sh 'dumpsys input_method | grep mInputShown' | Out-String) -match 'mInputShown=true')
        Type-Text 'rdil'
        [void](Expect 'typed keys reach the field' 'field: rdil$')
        Key 'DEL'
        [void](Expect 'and Backspace' 'field: rdi$')
        Key 'ENTER'
        [void](Expect 'Return accepts' 'accepted: rdi$')
        Shot 'probe-ime' | Out-Null
        Mark
        Tap 814 334
        Start-Sleep -Milliseconds 700
        Type-Text '42'
        [void](Expect 'the digits field has the keyboard now' 'digits: 42$')
        $it = (Sh 'dumpsys input_method | grep "inputType=0x"' | Out-String)
        Check 'as a number field' ($it -match 'inputType=0x2 ') $it
        Mark
        Sh 'input keyevent KEYCODE_BACK' | Out-Null
        [void](Expect 'Back closes the keyboard' 'screen: .* kb 0 ')
        Check 'and is not the app''s' (-not (Said | Where-Object { $_ -match 'back:' }))
    }
    if (Section 'keys') {
        Start-App $pkg 2500
        Mark
        Key 'BACK'
        [void](Expect 'Back reaches the app''s handler' 'back: 1$')
        Check 'which took it: the app stays' ((Front) -match [regex]::Escape($pkg)) (Front)
        $vol = (Sh 'dumpsys audio | grep -A3 -m1 "STREAM_MUSIC:" | grep streamVolume' | Out-String)
        Key 'VOLUME_UP'
        [void](Expect 'a volume key too' 'volume: 1$')
        Check 'the system did not act on it' ((Sh 'dumpsys audio | grep -A3 -m1 "STREAM_MUSIC:" | grep streamVolume' | Out-String) -eq $vol)
        Press 'back'
        Key 'BACK'
        Start-Sleep -Milliseconds 900
        Check 'not taken, Back leaves the app' ((Front) -notmatch [regex]::Escape($pkg)) (Front)
    }
    if (Section 'lifecycle') {
        Start-App $pkg 2500
        Mark
        $was = App-Pid
        Sh 'input keyevent KEYCODE_HOME' | Out-Null
        [void](Expect 'sent home, the app is suspended while nothing can be drawn' 'state: suspended')
        Sh "am start -n $pkg/android.app.NativeActivity" | Out-Null
        [void](Expect 'and active again' 'state: active')
        Check 'the same process, its GL context kept' ((App-Pid) -eq $was -and -not (Said | Where-Object { $_ -match 'partial redraw|did not outlive|was lost' }))
        Mark
        Sh 'settings put system user_rotation 1' | Out-Null
        [void](Expect 'turned, the screen is laid out wide' 'screen: [78]\d\dx39\d landscape')
        Shot 'probe-landscape' | Out-Null
        Sh 'settings put system user_rotation 0' | Out-Null
        [void](Expect 'and back' 'screen: 39\dx[78]\d\d portrait')
        Mark
        Sh 'cmd uimode night yes' | Out-Null
        [void](Expect 'the system''s dark mode is heard' 'screen: .* dark true')
        Sh 'cmd uimode night no' | Out-Null
        [void](Expect 'and its end' 'screen: .* dark false')
        Mark
        Sh 'settings put system font_scale 1.3' | Out-Null
        [void](Expect 'the font size setting too' 'screen: .* font 1\.(3|29)')
        Sh "settings put system font_scale $($keep.font_scale)" | Out-Null
        Start-Sleep -Milliseconds 800
        Check 'all in one process' ((App-Pid) -eq $was)
    }
    if (Section 'window') {
        Start-App $pkg 2500
        function Insets { $l = Said | Where-Object { $_ -match '^insets l=' } | Select-Object -Last 1; "$l" }
        Press 'full'
        Start-Sleep -Milliseconds 1200
        Check 'full screen takes the navigation bar''s inset away' ((Insets) -match 'b=0') (Insets)
        Shot 'probe-full' | Out-Null
        Press 'full'
        Start-Sleep -Milliseconds 1200
        Check 'and gives it back' ((Insets) -match 'b=[1-9]') (Insets)
        Press 'nonav'
        Start-Sleep -Milliseconds 1200
        Check 'the navigation bar alone hidden: the status bar is shown' ((Insets) -match 't=[1-9]\d* r=0 b=0') (Insets)
        Press 'nonav'   # (it sits lower now, by the status bar: the row above is still hit)
        Start-Sleep -Milliseconds 1200
        Start-App $pkg 2500
        Press 'awake'
        [void](Expect 'keep awake holds the window flag' 'awake: wanted true held true')
        Check 'the window says so' ((Sh "dumpsys window $pkg/android.app.NativeActivity | grep -c KEEP_SCREEN_ON" | Out-String).Trim() -ne '0')
        Press 'buzz'; [void](Expect 'a pulse' 'buzz: done')
    }
    if (Section 'frames') {
        Start-App $pkg 2500
        Prop 'debug.dil.frames' '1'
        Key 'SHIFT_LEFT'
        Start-Sleep -Seconds 2
        Mark
        Start-Sleep -Seconds 3
        Check 'idle is free: no frame in three seconds' (-not (Said | Where-Object { $_ -match '^frames' })) ((Said) -join ' | ')
        Press 'spin'
        Start-Sleep -Seconds 4
        $f = Said | Where-Object { $_ -match '^frames (\d+) .*\| fast (\d+) \| built (\d+)' } | Select-Object -Last 1
        Write-Host "         $f"
        Check 'a spinner runs on fast frames' ($f -match '\| fast (\d+) \| built (\d+)' -and [int]$Matches[1] -gt 40 -and [int]$Matches[2] -lt 10) $f
        Check 'drawn only where it turns' ($f -match 'drawn (\d+)%' -and [int]$Matches[1] -le 3) $f
        Press 'spin'
        Start-Sleep -Seconds 2
        Mark
        foreach ($n in 1..4) { Drag 540 2000 540 1450 90 }
        $l = @(Said | Where-Object { $_ -match '^frames \d+ slow' })
        $l | ForEach-Object { Write-Host "         $_" }
        Check 'a fling draws' ($l.Count -gt 0)
        $at = [regex]::Match([string](Wait-Said '^list: \d+' 4000), '\d+').Value
        Check 'and moves the list on past the finger' ([int]('0' + $at) -gt 800) "list: $at"
        Shot 'probe-fling' | Out-Null
    }
    if (Section 'a11y') {
        Start-App $pkg 2500
        $script:mark = 0 # (its log was cleared)
        # uiautomator is an accessibility client while it dumps: the tree is pushed for it
        $xml = ''
        foreach ($n in 1..3) {
            Sh 'uiautomator dump /data/local/tmp/rdil-a11y.xml' | Out-Null
            $xml = (Sh 'cat /data/local/tmp/rdil-a11y.xml' | Out-String)
            if ($xml -match 'handlers') { break }
            Start-Sleep -Seconds 1
        }
        Sh 'rm -f /data/local/tmp/rdil-a11y.xml' | Out-Null
        Check 'the bridge hears of a client' ($null -ne (Wait-Said 'a service is on' 1000))
        $named = ([regex]::Matches($xml, '(text|content-desc)="(info|copy|handlers|quit)"')).Count
        Check 'and shows it the controls, named' ($named -ge 4) "$named named"
        Check 'as buttons' ($xml -match 'class="android.widget.Button"[^>]*')
        if ($xml -match '(text|content-desc)="info"[^>]*bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"') {
            Check 'where they are drawn' ([int]$Matches[2] -lt 120 -and [int]$Matches[4] -gt 120 -and [int]$Matches[3] -lt 484 -and [int]$Matches[5] -gt 484) $Matches[0]
        } else { Check 'where they are drawn' $false 'no bounds for "info"' }
    }
    if (Section 'quit') {
        Start-App $pkg 2500
        Press 'quit'
        Start-Sleep -Milliseconds 1200
        Check 'quit finishes the activity' ((Front) -notmatch [regex]::Escape($pkg)) (Front)
        Sh "am start -n $pkg/android.app.NativeActivity" | Out-Null
        Start-Sleep -Milliseconds 2000
        Check 'and it starts again, in the same process or another' ((Front) -match [regex]::Escape($pkg)) (Front)
    }
    $crash = @(Crash-Log | Where-Object { $_ -match $pkg })
    Check 'nothing crashed' ($crash.Count -eq 0) ($crash -join ' | ')
}
finally {
    foreach ($p in 'frames', 'mem') { Prop "debug.dil.$p" '' }
    Sh "settings put system font_scale $($keep.font_scale); cmd uimode night $night" | Out-Null
    Sh "settings put system user_rotation $($keep.user_rotation); settings put system accelerometer_rotation $($keep.accelerometer_rotation)" | Out-Null
    Sh "am force-stop $pkg" | Out-Null
}
Write-Host "$script:failed failed"
exit $script:failed
