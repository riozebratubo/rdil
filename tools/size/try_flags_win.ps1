<#
.SYNOPSIS
    Builds an app's Windows exe as it ships, with MSVC's C, another linker or extra flags, and
    prints its size and its sections: one row of a flag experiment (try_flags.ps1's sibling).

.DESCRIPTION
    build.ps1 itself, with RUSTFLAGS / RDIL_CLANG_CL set around it, into
    target\size-out\<Label>; the linker's map is kept in target\maps\<Label>-<package>.map for
    winmap.py and shapes.py. A change of RustFlags or -Lld rebuilds every crate and the standard
    library; a change of the C compiler only the C crates.

.EXAMPLE
    .\tools\size\try_flags_win.ps1 -Project ..\myapp -Label base
    .\tools\size\try_flags_win.ps1 -Project ..\myapp -Label msvc -Msvc
    .\tools\size\try_flags_win.ps1 -Project ..\myapp -Label lld -Lld
#>
param([Parameter(Mandatory)] [string] $Project, [Parameter(Mandatory)] [string] $Label, [string] $RustFlags = '',
      [switch] $Msvc, [switch] $Lld)
$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$llvm = Join-Path (& $vswhere -latest -products * -property installationPath) 'VC\Tools\Llvm\x64\bin'
$maps = Join-Path $rust 'target\maps'
New-Item -ItemType Directory -Force $maps | Out-Null
$names = 'RUSTFLAGS', 'RDIL_CLANG_CL', 'CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER'
$was = @{}; foreach ($n in $names) { $was[$n] = [Environment]::GetEnvironmentVariable($n) }
$map = Join-Path $maps 'link.map'
$began = Get-Date
try {
    $env:RUSTFLAGS = "-Clink-arg=/MAP:$map $RustFlags".Trim()
    if ($Msvc) { $env:RDIL_CLANG_CL = 'off' }
    if ($Lld) { $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = Join-Path $llvm 'lld-link.exe' }
    $said = & (Join-Path $rust 'build.ps1') -Project (Resolve-Path $Project).Path -Platform windows -LocalRdil -OutDir "target\size-out\$Label" *>&1 | ForEach-Object { "$_" }
} catch { $said | Select-Object -Last 30; throw } finally {
    # (an unset one is removed: .NET would set it to "", which cargo takes for a linker's name)
    foreach ($n in $names) { if ($null -eq $was[$n]) { Remove-Item "env:$n" -ErrorAction Ignore } else { Set-Item "env:$n" $was[$n] } }
}
$folder = ($said -match '^-> ')[-1].Substring(3)
$exe = Get-ChildItem $folder -Filter *.exe | Select-Object -First 1
Copy-Item $map (Join-Path $maps "$Label-$($exe.BaseName).map") -Force
$secs = & (Join-Path $llvm 'llvm-size.exe') -A $exe.FullName 2>$null | Where-Object { $_ -match '^\.\w+\s+\d' } | ForEach-Object { ($_ -split '\s+')[0..1] -join ' ' }
"{0,-12} {1,-18} {2,10:N0}  {3}  ({4} s)" -f $Label, $exe.BaseName, $exe.Length, ($secs -join '  '), [int]((Get-Date) - $began).TotalSeconds
