<#
.SYNOPSIS
    DIL's tests\tooling-format-lint\editor-check.ps1 for rdil's preview: drives the layout
    editor (--edit-layout, --edit-do) on copies of layouts\overview.json and checks what it
    saved, what it reported and what it signed.

.DESCRIPTION
    DIL's check edits samples\dashboard's overview.json, whose tiles are StatTile, a
    compiled component (DYNAMIC components, owed in rdil). This one's tiles are Rectangles
    placed as the dashboard's are, so the canvas coordinates are DIL's (the default preset,
    the Visitors tile at 213,315 device px); the action a tile's tap runs needs a component
    and is not checked here.

    The preview is built for tests\runtime-dyn\dyn_screen.dil with the dynamic module
    (-NoBuild skips that). Shots and copies go to build\rdil-editor-check\; openssl (Git's)
    checks the signature.

.EXAMPLE
    .\tests\tooling-editor\editor-check.ps1
#>
[CmdletBinding()]
param([switch] $NoBuild)

$ErrorActionPreference = 'Stop'
$rust = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$root = if ($env:DIL_ROOT) { $env:DIL_ROOT } else { Join-Path (Split-Path -Parent $rust) 'dil' }   # DIL's checkout
$dir  = Join-Path $root 'build\rdil-editor-check'
New-Item -ItemType Directory -Force $dir | Out-Null
$src  = Join-Path $PSScriptRoot 'layouts\overview.json'
$data = Join-Path $PSScriptRoot 'layouts\data.json'
$app  = Join-Path $rust 'tests\runtime-dyn\dyn_screen.dil'
$fail = 0

function Check([bool] $ok, [string] $what) {
    if ($ok) { Write-Host "PASS  $what" -ForegroundColor Green }
    else { Write-Host "FAIL  $what" -ForegroundColor Red; $script:fail++ }
}

$build = -not $NoBuild
function Edit([string] $doc, [string] $cmds, [string] $shot, [string[]] $extra = @()) {
    $pa = @('--edit-layout', $doc, '--layout-data', $data, '--edit-do', $cmds,
            '--zoom', '0.4', '--shot-delay', '7', '--shot', $shot, '--shot-window') + $extra
    $sw = @{ Files = @($app); Modules = @('dynamic') }
    if (-not $script:build) { $sw.NoBuild = $true }
    $script:build = $false
    $out = & (Join-Path $rust 'tools\preview.ps1') @sw @pa 2>&1 | ForEach-Object { "$_" }
    return ($out -join "`n")
}

# 1. The panel's operations.
$s1 = Join-Path $dir 'check1.json'
Copy-Item $src $s1 -Force
$log = Edit $s1 'select 1; set text=Hello editor; set color=#cc3333; id hello; select 0; add Rectangle; set color=#3366ff; set height=24; up; save' (Join-Path $dir 'check1.bmp')
$d = Get-Content $s1 -Raw | ConvertFrom-Json
Check ($d.children[0].text -eq 'Hello editor' -and $d.children[0].id -eq 'hello') 'set and id on the selected node'
Check ($d.children[3].type -eq 'Rectangle' -and $d.children[3].height -eq 24 -and $d.children[3].color -eq '#3366ff') 'add, set, and up'
Check ((Get-Content $s1 -Raw).IndexOf('"type"') -lt (Get-Content $s1 -Raw).IndexOf('"id"')) 'saved with type first'

# 2. The canvas: select, resize, move between containers, drop, undo, redo. (The new
# Rectangle is 20 device px higher than in DIL's check: these tiles are that much shorter
# than StatTile.)
$log = Edit $s1 'click 105,802; drag 221,835,400,880; drag 213,315,600,1500; drop Text@300,1600; undo; redo; save' (Join-Path $dir 'check2.bmp')
$d = Get-Content $s1 -Raw | ConvertFrom-Json
Check ($d.children[3].width -gt 100 -and $d.children[3].height -gt 30) "the handle resized it ($($d.children[3].width) x $($d.children[3].height))"
Check (@($d.children | Where-Object { $_.id -eq 'visitors' }).Count -eq 1 -and @($d.children[1].children).Count -eq 3) 'a tile dragged out of the Grid into the Column'
Check ($d.children[-1].type -eq 'Text') 'a Text dropped from the palette, kept through undo and redo'

# 3. Problems and signing.
$s3 = Join-Path $dir 'check3.json'
Copy-Item $src $s3 -Force
$key = Join-Path $dir 'test-key.pem'
$ossl = 'C:\Program Files\Git\mingw64\bin\openssl.exe'
if (-not (Test-Path $key)) { & $ossl genpkey -algorithm ed25519 -out $key }
& $ossl pkey -in $key -pubout -out (Join-Path $dir 'test-key.pub')
$log = Edit $s3 "select 1; set color=#zz; undo; sign $key" (Join-Path $dir 'check3.bmp')
Check ($log -match "problem: children\[0\]\.color: '#zz' is not a colour") 'a bad colour is a problem with its path'
$sig = [Convert]::FromBase64String((Get-Content "$s3.sig" -Raw).Trim())
[IO.File]::WriteAllBytes("$s3.sig.bin", $sig)
$v = & $ossl pkeyutl -verify -pubin -inkey (Join-Path $dir 'test-key.pub') -rawin -in $s3 -sigfile "$s3.sig.bin" 2>&1
Check ("$v" -match 'Verified Successfully') 'openssl verifies the signature'

Write-Host ''
if ($fail) { Write-Host "$fail check(s) failed" -ForegroundColor Red } else { Write-Host 'all checks passed' -ForegroundColor Green }
exit $fail
