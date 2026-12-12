# Tray verification: launch, dump NotifyIconSettings prefs, capture taskbar right end.
Add-Type @"
using System; using System.Runtime.InteropServices;
public class TB {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
}
"@
[TB]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = "E:\de-fillter\tools\shots"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$exe = "E:\de-fillter\target\release\popguard.exe"

function Launch([string]$exe, [string]$cfg) {
    [Environment]::SetEnvironmentVariable("POPGUARD_CONFIG", $cfg, "Process")
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exe
    $psi.UseShellExecute = $false
    return [System.Diagnostics.Process]::Start($psi)
}

function Cap([string]$name, [int]$x, [int]$y, [int]$w, [int]$h) {
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png", [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
$p = Launch $exe "$out\dock_config.json"
Start-Sleep -Milliseconds 5200

$sw = [TB]::GetSystemMetrics(0)
$sh = [TB]::GetSystemMetrics(1)
"screen: ${sw}x${sh}"
Cap "tray_right" ($sw - 1000) ($sh - 140) 1000 140

$root = "HKCU:\Control Panel\NotifyIconSettings"
if (Test-Path $root) {
    Get-ChildItem $root | ForEach-Object {
        $k = $_
        $path = (Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue).ExecutablePath
        if ($path -and ($path -like "*popguard*")) {
            $uid = (Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue).UID
            $prom = (Get-ItemProperty $k.PSPath -ErrorAction SilentlyContinue).IsPromoted
            "icon uid=$uid promoted=$prom path=$path"
        }
    }
} else { "no NotifyIconSettings key" }

if (-not $p.HasExited) { $p.Kill() }
"OK"
