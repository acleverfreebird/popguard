# Capture the Settings tab (update section) from a freshly built exe.
# ASCII only: PowerShell 5.1 reads this file as ANSI on some hosts.
param([string]$Exe = 'E:\de-fillter\target\debug\popguard.exe')
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W5 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, int data, UIntPtr extra);
}
"@
[W5]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$out = 'E:\de-fillter\tools\shots'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = 'E:\de-fillter\popguard_config.json'
$tmp = "$out\upd_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$backup = [IO.File]::ReadAllText($cfg, $utf8)
$env:POPGUARD_CONFIG = $tmp
$env:POPGUARD_TAB = 'settings'

function Shot($name, $theme, $w, $h, $Scroll) {
    $text = $backup -replace '"theme"\s*:\s*"[A-Za-z]+"', "`"theme`": `"$theme`""
    $text = $text -replace '"auto_update_check"\s*:\s*(true|false)', '"auto_update_check": false'
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    $p = Start-Process -FilePath $Exe -PassThru
    Start-Sleep -Seconds 3
    $p.Refresh()
    $hwnd = $p.MainWindowHandle
    [W5]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, $w, $h, 0x0040) | Out-Null
    [W5]::SetForegroundWindow($hwnd) | Out-Null
    Start-Sleep -Milliseconds 1200
    # park the cursor over the content area and scroll with the wheel
    [W5]::SetCursorPos(560, 500) | Out-Null
    for ($i = 0; $i -lt $Scroll; $i++) {
        [W5]::mouse_event(0x0800, 0, 0, -360, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 250
    }
    Start-Sleep -Milliseconds 600
    $r = New-Object W5+R
    [W5]::GetWindowRect($hwnd, [ref]$r) | Out-Null
    $ww = $r.Rr - $r.L; $hh = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap $ww, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png")
    $g.Dispose(); $bmp.Dispose()
    Write-Output "$name ${ww}x${hh}"
    Stop-Process -Id $p.Id -Force
    Start-Sleep -Seconds 1
}

Shot 'upd_settings_light' 'light' 1120 1010 3
Shot 'upd_settings_dark'  'dark'  1120 1010 3
Remove-Item $tmp -Force -ErrorAction SilentlyContinue
