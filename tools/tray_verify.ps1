# 托盘三图标的端到端校验：
#   1) 三个图标注册在溢出面板里（IsPromoted = 0），任务栏不显示
#   2) 面板里点「拦截开关」能真的把 intercept_enabled 翻过来
#   3) 面板重开后图标换成「播放」三角（面板自身会缓存，必须重开才刷新）
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class VF {
  public delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool EnumWindows(Cb cb, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
}
"@
[VF]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$cfg = "$out\verify_config.json"
Copy-Item "E:\de-fillter\popguard_config.json" $cfg -Force
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$W = [int]$b.Width
$H = [int]$b.Height

function FindClass([string]$cls) {
    $script:hit = [IntPtr]::Zero
    $cb = [VF+Cb] {
        param($h, $l)
        if (-not [VF]::IsWindowVisible($h)) { return $true }
        $sb = New-Object System.Text.StringBuilder 256
        [VF]::GetClassName($h, $sb, 256) | Out-Null
        if ($sb.ToString() -eq $cls) { $script:hit = $h }
        return $true
    }
    [VF]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
    return $script:hit
}

function Click([int]$px, [int]$py) {
    [VF]::SetCursorPos($px, $py) | Out-Null
    Start-Sleep -Milliseconds 140
    [VF]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 70
    [VF]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
}

function ToggleButton() { Click ([int]($W - 730)) ([int]($H - 34)) }

function ShotPanel([string]$name) {
    $hp = FindClass "TopLevelWindowForOverflowXamlIsland"
    if ($hp -eq [IntPtr]::Zero) { Write-Output ("$($name): panel closed"); return }
    $r = New-Object VF+R
    [VF]::GetWindowRect($hp, [ref]$r) | Out-Null
    $w = $r.Rr - $r.L
    $hgt = $r.B - $r.T
    $src = New-Object System.Drawing.Bitmap $w, $hgt
    $g = [System.Drawing.Graphics]::FromImage($src)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $src.Size)
    $g.Dispose()
    $big = New-Object System.Drawing.Bitmap ($w * 3), ($hgt * 3)
    $g2 = [System.Drawing.Graphics]::FromImage($big)
    $g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
    $g2.DrawImage($src, 0, 0, ($w * 3), ($hgt * 3))
    $g2.Dispose()
    $big.Save("$out\$name.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $src.Dispose(); $big.Dispose()
    Write-Output ("$($name): panel " + $r.L + " " + $r.T)
}

Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
[Environment]::SetEnvironmentVariable("POPGUARD_CONFIG", $cfg, "Process")
[Environment]::SetEnvironmentVariable("POPGUARD_TRACE", "1", "Process")
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = "E:\de-fillter\target\release\popguard.exe"
$psi.UseShellExecute = $false
$psi.RedirectStandardError = $true
$p = [System.Diagnostics.Process]::Start($psi)
Start-Sleep -Milliseconds 6500

$dock = FindClass "PopGuardDockWindow"
Write-Output ("dock window visible: " + ($dock -ne [IntPtr]::Zero))

if ((FindClass "TopLevelWindowForOverflowXamlIsland") -eq [IntPtr]::Zero) {
    ToggleButton
    # 面板是 XAML 岛，展开后图标要一会儿才可点；早点点会落在面板空白处
    Start-Sleep -Milliseconds 2000
}
$hp = FindClass "TopLevelWindowForOverflowXamlIsland"
if ($hp -eq [IntPtr]::Zero) { "panel not found"; if (-not $p.HasExited) { $p.Kill() }; exit 1 }
$r = New-Object VF+R
[VF]::GetWindowRect($hp, [ref]$r) | Out-Null
ShotPanel "verify_run"

# 点面板里第二列的「拦截开关」
Click ([int]($r.L + 117)) ([int]($r.T + 57))
Start-Sleep -Milliseconds 2600
Write-Output ("intercept_enabled now: " + ((Get-Content $cfg -Raw) -replace '(?s).*"intercept_enabled":\s*(true|false).*', '$1'))

# 关掉面板（点桌面空白）再打开，绕开面板的图标缓存
Click ([int]($W - 1500)) ([int]($H - 600))
Start-Sleep -Milliseconds 600
ToggleButton
Start-Sleep -Milliseconds 900
ShotPanel "verify_paused"

if (-not $p.HasExited) { $p.Kill() }
($p.StandardError.ReadToEnd() -split "`n" | Select-String "tray|id=")
"OK"
