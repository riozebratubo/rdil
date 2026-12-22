# The vtable slots of COM interfaces, as the compiler lays them out: what rdil-sys's
# hand-written bindings (dwrite.rs, wic.rs, d3d11.rs) take their slot numbers from, so none
# is written from memory.
#   .\layout.ps1 -Headers d3d11_1.h,dxgi1_2.h -Interfaces ID3D11Device,IDXGISwapChain1 [-Out file.txt]
# Prints "<slot> <Interface>::<Method>" for each interface, base methods included.
param([Parameter(Mandatory)][string[]]$Headers, [Parameter(Mandatory)][string[]]$Interfaces, [string]$Out)
$ErrorActionPreference = 'Stop'
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
$tmp = Join-Path ([IO.Path]::GetTempPath()) "rdil-com-layout-$PID"
New-Item -ItemType Directory -Force $tmp | Out-Null
$cpp = Join-Path $tmp 'l.cpp'
$src = @('#define NOMINMAX', '#include <windows.h>') + ($Headers | ForEach-Object { "#include <$_>" })
$args2 = ($Interfaces | ForEach-Object { "$_* p$_" }) -join ', '
$src += "void* use($args2) { return 0; }"
$src | Set-Content -Encoding ascii $cpp
$lines = foreach ($c in $Interfaces) {
    "== $c"
    $on = $false
    cmd /c "`"$vcvars`" >nul 2>nul && cl /nologo /c /Fo`"$tmp\l.obj`" /d1reportSingleClassLayout$c `"$cpp`"" | ForEach-Object {
        if ($_ -match "^$c::\`$vftable@") { $on = $true }
        elseif ($on -and $_ -match '^\s*$') { $on = $false }
        elseif ($on -and $_ -match '^\s*(\d+)\s*\|\s*&(\S+)') { "$($Matches[1]) $($Matches[2])" }
    }
}
Remove-Item -Recurse -Force $tmp
if ($Out) { $lines | Set-Content -Encoding utf8NoBOM $Out } else { $lines }
