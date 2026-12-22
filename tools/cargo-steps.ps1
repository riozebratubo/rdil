# tools\cargo-steps.ps1 -- "[n/N] <crate>" lines for a cargo build, as Ninja prints its steps
# (buildall's progress bar reads them; DIL's builds have Ninja's own). Dot-source it, then:
#
#     $steps = New-RdilSteps $cargoArgs        # $null unless RDIL_STEPS=1
#     ... & cargo @cargoArgs 2>&1 | ForEach-Object { Write-RdilStep $steps "$_"; ... }
#
# N is the number of units cargo's unit graph has for these arguments (each a crate compiled or a
# build script run); each compiler-artifact or build-script-executed message is one step, fresh
# ones too, so a build with nothing to do runs straight to N/N.

function New-RdilSteps([string[]] $cargoArgs) {
    if ($env:RDIL_STEPS -ne '1') { return $null }
    $graph = @($cargoArgs) + @('--unit-graph', '-Zunstable-options')
    $ErrorActionPreference = 'Continue'
    $text = (& cargo @graph 2>$null) -join "`n"
    $code = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($code -or -not $text) { return $null }
    try { $units = @(($text | ConvertFrom-Json).units).Count } catch { return $null }
    if ($units -le 0) { return $null }
    return [pscustomobject]@{ Done = 0; Total = $units }
}

function Write-RdilStep($steps, [string] $line) {
    if ($null -eq $steps -or -not $line.StartsWith('{')) { return }
    if ($line -notmatch '"reason":"(compiler-artifact|build-script-executed)"') { return }
    # (a package id ends ".../name#1.0.0" or "...#name@1.0.0")
    $pkg = if ($line -match '"package_id":"[^"]*?([A-Za-z0-9_\-]+)(?:#|@)[^"#@]*"') { $Matches[1] } else { '' }
    $what = if ($line -match '"reason":"build-script-executed"') { "$pkg (build script run)" }
            elseif ($line -match '"target":\{[^}]*"name":"([^"]+)"') { $Matches[1] } else { $pkg }
    $steps.Done = [Math]::Min($steps.Done + 1, $steps.Total)
    Write-Host "[$($steps.Done)/$($steps.Total)] $what"
}
