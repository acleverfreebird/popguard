# 单页截图：python tools/shot_tab.ps1 -Tab settings -Theme dark
param([string]$Tab = 'settings', [string]$Theme = 'dark', [string]$Exe = 'E:\de-fillter\defilter.exe')

Add-Type @"
using System; using System.Runtime.InteropServices;
public class T {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
}
"@
[T]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = 'E:\de-fillter\tools\shots'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$tmp = "$out\page_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
[IO.File]::WriteAllText($tmp, ('{"theme":"' + $Theme + '","intercept_enabled":true,"learn_mode":false}'), $utf8)
$env:DEFILTER_CONFIG = $tmp
$env:DEFILTER_TAB = $Tab

$app = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Milliseconds 3500
$app.Refresh()
$hwnd = $app.MainWindowHandle
[T]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 800

$r = New-Object T+R
[T]::GetWindowRect($hwnd, [ref]$r) | Out-Null
$w = $r.Rr - $r.L; $h = $r.B - $r.T
$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
$bmp.Save("$out\page_${Tab}_${Theme}.png")
$g.Dispose(); $bmp.Dispose()
Stop-Process -Id $app.Id -Force
Remove-Item $tmp -Force -ErrorAction SilentlyContinue
"shot: $out\page_${Tab}_${Theme}.png ($w x $h)"
