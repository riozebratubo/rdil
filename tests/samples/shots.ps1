<#
.SYNOPSIS
  R18's picture check of the samples: each rdil sample's first settled frame next to DIL's.

.DESCRIPTION
  For each name: builds samples\<name> (release, Windows) and, with -BuildDil or when
  it is missing, DIL's samples\<name> into the repo's out\; then runs both with
  `--shot <bmp> --shot-frames <n>` and compares the two pictures (tools\macos\bmpdiff.py).
  The pictures go to build\sample-shots\<name>.{dil,rdil}.bmp. A sample passes when the
  two are identical; -Allow names samples whose difference is known (a clock, a random
  seed) and only reported.

    .\tests\samples\shots.ps1 -Only api,notes
    .\tests\samples\shots.ps1 -Only fetch -BuildDil -Frames 60
    .\tests\samples\shots.ps1 -Only api -NoBuild        # the last builds again
#>
param(
    [string[]] $Only = @(),
    [switch] $BuildDil,
    [switch] $NoBuild,
    [int] $Frames = 14,
    [string[]] $Allow = @(),
    [string[]] $More = @()
)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$repo = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$work = Join-Path $rust 'build\sample-shots'
New-Item -ItemType Directory -Force $work | Out-Null

$names = $Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ }
$Allow = @($Allow | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if ($names.Count -eq 0) { throw 'name the samples: -Only a,b' }

function Find-Exe($dir) {
    if (-not (Test-Path $dir)) { return $null }
    $e = Get-ChildItem $dir -Filter *.exe | Where-Object { $_.Name -notlike '*crashpad*' } | Select-Object -First 1
    if ($e) { return $e.FullName } else { return $null }
}

function Shot($exe, $path) {
    Remove-Item $path -ErrorAction SilentlyContinue
    $p = Start-Process $exe -ArgumentList (@('--shot', $path, '--shot-frames', "$Frames") + $More) -PassThru -WorkingDirectory (Split-Path $exe)
    if (-not $p.WaitForExit(120000)) { $p.Kill(); return $false }
    return (Test-Path $path)
}

$fail = 0
foreach ($n in $names) {
    if (-not $NoBuild) {
        $log = try { & (Join-Path $rust 'build.ps1') -Project (Join-Path $rust "samples\$n") -Platform windows *>&1 | Out-String } catch { "$_" }
        Set-Content -Path (Join-Path $work "$n.rdil-build.log") -Value $log
        if ($log -match 'cargo build -p \S+ failed') { Remove-Item -Recurse -Force (Join-Path $rust "out\$n-win64") -ErrorAction SilentlyContinue }
    }
    $rdil = Find-Exe (Join-Path $rust "out\$n-win64")
    $dil = Find-Exe (Join-Path $repo "out\$n-win64")
    if ($BuildDil -or -not $dil) {
        Push-Location $repo
        try {
            $log = & (Join-Path $repo 'build.ps1') -Project (Join-Path $repo "samples\$n") -Platform windows *>&1 | Out-String
            Set-Content -Path (Join-Path $work "$n.dil-build.log") -Value $log
        } finally { Pop-Location }
        $dil = Find-Exe (Join-Path $repo "out\$n-win64")
    }
    if (-not $rdil -or -not $dil) { Write-Host ("{0,-18} NOT BUILT (rdil {1}, DIL {2})" -f $n, [bool]$rdil, [bool]$dil); $fail++; continue }
    $a = Join-Path $work "$n.dil.bmp"
    $b = Join-Path $work "$n.rdil.bmp"
    $okA = Shot $dil $a
    $okB = Shot $rdil $b
    if (-not ($okA -and $okB)) { Write-Host ("{0,-18} NO SHOT (DIL {1}, rdil {2})" -f $n, $okA, $okB); $fail++; continue }
    $r = & python -I (Join-Path $rust 'tools\macos\bmpdiff.py') $a $b 2>&1 | Out-String
    $same = $r.Trim() -eq 'identical'
    $tag = if ($same) { 'identical' } elseif ($Allow -contains $n) { 'differs (allowed)' } else { 'DIFFERS' }
    Write-Host ("{0,-18} {1}" -f $n, $tag)
    if (-not $same) {
        $r.Trim().Split("`n") | Select-Object -First 4 | ForEach-Object { Write-Host "    $_" }
        if ($Allow -notcontains $n) { $fail++ }
    }
}
Write-Host ("{0} samples, {1} failed" -f $names.Count, $fail)
if ($fail -gt 0) { exit 1 }
