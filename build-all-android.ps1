<#
.SYNOPSIS
    Builds every rdil app for Android: tools\build-all.ps1 -Platform android (DIL's build-all-android.ps1).
    Any further arguments are passed through to every build.ps1 call.

.EXAMPLE
    .\build-all-android.ps1
    .\build-all-android.ps1 -Clean
#>
& (Join-Path $PSScriptRoot 'tools\build-all.ps1') -Platform android @args
exit $LASTEXITCODE
