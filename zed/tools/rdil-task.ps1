<#
.SYNOPSIS
    What Zed's rdil tasks run: build, install, preview, screenshot, logcat and the debugger
    for the app that owns the current file (rdil's copy of zed/tools/dil-task.ps1).

.DESCRIPTION
    The app is the nearest directory above the file whose Cargo.toml has a build.rs that
    calls rdilc's build (rdilc::build::app / screens). The scripts are the repository's
    (build.ps1, tools/preview.ps1, debugger/rdbg.ps1).

.EXAMPLE
    .\zed\tools\rdil-task.ps1 preview samples\blank\blank.dil
#>
param(
    [Parameter(Mandatory)][ValidateSet('build', 'buildwin', 'install', 'preview', 'shot', 'logcat', 'logcat-app', 'debug')][string] $Verb,
    [Parameter(Mandatory)][string] $File
)
$ErrorActionPreference = 'Stop'
$rust = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent

$dir = Split-Path (Resolve-Path $File).Path -Parent
$app = $null
while ($dir) {
    $cargo = Join-Path $dir 'Cargo.toml'
    $build = Join-Path $dir 'build.rs'
    if ((Test-Path $cargo) -and (Test-Path $build) -and ((Get-Content $build -Raw) -match 'rdilc::build::(app|screens)\s*\(')) { $app = $dir; break }
    $up = Split-Path $dir -Parent
    if (-not $up -or $up -eq $dir) { break }
    $dir = $up
}
if (-not $app) { throw "no Cargo.toml whose build.rs calls rdilc's build above $File" }
$name = Split-Path $app -Leaf
Write-Host "app: $name  ($app)"

switch ($Verb) {
    'build'    { & (Join-Path $rust 'build.ps1') -Project $app }
    'buildwin' { & (Join-Path $rust 'build.ps1') -Project $app -Platform windows }
    'install'  { & (Join-Path $rust 'build.ps1') -Project $app -Install }
    'preview'  { & (Join-Path $rust 'tools\preview.ps1') -App $app }
    'shot' {
        $out = Join-Path $rust "out\$name-preview.bmp"
        & (Join-Path $rust 'tools\preview.ps1') -App $app -PreviewArgs @('--shot', $out)
        Write-Host "saved $out"
    }
    'debug' {
        # the rdil debugger (debugger) on this app
        & (Join-Path $rust 'debugger\rdbg.ps1') -Project $app
    }
    'logcat-app' {
        $sdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
        $adb = Join-Path $sdk 'platform-tools\adb.exe'
        $id = $null
        $manifest = Join-Path $app 'AndroidManifest.json'
        if (Test-Path $manifest) { $id = (Get-Content $manifest -Raw | ConvertFrom-Json).id }
        if (-not $id) { $id = "com.example.rdil.$name" }
        Write-Host "following $id (ctrl-c to stop)"
        while ($true) {
            $procId = (& $adb shell pidof $id 2>$null)
            if ($procId) { & $adb logcat --pid ($procId.Trim()) }
            Start-Sleep -Seconds 1
        }
    }
    'logcat' {
        $sdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
        & (Join-Path $sdk 'platform-tools\adb.exe') logcat
    }
}
