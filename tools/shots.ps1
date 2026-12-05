# Screenshot helper: default window size (ASCII only to avoid PS 5.1 encoding issues)
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W2 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
}
"@
[W2]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = "E:\de-fillter\defilter_config.json"
$tmp = "$out\shot_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$backup = [IO.File]::ReadAllText($cfg, $utf8)
$env:DEFILTER_CONFIG = $tmp

function Shot($tab, $name, $theme, $w, $h) {
    $env:DEFILTER_TAB = $tab
    $text = $backup -replace '"theme"\s*:\s*"[A-Za-z]+"', "`"theme`": `"$theme`""
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    $p = Start-Process -FilePath 'E:\de-fillter\defilter.exe' -PassThru
    Start-Sleep -Seconds 3
    $p.Refresh()
    # DPI scale: physical width / default logical width (1000)
    $r0 = New-Object W2+R
    [W2]::GetWindowRect($p.MainWindowHandle, [ref]$r0) | Out-Null
    $scale = [math]::Round(($r0.Rr - $r0.L) / 1000.0)
    if ($scale -lt 1) { $scale = 1 }
    [W2]::MoveWindow($p.MainWindowHandle, 0, 0, ($w * $scale), ($h * $scale), $true) | Out-Null
    [W2]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 1200
    $r = New-Object W2+R
    [W2]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    $ww = $r.Rr - $r.L; $hh = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap $ww, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png")
    $g.Dispose(); $bmp.Dispose()
    Stop-Process -Id $p.Id -Force
    Start-Sleep -Seconds 1
}

Shot 'rules'    'n_rules_light'    'light' 1000 660
Shot 'logs'     'n_logs_light'     'light' 1000 660
Shot 'windows'  'n_windows_light'  'light' 1000 660
Shot 'settings' 'n_settings_light' 'light' 1000 660
Shot 'rules'    'n_rules_dark'     'dark'  1000 660
Shot 'settings' 'n_settings_dark'  'dark'  1000 660
Shot 'rules'    'n_rules_narrow'   'light' 780 560
Shot 'logs'     'n_logs_narrow'    'light' 780 560

Remove-Item $tmp -Force -ErrorAction SilentlyContinue
Get-ChildItem $out -Filter n_*.png | Select-Object Name, Length
