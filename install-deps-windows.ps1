<#
.SYNOPSIS
    Installs what building rdil apps on Windows needs: rustup and the pinned toolchain
    (rust-toolchain.toml: the nightly, its components and targets); the MSVC build tools and a
    Windows 11 SDK (link.exe, the vendored C libraries, fxc); a JDK 17 and the Android SDK with
    its build components (APKs); Python 3 and Pillow (the helper scripts and some test suites).
    Safe to run again: what is there is left alone.

.DESCRIPTION
    docs\BUILD_ENVIRONMENT.md has each step by hand and why it is needed. This script does the
    same with winget, rustup and sdkmanager:

      rustup          Rustlang.Rustup, then `rustup toolchain install` here (the pinned nightly)
      MSVC + SDK      the Visual Studio vswhere finds gets Workload.VCTools (or NativeDesktop)
                      and Windows11SDK.26100; with none, Microsoft.VisualStudio.2022.BuildTools
      Git             Git.Git, when there is no git on PATH
      JDK 17          EclipseAdoptium.Temurin.17.JDK, and JAVA_HOME (user) when unset
      Android SDK     the command-line tools into %LOCALAPPDATA%\Android\Sdk (or
                      ANDROID_SDK_ROOT / ANDROID_HOME), its licences accepted, then
                      platform-tools, platforms;android-35, build-tools;35.0.0, cmake;3.22.1,
                      ndk;27.0.12077973
      Python 3        Python.Python.3.12, then pip install --user pillow
      MSYS2 (-Video)  MSYS2.MSYS2 into C:\msys64 (or RDIL_MSYS2_DIR), then UCRT64's gcc, meson, ninja,
                      nasm, pkgconf, make and diffutils (pacman): what FFmpeg's build needs

    Run it from a normal PowerShell; winget asks for elevation where an installer needs it.
    Open a new terminal afterwards so PATH and JAVA_HOME are current.

.PARAMETER NoAndroid
    Skip the JDK and the Android SDK (Windows apps only).
.PARAMETER NoExtras
    Skip Python and Pillow.
.PARAMETER Video
    Also MSYS2 and the tools FFmpeg is built with, for apps that play video (the video feature): the
    first such build makes FFmpeg once, which takes several minutes.
.PARAMETER DryRun
    Print what would be done; change nothing.

.EXAMPLE
    .\install-deps-windows.ps1
    .\install-deps-windows.ps1 -NoAndroid -DryRun
#>
[CmdletBinding()]
param([switch] $NoAndroid, [switch] $NoExtras, [switch] $Video, [switch] $DryRun)
$ErrorActionPreference = 'Stop'

$CmdlineToolsUrl = 'https://dl.google.com/android/repository/commandlinetools-win-11076708_latest.zip'
$MsysPackages = 'mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-meson mingw-w64-ucrt-x86_64-ninja mingw-w64-ucrt-x86_64-nasm mingw-w64-ucrt-x86_64-pkgconf make diffutils'
$AndroidPackages = @('platform-tools', 'platforms;android-35', 'build-tools;35.0.0', 'cmake;3.22.1', 'ndk;27.0.12077973')
$Sdk26100 = 'Microsoft.VisualStudio.Component.Windows11SDK.26100'

function Step([string] $what) { Write-Host "== $what" -ForegroundColor Cyan }
function Run([string] $exe, [string[]] $argv) {
    Write-Host "   > $exe $($argv -join ' ')"
    if ($DryRun) { return }
    & $exe @argv
    if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) { throw "$exe failed (exit $LASTEXITCODE)" }
}
function Test-WingetPackage([string] $id) {
    $out = & winget list --id $id -e --accept-source-agreements 2>$null | Out-String
    return $out -match [regex]::Escape($id)
}
function Install-Winget([string] $id, [string[]] $extra = @()) {
    if (Test-WingetPackage $id) { Write-Host "   ok: $id is installed"; return }
    Run 'winget' (@('install', '--id', $id, '-e', '--accept-package-agreements', '--accept-source-agreements') + $extra)
}

