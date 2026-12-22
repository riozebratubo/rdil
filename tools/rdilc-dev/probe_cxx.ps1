# Does the C++ that dilc writes for a probe compile? probes.sh only asks whether dilc ACCEPTS a
# probe; a few sources pass dilc's checks and then fail in the C++ compiler, which makes them
# DIL bugs, not gaps of rdilc. Compiles (no link) dilc's output for each probe named.
#
#   pwsh tools/rdilc-dev/probe_cxx.ps1 views_17_create_table views_18_create_pathview
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Probes)
$ErrorActionPreference = 'Stop'
$rust = Resolve-Path (Join-Path $PSScriptRoot '..\..')
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$dilc = Join-Path $repo 'build\dilc\bin\dilc.exe'
$out  = Join-Path $rust 'target\emit-probe\probe-cxx'
New-Item -ItemType Directory -Force $out | Out-Null
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -property installationPath
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
foreach ($p in $Probes) {
    $src = Join-Path $rust "tools\rdilc-dev\probes\$p.dil"
    $dir = Join-Path $out $p
    if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
    New-Item -ItemType Directory -Force $dir | Out-Null
    $said = & $dilc $src -o $dir --namespace ui_probe 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { "$p`: dilc refuses: $($said | Select-Object -First 1)"; continue }
    $cpp = Get-ChildItem $dir -Filter *.cpp | Select-Object -First 1
    $log = cmd /c "`"$vcvars`" >nul 2>&1 && cl /nologo /c /std:c++20 /EHsc /DNOMINMAX /D_CRT_SECURE_NO_WARNINGS /I`"$repo`" /I`"$dir`" /Fo`"$dir\\`" `"$($cpp.FullName)`"" 2>&1 | ForEach-Object { "$_" }
    $errs = @($log | Where-Object { $_ -match ': error ' })
    if ($errs.Count -eq 0) { "$p`: dilc's C++ compiles" }
    else { "$p`: dilc's C++ does NOT compile ($($errs.Count) errors): $(($errs[0] -replace '^.*\\','') )" }
}
