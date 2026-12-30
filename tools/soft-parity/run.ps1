# rdil's software renderer against DIL's: the same sheet of everything the draw list can
# be asked for, drawn by DIL's dil_soft.cpp (its tools/soft/soft_probe.cpp) and by
# rdil-render's gpu/soft.rs (crates/rdil-render/examples/soft_probe.rs), and the two frames
# compared byte for byte. They are the same arithmetic on the same numbers, so they are
# expected to be equal: any byte apart is a difference in the port.
#
#   .\tools\soft-parity\run.ps1                 the DIL checkout beside this one (..\dil)
#   .\tools\soft-parity\run.ps1 -Dil <path>     another one
#
# Exit code 0 when both probes' own checks held and the frames are equal.
param([string]$Dil)
$ErrorActionPreference = 'Stop'

$rust = Resolve-Path (Join-Path $PSScriptRoot '..\..')
if (-not $Dil) { $Dil = Join-Path (Split-Path -Parent $rust) 'dil' }
$probe = Join-Path $Dil 'tools\soft\soft-probe.ps1'
if (-not (Test-Path $probe)) { throw "soft-parity: no DIL checkout with tools\soft\soft-probe.ps1 at $Dil (-Dil <path>)" }

$out = Join-Path $rust 'build\soft-parity'
New-Item -ItemType Directory -Force $out | Out-Null

$ErrorActionPreference = 'Continue'
'DIL'
& $probe | ForEach-Object { "  $_" }
if ($LASTEXITCODE -ne 0) { throw 'soft-parity: DIL''s probe failed' }

'rdil'
Push-Location $rust
try {
    cargo run -q -p rdil-render --features soft --example soft_probe -- $out | ForEach-Object { "  $_" }
    if ($LASTEXITCODE -ne 0) { throw 'soft-parity: rdil''s probe failed' }
} finally {
    Pop-Location
}

$a = [IO.File]::ReadAllBytes((Join-Path $Dil 'build\soft-probe\sheet.rgba'))
$b = [IO.File]::ReadAllBytes((Join-Path $out 'sheet.rgba'))
if ($a.Length -ne $b.Length) { "the frames are not one size: $($a.Length) and $($b.Length) bytes"; exit 1 }
$apart = 0; $worst = 0; $first = -1
for ($i = 0; $i -lt $a.Length; $i++) {
    if ($a[$i] -ne $b[$i]) {
        $apart++
        $d = [Math]::Abs([int]$a[$i] - [int]$b[$i])
        if ($d -gt $worst) { $worst = $d }
        if ($first -lt 0) { $first = $i }
    }
}
if ($apart -eq 0) { "the two frames are the same, all $($a.Length) bytes"; exit 0 }
$px = [Math]::Floor($first / 4)
"the frames differ: $apart bytes, by $worst at most, first at ($($px % 640), $([Math]::Floor($px / 640)))"
exit 1
