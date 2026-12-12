# Capture the tray context menu (checks the new 检查更新 item) without relying on
# the Win11 overflow flyout: post WM_CONTEXTMENU to the tray window and shoot
# around the cursor. ASCII only: PowerShell 5.1 reads this file as ANSI.
param(
    [string]$Exe = 'E:\de-fillter\target\debug\popguard.exe',
    [string]$Name = 'tray_menu.png'
)
$ErrorActionPreference = 'Stop'
Add-Type @"
using System; using System.Runtime.InteropServices;
public class TM {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern IntPtr PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
}
"@
[TM]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
$out = 'E:\de-fillter\tools\shots'
New-Item -ItemType Directory -Force -Path $out | Out-Null

Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 800

$env:POPGUARD_CONFIG = "$out\tray_menu_config.json"
$env:POPGUARD_TAB = 'rules'
Remove-Item $env:POPGUARD_CONFIG -Force -ErrorAction SilentlyContinue

$p = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 5
$tray = [TM]::FindWindowW('PopGuardTrayWindow', $null)
if ($tray -eq [IntPtr]::Zero) { "FAIL: tray window missing"; Stop-Process -Id $p.Id -Force; exit 1 }

[TM]::SetCursorPos(700, 480) | Out-Null
Start-Sleep -Milliseconds 200
# WM_APP+1 (WM_TRAY) with WM_CONTEXTMENU as lParam: that is the branch the tray
# window procedure actually handles.
[TM]::PostMessageW($tray, 0x8001, [IntPtr]::Zero, [IntPtr]0x007B) | Out-Null
Start-Sleep -Milliseconds 900

$w = 460; $h = 300; $x = 700; $y = 480
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
$bmp.Save((Join-Path $out $Name))
$g.Dispose(); $bmp.Dispose()
"menu shot: $Name"

# close the menu with Esc, then stop the app
[TM]::keybd_event(0x1B, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 300
[TM]::keybd_event(0x1B, 0, 2, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 500
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Remove-Item $env:POPGUARD_CONFIG -Force -ErrorAction SilentlyContinue
