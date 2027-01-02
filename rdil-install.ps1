<#
.SYNOPSIS
    Installs an rdil version: the tree of the git tag of that name, with its rdilc built,
    under C:\RDIL\<version> (DIL's dil-install.ps1).

.DESCRIPTION
    A thin wrapper around tools\rdil-install (DECISIONS.md D76), which does the work -- and which
    build.ps1 runs on its own when an app's Manifest.json names a version not installed yet, so
    this is only needed to install ahead of time, reinstall, or look. RDIL_VERSIONS.md has the
    rules.

    The tag is the bare version ("1.0.0", never "v1.0.0") in this repository (RDIL_INSTALL_REPO
    names another). The folder is $env:RDIL_HOME\<version> when RDIL_HOME is set, else
    C:\RDIL\<version>:

        rust\             the tree at the tag
        dil\              dil/ at the tag, for an older tag that had one
        bin\rdilc.exe     that version's rdilc
        target\           the cargo target folder every app on the version shares
        installed.txt     written last; a folder without it is installed again from scratch

.EXAMPLE
    .\rdil-install.ps1 1.0.0.7
    .\rdil-install.ps1 1.0.0.7 -Force
    .\rdil-install.ps1 1.*          # a selector: the newest 1.x.x.x
    .\rdil-install.ps1 1.0.0.7 -GitHub   # the tag of rdil's GitHub repository, not this one's
    .\rdil-install.ps1 1.0.0.8 -Local    # this checkout's files, as they are, as 1.0.0.8
    .\rdil-install.ps1 -List
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)] [string] $Version,
    [switch] $Force,
    [switch] $List,
    # From rdil's GitHub repository (RDIL_GITHUB_REPO names another), whatever tags are here.
    [switch] $GitHub,
    # The working tree, uncommitted changes and new files included; no tag is needed.
    [switch] $Local,
    # Where versions go; the default is $env:RDIL_HOME, else C:\RDIL.
    [string] $RdilHome
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'tools\rdil-install\use.ps1')

$a = @()
if ($RdilHome) { $a += @('--home', $RdilHome) }
try {
    if ($List) {
        Invoke-RdilInstall @a list | ForEach-Object { Write-Host $_ }
    } else {
        if (-not $Version) { throw 'usage: .\rdil-install.ps1 <version> [-GitHub | -Local] [-Force] [-RdilHome <dir>]   or   .\rdil-install.ps1 -List' }
        if ($Force) { $a += '--force' }
        if ($GitHub) { $a += '--github' }
        if ($Local) { $a += '--local' }
        Invoke-RdilInstall @a install $Version | ForEach-Object { Write-Host $_ }
    }
} catch {
    Write-Host "$_"
    exit 1
}
exit 0
