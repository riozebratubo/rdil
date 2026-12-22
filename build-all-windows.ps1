<#
.SYNOPSIS
    Builds every rdil app for Windows: tools\build-all.ps1 -Platform windows (DIL's build-all-windows.ps1).
    Any further arguments are passed through to every build.ps1 call.

.EXAMPLE
    .\build-all-windows.ps1
    .\build-all-windows.ps1 -Clean
#>
& (Join-Path $PSScriptRoot 'tools\build-all.ps1') -Platform windows @args
exit $LASTEXITCODE