# Adds components to the Visual Studio in $installPath. Its installer's --passive needs administrator
# rights, and it is a program with a window, which `&` would not wait for: started elevated, and waited for.
function Add-VsComponents([string] $installPath, [string[]] $components) {
    $setup = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\setup.exe'
    $argv = @('modify', '--installPath', "`"$installPath`"")
    foreach ($c in $components) { $argv += '--add'; $argv += $c }
    $argv += @('--includeRecommended', '--passive', '--norestart')
    Write-Host "   > $setup $($argv -join ' ')"
    Write-Host '     (Windows asks for administrator rights; close Visual Studio first)'
    if ($DryRun) { return }
    $p = Start-Process -FilePath $setup -ArgumentList $argv -Verb RunAs -Wait -PassThru
    if ($p.ExitCode -in 3010, 1641) { Write-Warning 'Visual Studio asks for a restart before its new components are used'; return }
    if ($p.ExitCode) { throw "the Visual Studio installer failed (exit $($p.ExitCode)); its logs are dd_*.log in $env:TEMP" }
    $now = @(& $vswhere -latest -products * -requires $components -property installationPath)
    if (-not ($now.Count -gt 0 -and $now[0])) {
        throw 'the components are not there yet: let the Visual Studio Installer finish if it is still open (or add them in it), then run this again'
    }
}

if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
    throw 'winget is not available: install "App Installer" from the Microsoft Store, then run this again.'
}

# ---- Git ------------------------------------------------------------------------------
Step 'Git (installs the rdil version an app''s Manifest.json names)'
if (Get-Command git -ErrorAction SilentlyContinue) { Write-Host "   ok: $((Get-Command git).Source)" }
else { Install-Winget 'Git.Git' }

# ---- MSVC build tools + Windows SDK -------------------------------------------------------
Step 'MSVC build tools and a Windows 11 SDK'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = if (Test-Path $vswhere) { & $vswhere -latest -products * -property installationPath } else { '' }
if ($vs) {
    Write-Host "   found: $vs"
    $tools = @(& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
    $sdk   = @(& $vswhere -latest -products * -requires $Sdk26100 -property installationPath)
    if ($tools.Count -gt 0 -and $tools[0] -and $sdk.Count -gt 0 -and $sdk[0]) {
        Write-Host '   ok: MSVC x64 and the Windows 11 SDK are there'
    } else {
        Add-VsComponents $vs @('Microsoft.VisualStudio.Component.VC.Tools.x86.x64', $Sdk26100)
    }
} else {
    $override = '--wait --passive --norestart --add Microsoft.VisualStudio.Workload.VCTools --add ' + $Sdk26100 + ' --includeRecommended'
    Install-Winget 'Microsoft.VisualStudio.2022.BuildTools' @('--override', $override)
}

# ---- rustup + the pinned toolchain --------------------------------------------------------
Step 'rustup and the pinned toolchain (rust-toolchain.toml)'
Install-Winget 'Rustlang.Rustup'
$rustup = Get-Command rustup -ErrorAction SilentlyContinue
if (-not $rustup) {
    $cand = Join-Path $env:USERPROFILE '.cargo\bin\rustup.exe'
    if (Test-Path $cand) { $rustup = $cand }
}
if ($rustup) {
    Push-Location $PSScriptRoot
    try {
        Write-Host "   > rustup toolchain install   (in ${PSScriptRoot}: the nightly, components and targets it pins)"
        if (-not $DryRun) {
            & $rustup toolchain install
            if ($LASTEXITCODE) { & $rustup show; if ($LASTEXITCODE) { throw 'rustup could not install the pinned toolchain' } }
        }
    } finally { Pop-Location }
} else {
    Write-Host '   open a new terminal (rustup on PATH), then run here: rustup toolchain install'
}

# ---- JDK + Android SDK ----------------------------------------------------------------
if (-not $NoAndroid) {
    Step 'JDK 17'
    Install-Winget 'EclipseAdoptium.Temurin.17.JDK'
    if (-not $env:JAVA_HOME) {
        $jdk = Get-ChildItem 'C:\Program Files\Eclipse Adoptium' -Directory -Filter 'jdk-17*' -ErrorAction SilentlyContinue |
            Sort-Object Name | Select-Object -Last 1
        if ($jdk) {
            Write-Host "   JAVA_HOME (user) = $($jdk.FullName)"
            if (-not $DryRun) { [Environment]::SetEnvironmentVariable('JAVA_HOME', $jdk.FullName, 'User') }
            $env:JAVA_HOME = $jdk.FullName
        } elseif (-not $DryRun) {
            Write-Warning 'JAVA_HOME is not set and no JDK 17 folder was found under C:\Program Files\Eclipse Adoptium; set it by hand.'
        }
    } else { Write-Host "   ok: JAVA_HOME = $env:JAVA_HOME" }

    Step 'Android SDK'
    $sdk = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android\Sdk' }
    $sm = Join-Path $sdk 'cmdline-tools\latest\bin\sdkmanager.bat'
    if (-not (Test-Path $sm)) {
        Write-Host "   the command-line tools -> $sdk\cmdline-tools\latest"
        if (-not $DryRun) {
            $tmp = Join-Path $env:TEMP ('cmdline-tools-' + [guid]::NewGuid().ToString('N'))
            New-Item -ItemType Directory -Force -Path $tmp | Out-Null
            $zip = Join-Path $tmp 'cmdline-tools.zip'
            Invoke-WebRequest -Uri $CmdlineToolsUrl -OutFile $zip -UseBasicParsing
            Expand-Archive -Path $zip -DestinationPath $tmp -Force
            New-Item -ItemType Directory -Force -Path (Join-Path $sdk 'cmdline-tools') | Out-Null
            Move-Item -Path (Join-Path $tmp 'cmdline-tools') -Destination (Join-Path $sdk 'cmdline-tools\latest')
            Remove-Item -Recurse -Force $tmp
        }
    } else { Write-Host "   ok: $sm" }
    Write-Host '   licences: accepted (sdkmanager --licenses)'
    if (-not $DryRun) {
        (("y`n") * 40) | & $sm "--sdk_root=$sdk" --licenses | Out-Null
    }
    Run $sm (@("--sdk_root=$sdk") + $AndroidPackages)
}

