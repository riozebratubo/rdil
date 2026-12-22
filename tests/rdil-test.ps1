<#
.SYNOPSIS
    One entry point for every rdil-test suite in the workspace (DIL's tests\dil-test.ps1).

.DESCRIPTION
    Finds every test program of the workspace that runs on rdil-test (a [[test]] with
    `harness = false` in a crate's Cargo.toml: found, not a hand-kept list), builds them
    all once with cargo (one shared build, so no suite rebuilds what another needs), and
    runs each as its own process. One table at the end, one process exit code: the number
    of suites that failed.

    Everything else `cargo test` runs -- the crates' own unit tests and the test programs
    on Rust's harness (rdil-test's selftest among them) -- is one more suite, "cargo".

.EXAMPLE
    .\tests\rdil-test.ps1
    .\tests\rdil-test.ps1 -Filter text
    .\tests\rdil-test.ps1 -Suites rdil-text/date_modern,rdil-test/selftest
    .\tests\rdil-test.ps1 -Suites rdil-text/text_strings -Test graphemes
    .\tests\rdil-test.ps1 -Features rdil-test/grab -Jobs 6 -Verbose

.NOTES
    Suites run side by side (-Jobs caps how many; by default one per core, at most 8), each
    with its output in target\rt-logs\<suite>.log; the console gets one line per finished
    suite, the tail of the log for a failure, and the totals. The suites that took longest
    last time start first, so the run ends when the longest one does. -Verbose then runs
    each failed suite again, alone and in the foreground, with its whole output on the
    console: a suite that passes alone but failed beside the others is a clash between
    suites, not a bug in the code under test.

    Running on a device is rdil-test-device.ps1's (with the Android host, R10).
#>
[CmdletBinding()]
param(
    # A substring against each suite's name (<crate>/<test>): which suites run.
    [string] $Filter,

    # Handed to every suite's own command line as its test filter: which of its tests run.
    [string] $Test,

    # Restrict to these suites (<crate>/<test>, or "cargo").
    [string[]] $Suites,

    # Cargo features to build with (as cargo's --features takes them).
    [string] $Features,

    # Build in release (the profile the size and speed numbers are taken in).
    [switch] $Release,

    # How many suites run at the same time. -1: one per core, at most 8. 1 runs them one
    # after another; 0 starts them all at once.
    [int] $Jobs = -1,

    # Seconds a suite may take before it is stopped and counted as failed, so one that
    # hangs cannot keep the run from its totals. 0 is no limit.
    [int] $JobTimeout = 1800
)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent $PSScriptRoot
$Suites = @($Suites | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
$logs = Join-Path $rust 'target\rt-logs'
New-Item -ItemType Directory -Force $logs | Out-Null
$timesFile = Join-Path $logs 'durations.json'
$times = @{}
if (Test-Path $timesFile) { (Get-Content $timesFile -Raw | ConvertFrom-Json).PSObject.Properties | ForEach-Object { $times[$_.Name] = [double]$_.Value } }

# -- the suites: every [[test]] with harness = false, by crate --
Push-Location $rust
try {
    $meta = cargo metadata --no-deps --format-version 1 | ConvertFrom-Json
    $found = foreach ($p in $meta.packages) {
        $manifest = Get-Content $p.manifest_path -Raw
        foreach ($block in [regex]::Matches($manifest, '(?ms)^\[\[test\]\]\s*$(.*?)(?=^\[|\z)')) {
            $body = $block.Groups[1].Value
            if ($body -match '(?m)^\s*harness\s*=\s*false' -and $body -match '(?m)^\s*name\s*=\s*"([^"]+)"') {
                $suite = "$($p.name)/$($Matches[1])"
                # a suite that needs a feature is one only when the feature is given (-Features
                # grab, or rdil-test-proof/grab): without it cargo does not build it
                $needs = @()
                if ($body -match '(?m)^\s*required-features\s*=\s*\[([^\]]*)\]') { $needs = @([regex]::Matches($Matches[1], '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value }) }
                $given = @($Features -split '[,\s]+' | Where-Object { $_ } | ForEach-Object { ($_ -split '/')[-1] })
                if (-not ($needs | Where-Object { $given -notcontains $_ })) { $suite }
            }
        }
    }
    $found = @($found) + 'cargo'
    $selected = @($found | Where-Object { (-not $Filter -or $_ -like "*$Filter*") -and ($Suites.Count -eq 0 -or $Suites -contains $_) })
    foreach ($s in $Suites) { if ($found -notcontains $s) { Write-Warning "no suite named $s" } }
    if ($selected.Count -eq 0) { Write-Host 'no suite matches'; exit 1 }

    # -- one build for all of them --
    $cargoArgs = @('test', '--workspace', '--no-run', '--message-format=json')
    if ($Features) { $cargoArgs += @('--features', $Features) }
    if ($Release) { $cargoArgs += '--release' }
    Write-Host "building $($selected.Count) suite(s)..."
    $exes = @{}
    cargo @cargoArgs 2>(Join-Path $logs 'build.log') | ForEach-Object {
        if ($_ -like '{*') {
            $m = $_ | ConvertFrom-Json
            if ($m.reason -eq 'compiler-artifact' -and $m.executable -and $m.target.kind -contains 'test') {
                # (the crate by its manifest: a package id's spelling changes between cargos)
                $pkg = ($meta.packages | Where-Object { $_.manifest_path -eq $m.manifest_path }).name
                $exes["$pkg/$($m.target.name)"] = $m.executable
            }
        }
    }
    if ($LASTEXITCODE -ne 0) {
        Get-Content (Join-Path $logs 'build.log') -Tail 40
        Write-Host 'the build failed'
        exit 1
    }
}
finally { Pop-Location }

function Start-Suite([string]$name) {
    $log = Join-Path $logs (($name -replace '[\\/]', '_') + '.log')
    if ($name -eq 'cargo') {
        $a = @('test', '--workspace')
        if ($Features) { $a += @('--features', $Features) }
        if ($Release) { $a += '--release' }
        $p = Start-Process cargo -ArgumentList $a -WorkingDirectory $rust -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    }
    else {
        $exe = $exes[$name]
        if (-not $exe) { return $null }
        $pkgDir = Split-Path -Parent (($meta.packages | Where-Object { $_.name -eq ($name -split '/')[0] }).manifest_path)
        $a = @()
        if ($Test) { $a += $Test }
        # (a test program runs from its crate's folder, as `cargo test` runs it)
        if ($a.Count) { $p = Start-Process $exe -ArgumentList $a -WorkingDirectory $pkgDir -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" }
        else { $p = Start-Process $exe -WorkingDirectory $pkgDir -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" }
    }
    # (the handle is touched now: without it a finished process has no exit code to give)
    $null = $p.Handle
    [pscustomobject]@{ Name = $name; Process = $p; Log = $log; Started = Get-Date }
}

if ($Jobs -lt 0) { $Jobs = [Math]::Min(8, [Environment]::ProcessorCount) }
if ($Jobs -eq 0) { $Jobs = $selected.Count }
# longest first: the run ends when the longest suite does
$queue = [System.Collections.Generic.Queue[string]]::new([string[]]@($selected | Sort-Object { - $(if ($times.ContainsKey($_)) { $times[$_] } else { 1e9 }) }))
$running = @()
$results = @()
while ($queue.Count -gt 0 -or $running.Count -gt 0) {
    while ($queue.Count -gt 0 -and $running.Count -lt $Jobs) {
        $name = $queue.Dequeue()
        $job = Start-Suite $name
        if ($job) { $running += $job }
        else { $results += [pscustomobject]@{ Name = $name; Ok = $false; Seconds = 0.0; Note = 'not built'; Log = '' } }
    }
    Start-Sleep -Milliseconds 100
    $still = @()
    foreach ($j in $running) {
        $secs = ((Get-Date) - $j.Started).TotalSeconds
        if ($j.Process.HasExited) {
            $code = $j.Process.ExitCode
            # (a suite that opened a graphics context can leave its stderr file held for a
            # moment after it exits: the copy has been taken, the file goes when it can)
            if (Test-Path "$($j.Log).err") { Get-Content "$($j.Log).err" | Add-Content $j.Log; Remove-Item "$($j.Log).err" -ErrorAction SilentlyContinue }
            $ok = $code -eq 0
            $results += [pscustomobject]@{ Name = $j.Name; Ok = $ok; Seconds = $secs; Note = $(if ($ok) { '' } else { "exit $code" }); Log = $j.Log }
            $times[$j.Name] = [Math]::Round($secs, 2)
            Write-Host ("{0,-6} {1,-44} {2,7:N1} s" -f $(if ($ok) { 'ok' } else { 'FAILED' }), $j.Name, $secs)
            if (-not $ok) { Get-Content $j.Log -Tail 15 | ForEach-Object { Write-Host "       $_" } }
        }
        elseif ($JobTimeout -gt 0 -and $secs -gt $JobTimeout) {
            try { $j.Process.Kill($true) } catch {}
            $results += [pscustomobject]@{ Name = $j.Name; Ok = $false; Seconds = $secs; Note = "stopped after $JobTimeout s"; Log = $j.Log }
            Write-Host ("{0,-6} {1,-44} stopped after {2} s" -f 'FAILED', $j.Name, $JobTimeout)
        }
        else { $still += $j }
    }
    $running = $still
}
$times | ConvertTo-Json | Set-Content -Encoding utf8NoBOM $timesFile

$failed = @($results | Where-Object { -not $_.Ok })
Write-Host ''
Write-Host ("{0} suite(s): {1} passed, {2} failed; logs in {3}" -f $results.Count, ($results.Count - $failed.Count), $failed.Count, $logs)
foreach ($f in $failed) { Write-Host ("  FAILED {0} ({1})" -f $f.Name, $f.Note) }

# a failed suite again, alone and in the foreground: passing now means it clashed with another
if ($VerbosePreference -ne 'SilentlyContinue' -and $failed.Count -gt 0) {
    foreach ($f in $failed) {
        Write-Host ''
        Write-Host "---- $($f.Name), alone ----"
        if ($f.Name -eq 'cargo') { Push-Location $rust; cargo test --workspace; Pop-Location }
        elseif ($exes[$f.Name]) {
            Push-Location (Split-Path -Parent (($meta.packages | Where-Object { $_.name -eq ($f.Name -split '/')[0] }).manifest_path))
            if ($Test) { & $exes[$f.Name] $Test } else { & $exes[$f.Name] }
            Write-Host "---- $($f.Name) alone: exit $LASTEXITCODE ----"
            Pop-Location
        }
    }
}
exit $failed.Count
