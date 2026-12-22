@echo off
:: Builds an rdil app and installs + launches it on the attached device, given its folder: a
:: path, relative to the current folder or full (the folder holds the app's Cargo.toml).
:: Nothing is looked up by name. A thin wrapper around build.ps1 -Install -- see its header.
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
:: This script's own folder.
set "ROOT=%~dp0"

if "%~1"=="" call :usage & exit /b 1
if "%~1"=="/?" call :usage & exit /b 0
for %%h in (-h -help --help) do if /i "%~1"=="%%h" call :usage & exit /b 0

:: The options are the rest of the command line as it was typed: `shift` and %1 would split
:: -Features a,b at its comma.
set "APP=%~1"
set TOKEN=%1
set RAW=%*
set "SERIAL="
set "SERIALTOKEN="
set "SECOND=%~2"
if not defined SECOND goto noserial
if "%SECOND:~0,1%"=="-" goto noserial
set "SERIAL=%SECOND%"
set SERIALTOKEN=%2
:noserial

if not exist "%APP%\Cargo.toml" (
    echo deploy.bat: "%APP%" is not an app folder ^(no Cargo.toml there^). Give the app's folder
    echo as a path, relative to the current folder or full. deploy.bat --help says more.
    exit /b 1
)
:: (with "\." so that a trailing backslash is dropped: before a quote it would escape it)
for %%p in ("%APP%\.") do set "PROJECT=%%~fp"

setlocal EnableDelayedExpansion
set "REST=!RAW:*%TOKEN%=!"
if not defined SERIAL goto run
set "REST=!REST:*%SERIALTOKEN%=!"
set REST=-Serial "!SERIAL!" !REST!
:run
powershell -NoProfile -ExecutionPolicy Bypass -File "!ROOT!build.ps1" -Project "!PROJECT!" -Install !REST!
exit /b %ERRORLEVEL%

:usage
echo Usage: deploy.bat ^<path\to\app^> [serial] [build.ps1 options...]
echo.
echo   the app's folder (it holds its Cargo.toml), relative to the current folder or full:
echo   samples\demo, ..\myapp, D:\work\myapp
echo   serial is a device id from `adb devices`, e.g. emulator-5554
echo.
echo   The options: powershell -Command "Get-Help '%ROOT%build.ps1' -Detailed"
exit /b 0
