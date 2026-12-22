@echo off
:: Builds an rdil app (for Android unless -Platform windows) given its folder: a path, relative to
:: the current folder or full (the folder holds the app's Cargo.toml). Nothing is looked up by
:: name. A thin wrapper around build.ps1 -- see its header (DIL's build.bat).
::
:: Usage:
::   build.bat <path\to\app> [build.ps1 options...]
::
:: Examples:
::   build.bat samples\blank -Install
::   build.bat samples\multiwin -Platform windows -HybridCrt
::   build.bat ..\myapp -Platform windows -LocalRdil
::   build.bat D:\work\myapp -Platform windows -LocalRdil

setlocal
:: This script's own folder, taken before any `shift` (shift moves %0 too).
set "ROOT=%~dp0"

if "%~1"=="" (
    echo Usage: build.bat ^<path\to\app^> [build.ps1 options...]
    echo.
    echo   the app's folder ^(it holds its Cargo.toml^), relative to the current folder
    echo   or full: samples\blank, ..\myapp, D:\work\myapp
    exit /b 1
)

set "APP=%~1"
shift
set "REST="
:collect
if "%~1"=="" goto donecollect
set "REST=%REST% %1"
shift
goto collect
:donecollect

if not exist "%APP%\Cargo.toml" (
    echo build.bat: "%APP%" is not an app folder ^(no Cargo.toml there^). Give the app's folder
    echo as a path, relative to the current folder or full.
    exit /b 1
)
for %%p in ("%APP%") do set "PROJECT=%%~fp"

powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%build.ps1" -Project "%PROJECT%" %REST%
exit /b %ERRORLEVEL%
