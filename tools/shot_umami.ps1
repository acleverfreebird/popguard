# Screenshot helper (ASCII only). Captures all tabs in light and dark from the built exe.
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W4b {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
}
"@
[W4b]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = "E:\de-fillter\defilter_config.json"
$tmp = "$out\u_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$backup = [IO.File]::ReadAllText($cfg, $utf8)
$env:DEFILTER_CONFIG = $tmp

function Shot($tab, $name, $theme) {
    $env:DEFILTER_TAB = $tab
    $text = $backup -replace '"theme"\s*:\s*"[A-Za-z]+"', "`"theme`": `"$theme`""
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    $p = Start-Process -FilePath 'E:\de-fillter\defilter.exe' -PassThru
    Start-Sleep -Seconds 3
    $p.Refresh()
    [W4b]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 900
    $r = New-Object W4b+R
    [W4b]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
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

Shot 'rules'    'u_rules_light'    'light'
Shot 'logs'     'u_logs_light'     'light'
Shot 'windows'  'u_windows_light'  'light'
Shot 'settings' 'u_settings_light' 'light'
Shot 'rules'    'u_rules_dark'     'dark'
Shot 'settings' 'u_settings_dark'  'dark'

Remove-Item $tmp -Force -ErrorAction SilentlyContinue
