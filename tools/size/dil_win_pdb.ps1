<#
.SYNOPSIS
    Builds a DIL app for Windows as it ships, plus a PDB and a linker map, into a scratch build
    folder: DIL's side of tools/size/shapes.py --dil --map on x86-64 (DECISIONS D90).

.DESCRIPTION
    The configure tools\windows\build-windows.ps1 runs (clang-cl, MinSizeRel, -Oz, full LTO),
    with DIL's own DIL_WINDOWS_SYMBOLS=ON (/Z7 and /DEBUG:FULL; the code is the shipped code)
    and /MAP. Into build\win64-<name>-sizepdb; out\ is not touched. Prints the exe, its map and
    its PDB.

.EXAMPLE
    .\rdil\tools\size\dil_win_pdb.ps1 -Project <DIL app folder>   # relative to the folder holding dil and rdil
#>
param([Parameter(Mandatory)] [string] $Project, [switch] $Clean)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$projectDir = (Resolve-Path (Join-Path $root $Project)).Path
$name = Split-Path $projectDir -Leaf
$build = Join-Path $root "build\win64-$name-sizepdb"
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products * -property installationPath
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
$cmake = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe'
$ninja = Join-Path $vs 'Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja\ninja.exe'
$llvm = Join-Path $vs 'VC\Tools\Llvm\x64\bin'
$toolchain = Join-Path $root 'dil\cmake\windows-clang-cl.cmake'
$map = Join-Path $build "$name.map"
if ($Clean -and (Test-Path $build)) { Remove-Item $build -Recurse -Force }
New-Item -ItemType Directory -Force $build | Out-Null
$bat = Join-Path $build 'build-sizepdb.bat'
Set-Content -Path $bat -Encoding ASCII -Value @(
    '@echo off',
    "call `"$vcvars`" >nul 2>&1",
    'if errorlevel 1 exit /b 1',
    ("`"$cmake`" -S `"$projectDir`" -B `"$build`" -G Ninja -DCMAKE_MAKE_PROGRAM=`"$ninja`" " +
        "-DCMAKE_TOOLCHAIN_FILE=`"$toolchain`" -DDIL_PLATFORM=windows -DDIL_LLVM_BIN=`"$llvm`" " +
        "-DDIL_APP_VARIANT=`"`" -DCMAKE_BUILD_TYPE=MinSizeRel -DDIL_DEBUG=OFF -DDIL_LOCAL=ON " +
        "-DDIL_WINDOWS_OPENGL=OFF -DDIL_WINDOWS_SYMBOLS=ON `"-DCMAKE_EXE_LINKER_FLAGS=/MAP:$map`""),
    'if errorlevel 1 exit /b 2',
    "`"$cmake`" --build `"$build`"",
    'if errorlevel 1 exit /b 3')
$log = Join-Path $build 'build-sizepdb.log'
& cmd.exe /c "`"$bat`" > `"$log`" 2>&1"
if ($LASTEXITCODE) {
    Get-Content $log | Select-String 'error|FAILED' | Select-Object -First 30 | ForEach-Object { $_.Line }
    throw "build failed ($LASTEXITCODE): $log"
}
Get-ChildItem $build -Filter *.exe | Where-Object { $_.Name -notmatch '^(CMake|dilc)' } | Select-Object FullName, Length
Get-ChildItem $build -Filter *.pdb | Select-Object FullName, Length
$map
