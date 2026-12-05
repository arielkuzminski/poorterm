# Zrzut jednego okna (po tytule) do PNG — tylko to okno, nie cały pulpit.
# Wywoływany z WSL przez scripts/wt_snapshot.sh.
param(
    [Parameter(Mandatory = $true)][string]$Title,
    [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class WinCapture {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll", SetLastError = true)] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[void][WinCapture]::SetProcessDPIAware()
$hwnd = [WinCapture]::FindWindow("CASCADIA_HOSTING_WINDOW_CLASS", $Title)
if ($hwnd -eq [IntPtr]::Zero) { Write-Error "Nie znaleziono okna o tytule '$Title'"; exit 2 }
$rect = New-Object WinCapture+RECT
[void][WinCapture]::GetWindowRect($hwnd, [ref]$rect)
$w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
$bmp = New-Object System.Drawing.Bitmap $w, $h
$gfx = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $gfx.GetHdc()
# 2 = PW_RENDERFULLCONTENT: działa też dla okien rysowanych przez DirectX (Windows Terminal) i zasłoniętych
$ok = [WinCapture]::PrintWindow($hwnd, $hdc, 2)
$gfx.ReleaseHdc($hdc); $gfx.Dispose()
if (-not $ok) { Write-Error "PrintWindow nie powiodło się"; exit 3 }
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
Write-Output "OK $w x $h -> $Out"
