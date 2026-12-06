# Screenshot helper: default window size (ASCII only to avoid PS 5.1 encoding issues)
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W4 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
}
"@
[W4]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = "E:\de-fillter\popguard_config.json"
$tmp = "$out\shot_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$backup = [IO.File]::ReadAllText($cfg, $utf8)
$env:POPGUARD_CONFIG = $tmp

function Shot($tab, $name, $theme) {
    $env:POPGUARD_TAB = $tab
    $text = $backup -replace '"theme"\s*:\s*"[A-Za-z]+"', "`"theme`": `"$theme`""
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    $p = Start-Process -FilePath 'E:\de-fillter\popguard.exe' -PassThru
    Start-Sleep -Seconds 3
    $p.Refresh()
    [W4]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 800
    $r = New-Object W4+R
    [W4]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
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

Shot 'rules'    'd_rules_light'    'light'
Shot 'settings' 'd_settings_light' 'light'

Remove-Item $tmp -Force -ErrorAction SilentlyContinue
