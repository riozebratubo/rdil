@echo off
:: Builds the rdil command-line tool (tools\rdil-cli) and puts it here, as rdil.exe.
:: Thin wrapper around update-rdil-cli.ps1; options are passed through.
::
:: Usage:
::   update-rdil-cli.bat [-Clean]
::
:: On Linux and macOS: ./update-rdil-cli.sh

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0update-rdil-cli.ps1" %*
exit /b %ERRORLEVEL%
