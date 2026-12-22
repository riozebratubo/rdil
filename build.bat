@echo off
:: Builds an rdil app given its folder: a path, relative to the current folder or full (the
:: folder holds the app's Cargo.toml). Nothing is looked up by name. A thin wrapper around
:: build.ps1 -- see its header for what the build does.
::
:: Usage:
::   build.bat <path\to\app> [build.ps1 options...]
::
:: Examples:
::   build.bat samples\blank -Install
::   build.bat samples\multiwin -Platform windows -HybridCrt
::   build.bat ..\myapp -Platform windows -LocalRdil
::
:: Android unless -Platform windows.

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

if not exist "%APP%\Cargo.toml" (
    echo build.bat: "%APP%" is not an app folder ^(no Cargo.toml there^). Give the app's folder
    echo as a path, relative to the current folder or full. build.bat --help says more.
    exit /b 1
)
:: (with "\." so that a trailing backslash is dropped: before a quote it would escape it)
for %%p in ("%APP%\.") do set "PROJECT=%%~fp"

setlocal EnableDelayedExpansion
set "REST=!RAW:*%TOKEN%=!"
powershell -NoProfile -ExecutionPolicy Bypass -File "!ROOT!build.ps1" -Project "!PROJECT!" !REST!
exit /b %ERRORLEVEL%

:usage
echo Usage: build.bat ^<path\to\app^> [build.ps1 options...]
echo.
echo   the app's folder (it holds its Cargo.toml), relative to the current folder or full:
echo   samples\demo, ..\myapp, D:\work\myapp
echo.
echo   The options: powershell -Command "Get-Help '%ROOT%build.ps1' -Detailed"
exit /b 0
