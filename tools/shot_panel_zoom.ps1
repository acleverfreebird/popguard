# Crop the overflow panel region and save it 3x for inspection.
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class OV3 {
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
[OV3]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = "E:\de-fillter\tools\shots"
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$W = [int]$b.Width
$H = [int]$b.Height

function Launch([string]$exe, [string]$cfg) {
    [Environment]::SetEnvironmentVariable("POPGUARD_CONFIG", $cfg, "Process")
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.UseShellExecute = $false
    return [System.Diagnostics.Process]::Start($psi)
}

function FindPanel() {
    $script:hit = [IntPtr]::Zero
    $cb = [OV3+Cb] {
        param($h, $l)
        if (-not [OV3]::IsWindowVisible($h)) { return $true }
        $sb = New-Object System.Text.StringBuilder 256
        [OV3]::GetClassName($h, $sb, 256) | Out-Null
        if ($sb.ToString() -eq "TopLevelWindowForOverflowXamlIsland") { $script:hit = $h }
        return $true
    }
    [OV3]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
    return $script:hit
}

Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400
$p = Launch "E:\de-fillter\target\release\popguard.exe" "$out\dock_config.json"
Start-Sleep -Milliseconds 6000

# 面板可能还开着（上一轮留下的）：开着就别再点，否则会把它关掉
if ((FindPanel) -eq [IntPtr]::Zero) {
    [OV3]::SetCursorPos([int]($W - 730), [int]($H - 34)) | Out-Null
    Start-Sleep -Milliseconds 150
    [OV3]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 80
    [OV3]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 900
}

$hp = FindPanel
if ($hp -eq [IntPtr]::Zero) { "panel not found"; if (-not $p.HasExited) { $p.Kill() }; exit 1 }
$r = New-Object OV3+R
[OV3]::GetWindowRect($hp, [ref]$r) | Out-Null
"panel: $($r.L),$($r.T) $($r.Rr - $r.L)x$($r.B - $r.T)"

$w = $r.Rr - $r.L
$hgt = $r.B - $r.T
$src = New-Object System.Drawing.Bitmap $w, $hgt
$g1 = [System.Drawing.Graphics]::FromImage($src)
$g1.CopyFromScreen($r.L, $r.T, 0, 0, $src.Size)
$g1.Dispose()

$big = New-Object System.Drawing.Bitmap ($w * 3), ($hgt * 3)
$g2 = [System.Drawing.Graphics]::FromImage($big)
$g2.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::NearestNeighbor
$g2.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::Half
$g2.DrawImage($src, 0, 0, ($w * 3), ($hgt * 3))
$g2.Dispose()
$big.Save("$out\panel_zoom.png", [System.Drawing.Imaging.ImageFormat]::Png)
$src.Dispose(); $big.Dispose()

if (-not $p.HasExited) { $p.Kill() }
"OK"
