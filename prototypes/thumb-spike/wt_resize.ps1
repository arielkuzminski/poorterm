# Zmienia rozmiar okna WT o tytule zaczynającym się od prefiksu (próba prawdziwego Resize).
param([string]$Prefix, [int]$W, [int]$H)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public static class WinResize {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
[void][WinResize]::SetProcessDPIAware()
$script:found = $null
$cb = [WinResize+EnumProc]{ param($h, $l)
  $sb = New-Object System.Text.StringBuilder 256
  [void][WinResize]::GetWindowText($h, $sb, 256)
  if ($sb.ToString().StartsWith($Prefix)) { $script:found = $h; return $false }
  return $true }
[void][WinResize]::EnumWindows($cb, [IntPtr]::Zero)
if (-not $script:found) { Write-Output "brak okna $Prefix"; exit 2 }
# 0x0002 = SWP_NOMOVE, 0x0004 = SWP_NOZORDER
$ok = [WinResize]::SetWindowPos($script:found, [IntPtr]::Zero, 0, 0, $W, $H, 0x0006)
Write-Output "resize ok=$ok"
