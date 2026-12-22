@echo off
:: Builds every rdil app for Windows. Thin wrapper around build-all-windows.ps1; any options are
:: passed through to each build.ps1 call.
::
:: Usage:
::   build-all-windows.bat [build.ps1 options...]

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-all-windows.ps1" %*
exit /b %ERRORLEVEL%
