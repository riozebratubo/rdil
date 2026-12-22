@echo off
:: Builds an rdil app and installs + launches it on the attached device, given its folder: a path,
:: relative to the current folder or full (the folder holds the app's Cargo.toml). Nothing is
:: looked up by name. A thin wrapper around build.ps1 -Install (DIL's deploy.bat) -- see
:: build.ps1's header.
::
:: Usage:
::   deploy.bat <path\to\app> [serial] [build.ps1 options...]
::
:: The second argument is taken as the device's serial (as `adb devices` prints it) when it does
:: not start with "-". Needed only when more than one device or emulator is attached.
::
:: Examples:
::   deploy.bat samples\blank
::   deploy.bat samples\blank emulator-5554
::   deploy.bat samples\notes -Abi armeabi-v7a

setlocal
:: This script's own folder, taken before any `shift` (shift moves %0 too).
set "ROOT=%~dp0"

if "%~1"=="" (
    echo Usage: deploy.bat ^<path\to\app^> [serial] [build.ps1 options...]
    echo.
    echo   the app's folder ^(it holds its Cargo.toml^), relative to the current folder
    echo   or full: samples\blank, ..\myapp
    echo   serial is a device id from `adb devices`, e.g. emulator-5554
    exit /b 1
)

set "APP=%~1"
shift

set "SERIAL="
set "FIRST=%~1"
if not "%FIRST%"=="" if not "%FIRST:~0,1%"=="-" (
    set "SERIAL=%FIRST%"
    shift
)

set "REST="
:collect
if "%~1"=="" goto donecollect
set "REST=%REST% %1"
shift
goto collect
:donecollect

if not exist "%APP%\Cargo.toml" (
    echo deploy.bat: "%APP%" is not an app folder ^(no Cargo.toml there^). Give the app's folder
    echo as a path, relative to the current folder or full.
    exit /b 1
)
for %%p in ("%APP%") do set "PROJECT=%%~fp"

if defined SERIAL (
    powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%build.ps1" -Project "%PROJECT%" -Install -Serial "%SERIAL%" %REST%
) else (
    powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%build.ps1" -Project "%PROJECT%" -Install %REST%
)
exit /b %ERRORLEVEL%
