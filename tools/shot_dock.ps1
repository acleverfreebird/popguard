# Dock verification: launch with a temp config, capture expanded -> click fold arrow -> collapsed -> hover to reopen.
Add-Type @"
using System; using System.Text; using System.Runtime.InteropServices;
public class DK {
  public delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool EnumWindows(Cb cb, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int dx, int dy, uint d, IntPtr e);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
}
"@
[DK]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$tmp = "$out\dock_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
$tpl = [IO.File]::ReadAllText("E:\de-fillter\popguard_config.json", $utf8)
$text = $tpl -replace '"theme"\s*:\s*"[A-Za-z]+"', '"theme": "light"'
if ($text -notmatch 'dock_visible') {
    $text = $text -replace '^\s*\{', "{`n  `"dock_visible`": true,`n  `"dock_auto_hide`": true,"
}
[IO.File]::WriteAllText($tmp, $text, $utf8)
if (Test-Path "$out\popguard_dock.json") { Remove-Item "$out\popguard_dock.json" -Force }

function Launch([string]$exe, [string]$cfg) {
    [Environment]::SetEnvironmentVariable("POPGUARD_CONFIG", $cfg, "Process")
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.UseShellExecute = $false
    return [System.Diagnostics.Process]::Start($psi)
}

function Rect($h) {
    $r = New-Object DK+R
    [DK]::GetWindowRect($h, [ref]$r) | Out-Null
    return $r
}

function FindDock() {
    $script:found = [IntPtr]::Zero
    $cb = [DK+Cb] {
        param($h, $l)
        $sb = New-Object System.Text.StringBuilder 256
        [DK]::GetClassName($h, $sb, 256) | Out-Null
        if ($sb.ToString() -eq "PopGuardDockWindow") { $script:found = $h }
        return $true
    }
    [DK]::EnumWindows($cb, [IntPtr]::Zero) | Out-Null
    return $script:found
}

function Cap([string]$name, [int]$x, [int]$y, [int]$w, [int]$hgt) {
    $bmp = New-Object System.Drawing.Bitmap $w, $hgt
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 400
$p = Launch "E:\de-fillter\target\release\popguard.exe" $tmp
Start-Sleep -Milliseconds 3200
"alive: " + (-not $p.HasExited)

$hwnd = FindDock
if ($hwnd -eq [IntPtr]::Zero) { "DOCK: window not found"; if (-not $p.HasExited) { $p.Kill() }; exit 1 }

$r = Rect $hwnd
$bw = $r.Rr - $r.L
$bh = $r.B - $r.T
"DOCK expanded: $($r.L),$($r.T) size ${bw}x${bh}"
Cap "dock_expanded" ($r.L - 16) ($r.T - 16) ($bw + 32) ($bh + 32)

$cx = [int]($r.L + $bw * 19.0 / 144.0)
$cy = [int]($r.T + $bh / 2)
[DK]::SetCursorPos($cx, $cy) | Out-Null
Start-Sleep -Milliseconds 250
[DK]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
Start-Sleep -Milliseconds 80
[DK]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
Start-Sleep -Milliseconds 1200

$r2 = Rect $hwnd
"DOCK collapsed: $($r2.L),$($r2.T) size $($r2.Rr - $r2.L)x$($r2.B - $r2.T)"
Cap "dock_collapsed" ($r2.L - 120) ($r2.T - 16) 176 ($bh + 32)

[DK]::SetCursorPos(($r2.Rr - 3), $cy) | Out-Null
Start-Sleep -Milliseconds 1200
$r3 = Rect $hwnd
"DOCK reopened: $($r3.L),$($r3.T) size $($r3.Rr - $r3.L)x$($r3.B - $r3.T)"
Cap "dock_reopened" ($r3.L - 16) ($r3.T - 16) ($bw + 32) ($bh + 32)

$tx = [int]($r3.L + $bw * 53.0 / 144.0)
[DK]::SetCursorPos($tx, $cy) | Out-Null
Start-Sleep -Milliseconds 200
[DK]::mouse_event(0x0002, 0, 0, 0, [IntPtr]::Zero)
Start-Sleep -Milliseconds 80
[DK]::mouse_event(0x0004, 0, 0, 0, [IntPtr]::Zero)
Start-Sleep -Milliseconds 900
Cap "dock_paused" ($r3.L - 16) ($r3.T - 16) ($bw + 32) ($bh + 32)

if (-not $p.HasExited) { $p.Kill() }
"OK"
