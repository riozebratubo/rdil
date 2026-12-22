<#
.SYNOPSIS
    Builds every rdil app for one platform (build-all-windows.ps1 and build-all-android.ps1 are
    this with -Platform given; DIL's build-all-*.ps1).

.DESCRIPTION
    The apps are tools\rdil-apps.ps1's: every project under samples\ (and -AppsDir, when given) whose
    Manifest.json lists the platform (or, with no list, that has the platform's own manifest),
    once more per variant it has a platform manifest for.
    Each is built by build.ps1 -Project <dir> -LocalRdil (the working tree, as DIL's build-all
    passes -LocalDil). A failed app does not stop the rest; a table at the end, and exit code 1
    if anything failed.

    Any further arguments are passed through to every build.ps1 call.
#>
# -AppsDir: a folder of more apps to build after the samples; -AppsOnly: only those
# (an apps folder's own build-all scripts pass both).
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory)] [ValidateSet('windows', 'android')] [string] $Platform,
    [string] $AppsDir = '',
    [switch] $AppsOnly,
    # build.ps1's own options
    [Parameter(ValueFromRemainingArguments)] [object[]] $BuildOptions = @()
)

# build.ps1's options by name, to splat: "-Name value", or "-Name" alone for a switch.
$extra = @{}
for ($i = 0; $i -lt $BuildOptions.Count; ++$i) {
    if ("$($BuildOptions[$i])" -notmatch '^-([A-Za-z]\w*):?$') { throw "build-all: $($BuildOptions[$i]) is not an option (they are passed to build.ps1 as -Name or -Name value)" }
    $name = $Matches[1]
    $value = $true
    if ($i + 1 -lt $BuildOptions.Count -and "$($BuildOptions[$i + 1])" -notmatch '^-[A-Za-z]') {
        $value = $BuildOptions[++$i]
        if ("$value" -in 'True', 'False') { $value = "$value" -eq 'True' }
    }
    $extra[$name] = $value
}
# -Debug is CmdletBinding's common parameter, so it never reaches $BuildOptions
if ($PSBoundParameters.ContainsKey('Debug')) { $extra['Debug'] = [bool]$PSBoundParameters['Debug'] }
$DebugPreference = 'SilentlyContinue'

$rust = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$build = Join-Path $rust 'build.ps1'
. (Join-Path $PSScriptRoot 'rdil-apps.ps1')
$builds = @(Find-RdilApps $rust $Platform $AppsDir -AppsOnly:$AppsOnly)

$results = @()
foreach ($b in $builds) {
    $about = ''
    $mf = Join-Path $b.Dir 'Manifest.json'
    if (Test-Path $mf) {
        try { $j = Get-Content $mf -Raw -Encoding UTF8 | ConvertFrom-Json; if ($j.name) { $about = "   $($j.name) $($j.version)" } } catch { }
    }
    Write-Host "=== $($b.Name) [$Platform]$about ===" -ForegroundColor Cyan
    $buildArgs = @{ Project = $b.Dir; Platform = $Platform; LocalRdil = $true }
    if ($b.Variant) { $buildArgs['Variant'] = $b.Variant }
    foreach ($k in $extra.Keys) { $buildArgs[$k] = $extra[$k] }
    $ok = $true
    $why = ''
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        $global:LASTEXITCODE = 0
        & $build @buildArgs
        if ($LASTEXITCODE) { $ok = $false; $why = "exit $LASTEXITCODE" }
    } catch {
        $ok = $false
        $why = "$_"
    }
    $results += [pscustomobject]@{
        App    = $b.Name
        Result = if ($ok) { 'ok' } else { "FAILED $why" }
        Time   = '{0:mm\:ss}' -f $sw.Elapsed
    }
    Write-Host ''
}

$results | Format-Table -AutoSize | Out-String -Width 400 | Write-Host
if (@($results | Where-Object { $_.Result -ne 'ok' }).Count) { exit 1 }
exit 0
