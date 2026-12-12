# End-to-end portable update test:
#   1. copy the debug exe into tools\porttest (a fake "installed app" folder)
#   2. run it against the local fixture (127.0.0.1:8765, v9.9.9)
#   3. let it auto-check + auto-download, then click 立即重启并安装
#   4. verify the exe in that folder was replaced by the fixture payload
# ASCII only: PowerShell 5.1 reads this file as ANSI on some hosts.
$ErrorActionPreference = 'Stop'
Add-Type @"
using System; using System.Runtime.InteropServices;
public class W7 {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, int data, UIntPtr extra);
}
"@
[W7]::SetProcessDPIAware() | Out-Null

$dir = 'E:\de-fillter\tools\porttest'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
Remove-Item "$dir\*" -Force -ErrorAction SilentlyContinue
Copy-Item 'E:\de-fillter\target\debug\popguard.exe' "$dir\popguard.exe" -Force

$utf8 = New-Object System.Text.UTF8Encoding $false
$obj = [IO.File]::ReadAllText('E:\de-fillter\popguard_config.json', $utf8) | ConvertFrom-Json
$obj.theme = 'light'
$obj | Add-Member -NotePropertyName auto_update_check -NotePropertyValue $true -Force
$obj | Add-Member -NotePropertyName auto_update_download -NotePropertyValue $true -Force
$obj | Add-Member -NotePropertyName last_update_check -NotePropertyValue 0 -Force
[IO.File]::WriteAllText("$dir\popguard_config.json", ($obj | ConvertTo-Json -Depth 8), $utf8)

$before = (Get-FileHash "$dir\popguard.exe" -Algorithm SHA256).Hash.ToLower()
$fixtureHash = (Get-FileHash 'E:\de-fillter\tools\updfix\PopGuard-9.9.9-portable.exe' -Algorithm SHA256).Hash.ToLower()

$env:POPGUARD_CONFIG = "$dir\popguard_config.json"
$env:POPGUARD_TAB = 'settings'
$env:POPGUARD_UPDATE_API = 'http://127.0.0.1:8765/releases/latest'

$p = Start-Process -FilePath "$dir\popguard.exe" -PassThru
Start-Sleep -Seconds 3
$p.Refresh()
$hwnd = $p.MainWindowHandle
[W7]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, 1120, 1010, 0x0040) | Out-Null
[W7]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Seconds 12

[W7]::SetCursorPos(560, 500) | Out-Null
for ($i = 0; $i -lt 3; $i++) {
    [W7]::mouse_event(0x0800, 0, 0, -360, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
}
Start-Sleep -Milliseconds 800

$r = New-Object W7+R
[W7]::GetWindowRect($hwnd, [ref]$r) | Out-Null
$x = $r.L + 870
$y = $r.T + 515
[W7]::SetCursorPos($x, $y) | Out-Null
Start-Sleep -Milliseconds 300
[W7]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)   # left down
Start-Sleep -Milliseconds 80
[W7]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)   # left up
Write-Output "clicked at $x,$y"

Start-Sleep -Seconds 8
$after = (Get-FileHash "$dir\popguard.exe" -Algorithm SHA256).Hash.ToLower()
Write-Output "before=$before"
Write-Output "fixture=$fixtureHash"
Write-Output "after=$after"
Write-Output ("replaced=" + ($after -eq $fixtureHash))
Get-ChildItem $dir | Select-Object Name, Length | Format-Table -AutoSize
Get-Process -Name popguard -ErrorAction SilentlyContinue |
    Select-Object Id, Path | Format-Table -AutoSize

# stop whatever got restarted, then clean the folder
Get-Process -Name popguard -ErrorAction SilentlyContinue | ForEach-Object {
    if ($_.Path -like "$dir\*") { Stop-Process -Id $_.Id -Force }
}
Start-Sleep -Milliseconds 500
Remove-Item "$dir\*" -Force -ErrorAction SilentlyContinue
