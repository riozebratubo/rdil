# R19: a picture of a running app's main window, without touching the desktop (no input,
# no focus change): PrintWindow into a bitmap, saved as PNG.
#
#   powershell -File tools\r19\window_shot.ps1 -Exe target\debug\<app>.exe -Out shot.png -Seconds 6
#
# Starts the exe, waits, captures, and stops it (by its own process id). -Pid takes an
# already running process instead (left running).
param(
    [string]$Exe = "",
    [int]$ProcessId = 0,
    [string]$Out = "shot.png",
    [int]$Seconds = 6,
    [string]$Args = ""
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Shot {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

$started = $false
if ($ProcessId -eq 0) {
    $p = if ($Args) { Start-Process -FilePath $Exe -ArgumentList $Args -PassThru } else { Start-Process -FilePath $Exe -PassThru }
    $ProcessId = $p.Id
    $started = $true
}
Start-Sleep -Seconds $Seconds
$proc = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
if (-not $proc) { Write-Output "process $ProcessId is gone"; exit 1 }
$h = $proc.MainWindowHandle
if ($h -eq [IntPtr]::Zero) { Write-Output "no main window"; if ($started) { Stop-Process -Id $ProcessId -Force }; exit 1 }
$r = New-Object Shot+RECT
[void][Shot]::GetWindowRect($h, [ref]$r)
$w = $r.Right - $r.Left; $hgt = $r.Bottom - $r.Top
$bmp = New-Object System.Drawing.Bitmap $w, $hgt
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
# 2: PW_RENDERFULLCONTENT (what a GPU-drawn window needs)
[void][Shot]::PrintWindow($h, $hdc, 2)
$g.ReleaseHdc($hdc)
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $bmp.Dispose()
Write-Output "saved $Out ($w x $hgt)"
if ($started) { Stop-Process -Id $ProcessId -Force }
