# R19: pictures of an app's main window at set times after its start (no input, no focus
# change: PrintWindow), to see what a screen shows when -- e.g. text that comes late.
#
#   pwsh -File tools\r19\window_burst.ps1 -Exe out\<app>-win64\<app>.exe -Dir shots -At 300,700,1200,2000,3500
#
# Starts the exe (with -Args), takes one PNG per time in -At (ms after the start, named
# t<ms>.png), and stops it by its own process id. Its stdout/stderr go to -Dir\out.txt/err.txt.
param(
    [Parameter(Mandatory)] [string]$Exe,
    [string]$Dir = "shots",
    [string]$At = "300,700,1200,2000,3500",
    [string]$Args = ""
)

Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class BurstShot {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
}
"@

# the window's real pixels, not a scaled-down rectangle that crops it
[void][BurstShot]::SetProcessDPIAware()
New-Item -ItemType Directory -Force $Dir | Out-Null
$Dir = (Resolve-Path $Dir).Path
$sp = @{ FilePath = $Exe; PassThru = $true; RedirectStandardOutput = "$Dir\out.txt"; RedirectStandardError = "$Dir\err.txt" }
if ($Args) { $sp.ArgumentList = $Args }
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process @sp
foreach ($ms in ($At -split "," | ForEach-Object { [int]$_ } | Sort-Object)) {
    $left = $ms - $sw.ElapsedMilliseconds
    if ($left -gt 0) { Start-Sleep -Milliseconds $left }
    $p.Refresh()
    if ($p.HasExited) { Write-Output "process $($p.Id) is gone at $ms ms"; break }
    $h = $p.MainWindowHandle
    if ($h -eq [IntPtr]::Zero) { Write-Output "t$ms : no window yet"; continue }
    $r = New-Object BurstShot+RECT
    [void][BurstShot]::GetWindowRect($h, [ref]$r)
    $w = $r.Right - $r.Left; $hgt = $r.Bottom - $r.Top
    $bmp = New-Object System.Drawing.Bitmap $w, $hgt
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [void][BurstShot]::PrintWindow($h, $hdc, 2)
    $g.ReleaseHdc($hdc)
    $bmp.Save("$Dir\t$ms.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Output "t$ms : saved (taken at $($sw.ElapsedMilliseconds) ms)"
}
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
