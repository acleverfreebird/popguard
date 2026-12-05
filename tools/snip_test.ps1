# 截屏选窗端到端验证：假弹窗 -> Ctrl+Alt+S -> 覆盖层 -> 点选 -> 确认卡片 -> Enter 建规则
# 只读写 tools/shots 下的临时配置，不动用户真实配置。
param([string]$Exe = 'E:\de-fillter\target\debug\defilter.exe', [string]$Theme = 'dark')

Add-Type @"
using System; using System.Runtime.InteropServices;
public class S {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern IntPtr FindWindowW(string cls, string title);
  public static IntPtr ByTitle(string title) { return FindWindowW(null, title); }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hh, bool repaint);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flag, uint dx, uint dy, uint data, UIntPtr extra);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rr, B; }
}
"@
[S]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing

$out = 'E:\de-fillter\tools\shots'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$tmp = "$out\snip_config.json"
$utf8 = New-Object System.Text.UTF8Encoding $false
[IO.File]::WriteAllText($tmp, ('{"theme":"' + $Theme + '","intercept_enabled":true,"learn_mode":true,"rules":[]}'), $utf8)
$env:DEFILTER_CONFIG = $tmp
$env:DEFILTER_TAB = 'rules'

function Shot($hwnd, $name) {
    $r = New-Object S+R
    [S]::GetWindowRect($hwnd, [ref]$r) | Out-Null
    $w = $r.Rr - $r.L; $h = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png")
    $g.Dispose(); $bmp.Dispose()
}

function ShotScreen($name) {
    $vs = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $bmp = New-Object System.Drawing.Bitmap $vs.Width, $vs.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($vs.Left, $vs.Top, 0, 0, $bmp.Size)
    $bmp.Save("$out\$name.png")
    $g.Dispose(); $bmp.Dispose()
}

# 1) 启动 DeFilter，等窗口出现
$app = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Milliseconds 3500
$app.Refresh()
$hwnd = $app.MainWindowHandle
if ($hwnd -eq [IntPtr]::Zero) { $hwnd = [S]::ByTitle('DeFilter · 弹窗拦截器') }
if ($hwnd -eq [IntPtr]::Zero) { 'APP_WINDOW_NOT_FOUND'; Stop-Process -Id $app.Id -Force; exit 2 }
[S]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 900
Shot $hwnd '00_main'
'STEP main ok'

# 2) 假弹窗（置顶，标题不含关键词，避免被自动拦截）
$form = New-Object System.Windows.Forms.Form
$form.Text = '某某省流量推广弹窗'
$form.Size = New-Object System.Drawing.Size(520, 240)
$form.StartPosition = 'Manual'
$form.Location = New-Object System.Drawing.Point(700, 430)
$form.TopMost = $true
$form.BackColor = [System.Drawing.Color]::FromArgb(22, 28, 40)
$form.ForeColor = [System.Drawing.Color]::White
$lbl = New-Object System.Windows.Forms.Label
$lbl.Text = '恭喜获得 30 元话费券！立即领取'
$lbl.Font = New-Object System.Drawing.Font('Microsoft YaHei UI', 15)
$lbl.AutoSize = $true
$lbl.Location = New-Object System.Drawing.Point(28, 66)
$form.Controls.Add($lbl)
$form.Show()
[System.Windows.Forms.Application]::DoEvents()
Start-Sleep -Milliseconds 500
'STEP popup ok'

# 3) 全局热键 Ctrl+Alt+S
[S]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 300
[System.Windows.Forms.SendKeys]::SendWait('^%s')
Start-Sleep -Milliseconds 1500
ShotScreen '01_overlay'
'STEP overlay ok'

# 4) 单击假弹窗标题栏
[S]::SetCursorPos(960, 452) | Out-Null
Start-Sleep -Milliseconds 500
[S]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 60
[S]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
Start-Sleep -Milliseconds 1600
Shot $hwnd '02_pick_card'
'STEP pick ok'

# 5) Enter 直接建规则，再取一张规则列表
[System.Windows.Forms.SendKeys]::SendWait('~')
Start-Sleep -Milliseconds 1200
Shot $hwnd '03_rule_added'
'STEP enter ok'

# 5.1) 切到「实时日志」看表头与记录行
[System.Windows.Forms.SendKeys]::SendWait('^2')
Start-Sleep -Milliseconds 900
Shot $hwnd '04_logs'
'STEP logs ok'

# 6) 结果核对：临时配置里应出现一条新规则
Start-Sleep -Milliseconds 800
$cfg = [IO.File]::ReadAllText($tmp, $utf8)
if ($cfg -match 'SDL_app|某某省流量推广弹窗') { "CONFIG_HAS_RULE: yes" } else { "CONFIG_HAS_RULE: no" }
"CONFIG: $cfg"

Stop-Process -Id $app.Id -Force
$form.Close()
Remove-Item $tmp -Force -ErrorAction SilentlyContinue
Get-ChildItem $out -Filter *.png | Select-Object Name, Length