# ---- MSYS2 (-Video) ------------------------------------------------------------------
if ($Video) {
    Step 'MSYS2 and its UCRT64 build tools (FFmpeg, built once by the first app with video)'
    $msys = if ($env:RDIL_MSYS2_DIR) { $env:RDIL_MSYS2_DIR } else { 'C:\msys64' }
    $bash = Join-Path $msys 'usr\bin\bash.exe'
    if (Test-Path $bash) { Write-Host "   ok: $msys" }
    elseif ($env:RDIL_MSYS2_DIR) { throw "RDIL_MSYS2_DIR is $msys, which has no usr\bin\bash.exe" }
    else { Install-Winget 'MSYS2.MSYS2' }
    if ((Test-Path $bash) -or $DryRun) {
        # twice: the first may update pacman and MSYS2's core, and stop there
        Write-Host "   > $bash -lc 'pacman -Syu --noconfirm'   (twice)"
        if (-not $DryRun) { foreach ($i in 1, 2) { & $bash -lc 'pacman -Syu --noconfirm' } }
        Run $bash @('-lc', "pacman -S --needed --noconfirm $MsysPackages")
    } else {
        Write-Warning "MSYS2 is not at $msys after its install; install it there, then run this again with -Video"
    }
}

# ---- Python ---------------------------------------------------------------------------
if (-not $NoExtras) {
    Step 'Python 3 and Pillow (helper scripts, some test suites)'
    Install-Winget 'Python.Python.3.12'
    $py = Get-Command py -ErrorAction SilentlyContinue
    if ($py) { Run 'py' @('-3', '-m', 'pip', 'install', '--user', '--upgrade', 'pillow') }
    else { Write-Host '   open a new terminal, then: py -3 -m pip install --user pillow' }
}

Write-Host ''
Write-Host 'Done. Open a new terminal (PATH, JAVA_HOME), then check with:' -ForegroundColor Green
Write-Host '   .\build.ps1 -Platform windows samples\demo'
if (-not $NoAndroid) { Write-Host '   .\build.ps1 samples\demo' }
if ($Video) { Write-Host 'The first app with video builds FFmpeg once (several minutes).' }
Write-Host 'dil2rdil (converting a DIL app) needs more: dil2rdil\fetch-libclang.ps1 and a DIL checkout.'
