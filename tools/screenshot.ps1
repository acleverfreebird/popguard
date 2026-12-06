Add-Type @"
using System; using System.Runtime.InteropServices;
public class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
}
"@
[W]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$out = "E:\de-fillter\target\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = "E:\de-fillter\popguard_config.json"
$tmp = "$out\shot_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
# 只读取真实配置作为模板，写入临时路径，绝不改动用户配置
$backup = [IO.File]::ReadAllText($cfg, $utf8)
$env:POPGUARD_CONFIG = $tmp

function Shot($tab, $name, $theme, $popup) {
    $env:POPGUARD_TAB = $tab
    if ($backup -match '"theme"\s*:') {
        $text = $backup -replace '"theme":\s*"[A-Za-z]+"', "`"theme`": `"$theme`""
    } else {
        $text = $backup -replace '^\s*\{', "{`n  `"theme`": `"$theme`","
    }
    [IO.File]::WriteAllText($tmp, $text, $utf8)
    $p = Start-Process -FilePath 'E:\de-fillter\popguard.exe' -PassThru
    Start-Sleep -Seconds 3
    $p.Refresh()
    $r = New-Object W+R
    [W]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    $ww = $r.Rr - $r.L; $hh = $r.B - $r.T
    [W]::MoveWindow($p.MainWindowHandle, 0, 0, $ww, $hh, $true) | Out-Null
    [W]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    Start-Sleep -Milliseconds 800
    if ($popup) {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = 'C:\Users\22801\.workbuddy\binaries\python\versions\3.13.12\python.exe'; $psi.Arguments = 'tools/popup_test.py'
        $psi.WorkingDirectory = 'E:\de-fillter'
        $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
        $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
        $py = [System.Diagnostics.Process]::Start($psi)
        Start-Sleep -Seconds 2
    }
    [W]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    $ww = $r.Rr - $r.L; $hh = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap $ww, $hh
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png")
    $g.Dispose(); $bmp.Dispose()
    if ($popup) {
        [IO.File]::WriteAllText("$out\popup_out.txt", $py.StandardOutput.ReadToEnd(), $utf8)
        [IO.File]::WriteAllText("$out\popup_err.txt", $py.StandardError.ReadToEnd(), $utf8)
        if (-not $py.HasExited) { $py.Kill() }
        $py.Dispose()
    }
    Stop-Process -Id $p.Id -Force
    Start-Sleep -Seconds 1
}

Shot 'rules'    'rules_light'     'light' $false
Shot 'logs'     'logs_light'      'light' $true
Shot 'windows'  'windows_light'   'light' $false
Shot 'settings' 'settings_light'  'light' $false
Shot 'rules'    'rules_dark'      'dark'  $false
Shot 'logs'     'logs_dark'       'dark'  $true
Shot 'settings' 'settings_dark'   'dark'  $false

Remove-Item $tmp -Force -ErrorAction SilentlyContinue
Get-Content "$out\popup_out.txt" -ErrorAction SilentlyContinue
Get-Content "$out\popup_err.txt" -ErrorAction SilentlyContinue
Get-ChildItem $out -Filter *.png | Select-Object Name, Length
