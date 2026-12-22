<#
.SYNOPSIS
  Puts libclang (LLVM 21.1.8) where dil2rdil looks for it: third_party/libclang.

.DESCRIPTION
  dil2rdil reads C++ through libclang (D77). This takes libclang.dll, the clang-c headers
  and clang's own include folder (stddef.h and the intrinsics, which every parse needs) out
  of LLVM's Windows release -- the same tarball DIL's debugger fetch keeps in
  dil/third_party/lldb-download, used from there when it is present, downloaded otherwise.
  Fetched, not vendored: the folder is in .gitignore.

  dil2rdil also takes RDIL_LIBCLANG=<folder holding bin\libclang.dll>.
#>
param([switch]$Force)

$ErrorActionPreference = 'Stop'
$ver  = '21.1.8'
$name = "clang+llvm-$ver-x86_64-pc-windows-msvc"
$rust = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $rust 'third_party\libclang'

if ((Test-Path (Join-Path $dest 'bin\libclang.dll')) -and -not $Force) {
    Write-Host "already there: $dest"
    exit 0
}

$dilDl = Join-Path (if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }) 'dil\third_party\lldb-download'
$tarball = Join-Path $dilDl "$name.tar.xz"
if (-not (Test-Path $tarball)) {
    $dl = Join-Path $rust 'third_party\lldb-download'
    New-Item -ItemType Directory -Force $dl | Out-Null
    $tarball = Join-Path $dl "$name.tar.xz"
    if (-not (Test-Path $tarball)) {
        $url = "https://github.com/llvm/llvm-project/releases/download/llvmorg-$ver/$name.tar.xz"
        Write-Host "downloading $url"
        & curl.exe -L --fail -o "$tarball.part" $url
        if ($LASTEXITCODE -ne 0) { throw "download failed" }
        Move-Item -Force "$tarball.part" $tarball
    }
}

New-Item -ItemType Directory -Force $dest | Out-Null
# Windows' own tar.exe (bsdtar) reads .xz
& "$env:SystemRoot\System32\tar.exe" -xJf $tarball -C $dest --strip-components=1 `
    "$name/bin/libclang.dll" "$name/include/clang-c" "$name/lib/clang"
if ($LASTEXITCODE -ne 0) { throw "tar failed" }
# the sanitizer runtimes are not wanted, only lib/clang/<v>/include
Get-ChildItem (Join-Path $dest 'lib\clang') -Directory | ForEach-Object {
    foreach ($sub in 'lib', 'share') {
        $p = Join-Path $_.FullName $sub
        if (Test-Path $p) { Remove-Item -Recurse -Force $p }
    }
}
Set-Content -NoNewline (Join-Path $dest 'VERSION') $ver
Write-Host "libclang $ver in $dest"
