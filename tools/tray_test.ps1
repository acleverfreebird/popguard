# Tray integration check (ASCII only to avoid PS 5.1 encoding issues).
# Starts the app, locates the tray icon, captures the tray area, closes the main
# window (should go to tray), verifies the process is still alive, captures again.
param([string]$Exe = 'E:\de-fillter\defilter.exe', [string]$Dir = 'E:\de-fillter\tools\shots')

Get-Process defilter -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 1

Add-Type @"
using System; using System.Runtime.InteropServices;
public class Tray {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] public struct NII { public uint cbSize; public IntPtr hWnd; public uint uID; public Guid guid; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("shell32.dll")] public static extern int Shell_NotifyIconGetRect(ref NII id, out RECT r);
}
"@
[Tray]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
"screen      : $($screen.Width)x$($screen.Height)"

function Shot([string]$name) {
  $w = 900; $h = 80
  $bmp = New-Object System.Drawing.Bitmap $w, $h
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($screen.Width - $w, $screen.Height - $h, 0, 0, $bmp.Size)
  $bmp.Save((Join-Path $Dir $name)); $g.Dispose(); $bmp.Dispose()
}
function IconRect([IntPtr]$tray) {
  $nii = New-Object Tray+NII
  $nii.cbSize = [System.Runtime.InteropServices.Marshal]::SizeOf($nii)
  $nii.hWnd = $tray; $nii.uID = 1
  $r = New-Object Tray+RECT
  $hr = [Tray]::Shell_NotifyIconGetRect([ref]$nii, [ref]$r)
  "icon rect   : hr=0x{0:X8}  ({1},{2})-({3},{4})" -f $hr, $r.L, $r.T, $r.R, $r.B
}

$p = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 5
$p.Refresh()
$main = $p.MainWindowHandle
$trayHwnd = [Tray]::FindWindowW('DeFilterTrayWindow', $null)
"main hwnd   : $main"
"tray hwnd   : $trayHwnd"
if ($trayHwnd -eq [IntPtr]::Zero) { "FAIL: tray window not created"; Stop-Process -Id $p.Id -Force; exit 1 }
IconRect $trayHwnd
Shot 'tray_before.png'

# Close main window -> should hide to tray, process stays alive.
[Tray]::SendMessageW($main, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
Start-Sleep -Milliseconds 1200
$p.Refresh()
$alive = -not $p.HasExited
"process alive after close : $alive"
"main visible after close : " + [Tray]::IsWindowVisible($main)
IconRect $trayHwnd
Shot 'tray_after.png'

if ($alive) { Stop-Process -Id $p.Id -Force; exit 0 } else { exit 2 }
