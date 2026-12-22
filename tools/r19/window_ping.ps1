# R19: is an app's window thread stalled while it starts? Starts the exe, then every -Every
# ms sends its main window a WM_NULL (SendMessageTimeout, 5 s) and prints each reply's wait
# -- a stall shows as one long wait. No input, no focus change. Stops the exe by its id.
#
#   pwsh -File tools\r19\window_ping.ps1 -Exe out\<app>-win64\<app>.exe -Seconds 4
param(
    [Parameter(Mandatory)] [string]$Exe,
    [int]$Seconds = 4,
    [int]$Every = 50,
    [int]$Slow = 30,
    [string]$Args = ""
)
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Ping {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
}
"@
$sp = @{ FilePath = $Exe; PassThru = $true }
if ($Args) { $sp.ArgumentList = $Args }
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process @sp
$h = [IntPtr]::Zero
$worst = 0
while ($sw.ElapsedMilliseconds -lt $Seconds * 1000) {
    $p.Refresh()
    if ($p.HasExited) { "process gone at $($sw.ElapsedMilliseconds) ms"; break }
    if ($h -eq [IntPtr]::Zero) { $h = $p.MainWindowHandle; if ($h -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 10; continue }; "window at $($sw.ElapsedMilliseconds) ms" }
    $t0 = $sw.ElapsedMilliseconds
    $r = [IntPtr]::Zero
    # 2: SMTO_ABORTIFHUNG off, 0x0002 = SMTO_ABORTIFHUNG; use 0 (normal) so a busy thread is waited for
    [void][Ping]::SendMessageTimeout($h, 0, [IntPtr]::Zero, [IntPtr]::Zero, 0, 5000, [ref]$r)
    $waited = $sw.ElapsedMilliseconds - $t0
    if ($waited -gt $worst) { $worst = $waited }
    if ($waited -ge $Slow) { "at $t0 ms: the window answered after $waited ms" }
    Start-Sleep -Milliseconds $Every
}
"longest wait: $worst ms"
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
