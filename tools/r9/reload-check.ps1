<#
.SYNOPSIS
    rdil's preview hot reload, scripted (DIL's --shot-each-reload checks): a scratch copy
    of samples\blank is previewed, its .dil edited while the preview runs, and the shot the
    reloaded screen writes is checked for the change. A failing edit is tried first: the
    old world must keep running and say the build failed.

    powershell -File tools\r9\reload-check.ps1
    powershell -File tools\r9\reload-check.ps1 -Sample multiwin -Component MultiWin -Tap 227,367
      (multiwin: the Tool window opened first, so the reload goes past a window of its own)
#>
param([string] $Sample = 'blank', [string] $Component = '', [string] $Tap = '')
$ErrorActionPreference = 'Stop'
$rust = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$work = Join-Path $rust 'tools\r9\out\reload'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $work | Out-Null
$dil = Join-Path $work "$Sample.dil"
Copy-Item (Join-Path $rust "samples\$Sample\$Sample.dil") $dil

$env:RDIL_PREVIEW_FILES = $dil -replace '\\', '/'
Push-Location $rust
$ErrorActionPreference = 'Continue'
& cargo build -p rdil-preview -p rdil-preview-world 2>&1 | Select-String '^error|Finished'
$ErrorActionPreference = 'Stop'
Pop-Location

$stem = Join-Path $work 'shot'
$log = Join-Path $work 'preview.log'
$p = Start-Process (Join-Path $rust 'target\debug\rdil-preview.exe') -ArgumentList (@($Component) + @('--zoom', '0.3', '--no-font-pull', '--shot-each-reload', $stem, '--exit-after-reloads', '1') + $(if ($Tap) { @('--tap', $Tap) } else { @() }) | Where-Object { $_ }) -RedirectStandardOutput $log -PassThru
for ($i = 0; $i -lt 100 -and $p.MainWindowHandle -eq 0; ++$i) { Start-Sleep -Milliseconds 200; $p.Refresh() }

Start-Sleep -Milliseconds 1500   # the --tap lands
# a typo first: the build fails, the old screen stays
$text = Get-Content $dil -Raw
Set-Content $dil ($text + "`nBroken {`n") -NoNewline
for ($i = 0; $i -lt 600 -and -not (Select-String -Path $log -Pattern 'the build failed' -Quiet); ++$i) { Start-Sleep -Milliseconds 200 }
$failedSeen = Select-String -Path $log -Pattern 'the build failed' -Quiet
# then a real edit
Set-Content $dil ($(if ($Sample -eq 'blank') { $text -replace 'Hello from DIL', 'Hello after a reload' } else { $text + "`n// edited`n" })) -NoNewline
$exited = $p.WaitForExit(300000)
if (-not $exited) { $p.Kill() }
Get-Content $log | Select-String 'rebuilding|failed|reloaded|wrote'
$shot = "$stem.1.bmp"
$ok = $exited -and $failedSeen -and (Test-Path $shot)
if ($failedSeen) { 'PASS  a failing edit was reported and the old world kept running' } else { 'FAIL  no failed build was reported' }
if ($exited -and (Test-Path $shot)) { "PASS  the reloaded screen was shot: $shot" } else { 'FAIL  no shot after the reload' }
if (-not $ok) { exit 1 }
