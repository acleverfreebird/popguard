# Capture the Settings tab against the local update fixture (127.0.0.1:8765).
# ASCII only: PowerShell 5.1 reads this file as ANSI on some hosts.
param(
    [string]$Name = 'upd_available_light',
    [string]$Theme = 'light',
    [bool]$AutoDownload = $false,
    [int]$Scroll = 3,
    [int]$Wait = 9,
    [string]$Api = 'http://127.0.0.1:8765/releases/latest'
)
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W6 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, int data, UIntPtr extra);
}
"@
[W6]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = 'E:\de-fillter\tools\shots'
$cfg = 'E:\de-fillter\popguard_config.json'
$tmp = "$out\updfix_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$obj = [IO.File]::ReadAllText($cfg, $utf8) | ConvertFrom-Json
$obj.theme = $Theme
$obj | Add-Member -NotePropertyName auto_update_check -NotePropertyValue $true -Force
$obj | Add-Member -NotePropertyName auto_update_download -NotePropertyValue $AutoDownload -Force
$obj | Add-Member -NotePropertyName last_update_check -NotePropertyValue 0 -Force
[IO.File]::WriteAllText($tmp, ($obj | ConvertTo-Json -Depth 8), $utf8)

$env:POPGUARD_CONFIG = $tmp
$env:POPGUARD_TAB = 'settings'
$env:POPGUARD_UPDATE_API = $Api

$p = Start-Process -FilePath 'E:\de-fillter\target\debug\popguard.exe' -PassThru
Start-Sleep -Seconds 3
$p.Refresh()
$hwnd = $p.MainWindowHandle
[W6]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, 1120, 1010, 0x0040) | Out-Null
[W6]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Seconds ($Wait - 3)
[W6]::SetCursorPos(560, 500) | Out-Null
for ($i = 0; $i -lt $Scroll; $i++) {
    [W6]::mouse_event(0x0800, 0, 0, -360, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
}
Start-Sleep -Milliseconds 800
$r = New-Object W6+R
[W6]::GetWindowRect($hwnd, [ref]$r) | Out-Null
$ww = $r.Rr - $r.L; $hh = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap $ww, $hh
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$bmp.Save("$out\$Name.png")
$g.Dispose(); $bmp.Dispose()
Write-Output "$Name ${ww}x${hh} auto=$AutoDownload"
Stop-Process -Id $p.Id -Force
Start-Sleep -Seconds 1
