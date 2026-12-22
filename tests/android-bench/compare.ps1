<#
.SYNOPSIS
    The same .dil built by DIL and by rdil and run on the same phone (R10): the library and
    the APK's bytes, the time to the first frame, the memory, what a frame costs.

.DESCRIPTION
    -Screen bench   the list that scrolls itself (bench.dil): frames
    -Screen blank   samples\blank: start-up and memory of an app with nothing in it

    DIL's app is a copy of samples\blank in target\ with the same .dil put in it, installed
    as com.example.rdil.dilblank; rdil's is com.example.rdil.blank. Each is started -Runs
    times, in turn so that the phone's warmth is the same for both.

.EXAMPLE
    .\tests\android-bench\compare.ps1 -Serial <serial>
#>
param(
    [string] $Serial = $env:ANDROID_SERIAL,
    [ValidateSet('bench', 'blank')] [string] $Screen = 'bench',
    [int] $Runs = 5,
    [int] $Seconds = 8,
    [switch] $NoBuild
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
. (Join-Path $rust 'tools\android\phone.ps1') -Serial $Serial
$out = Join-Path $rust "target\compare-$Screen"
$dil = Join-Path $rust 'target\dilblank'
$name = if ($Screen -eq 'bench') { 'Bench' } else { 'Blank' }
if (-not $NoBuild) {
    if (Test-Path $dil) { Remove-Item (Join-Path $dil '*.dil'), (Join-Path $dil 'main.cpp') } else { New-Item -ItemType Directory $dil | Out-Null }
    Copy-Item (Join-Path $repo 'samples\blank\*') $dil -Recurse -Force
    $src = if ($Screen -eq 'bench') { Join-Path $PSScriptRoot 'bench.dil' } else { Join-Path $rust 'samples\blank\blank.dil' }
    # (blank.dil is the name DIL's copy builds: the component is called Blank there)
    (Get-Content $src -Raw) -replace '(?m)^Bench :', 'Blank :' | Set-Content (Join-Path $dil 'blank.dil') -NoNewline
    $mf = Join-Path $dil 'AndroidManifest.xml'
    (Get-Content $mf -Raw) -replace 'package="[^"]+"', 'package="com.example.rdil.dilblank"' | Set-Content $mf -NoNewline
    $cm = Join-Path $dil 'CMakeLists.txt'
    (Get-Content $cm -Raw) -replace 'include\([^)]*dil/CMakeLists\.txt\)', "include($($repo -replace '\\', '/')/dil/CMakeLists.txt)" | Set-Content $cm -NoNewline
    & (Join-Path $repo 'build.ps1') -Project $dil -LocalDil -OutDir ([IO.Path]::GetRelativePath($repo, $out)) | Out-Null
    if ($Screen -eq 'bench') { & (Join-Path $rust 'build.ps1') -Project $PSScriptRoot -OutDir "target\compare-$Screen" | Out-Null }
    else { & (Join-Path $rust 'build.ps1') -Project (Join-Path $rust 'samples\blank') -OutDir "target\compare-$Screen" | Out-Null }
}
$apps = @(
    @{ N = 'DIL'; P = 'com.example.rdil.dilblank'; A = Join-Path $out 'dilblank.apk' },
    @{ N = 'rdil'; P = 'com.example.rdil.blank'; A = Join-Path $out $(if ($Screen -eq 'bench') { 'android-bench.apk' } else { 'blank.apk' }) })
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($a in $apps) {
    $said = & $Adb @Dev install -r $a.A 2>&1
    if ("$said" -notmatch 'Success') { throw "install of $($a.P) failed: $said" }
    $z = [IO.Compression.ZipFile]::OpenRead($a.A)
    $a.Lib = ($z.Entries | Where-Object FullName -eq 'lib/arm64-v8a/libmain.so').Length
    $z.Dispose()
    $a.Apk = (Get-Item $a.A).Length
    $a.First = @(); $a.Pss = @(); $a.Frames = @()
}
function Median($v) { $s = @($v | Sort-Object); if ($s.Count) { $s[[int][math]::Floor(($s.Count - 1) / 2)] } else { 0 } }
try {
    Prop debug.dil.frames 1
    for ($i = 0; $i -lt $Runs; ++$i) {
        foreach ($a in $apps) {
            Start-App $a.P ($Seconds * 1000)
            $log = @(App-Log)
            $f = $log | Where-Object { $_ -match 'first frame shown ([\d.]+) ms after the app started, (\d+) ms' } | Select-Object -First 1
            if ($f -match 'shown ([\d.]+) ms after the app started, (\d+) ms') { $a.First += [double]$Matches[2] }
            # (the first lines are the start's)
            $a.Frames += @($log | Where-Object { $_ -match 'frames \d+ slow' } | Select-Object -Skip 2)
            $m = Sh "dumpsys meminfo $($a.P) | grep -E 'TOTAL PSS|TOTAL:'" | Out-String
            if ($m -match 'TOTAL(?: PSS)?:\s+(\d+)') { $a.Pss += [int]$Matches[1] }
            if ($i -eq 0) { Shot "compare-$Screen-$($a.N)" | Out-Null }
            Sh "am force-stop $($a.P)" | Out-Null
        }
    }
} finally { Prop debug.dil.frames '' }
foreach ($a in $apps) {
    $num = { param($key) $a.Frames | ForEach-Object { if ($_ -match $key) { [double]$Matches[1] } } }
    '{0,-5} lib {1,10:N0}  apk {2,10:N0}  first frame {3,4} ms  PSS {4,6:N0} KB  | {5} s of frames: frames/s {6}, build avg {7} ms, build max {8}, cpu max {9}, slow {10}' -f $a.N, $a.Lib, $a.Apk, (Median $a.First), (Median $a.Pss), $a.Frames.Count,
        (Median (& $num 'frames (\d+) slow')), (Median (& $num 'build avg ([\d.]+)')), (Median (& $num 'build avg [\d.]+ max ([\d.]+)')), (Median (& $num 'cpu max ([\d.]+)')), ((& $num 'slow (\d+)') | Measure-Object -Sum).Sum
    $a.Frames | Select-Object -Last 1 | ForEach-Object { "      $_" }
}
