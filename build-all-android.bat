@echo off
:: Builds every rdil app for Android. Thin wrapper around build-all-android.ps1; any options are
:: passed through to each build.ps1 call.
::
:: Usage:
::   build-all-android.bat [build.ps1 options...]

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-all-android.ps1" %*
exit /b %ERRORLEVEL%
