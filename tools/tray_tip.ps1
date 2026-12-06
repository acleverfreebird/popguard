# Tray tooltip check via UI Automation (ASCII only).
# Explorer exposes each notification-area button with Name == tooltip text.
param([string]$Exe = 'E:\de-fillter\popguard.exe')
Get-Process popguard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 1
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$p = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 4
$root = [System.Windows.Automation.AutomationElement]::RootElement
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, 'Shell_TrayWnd')
$bar = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if ($null -eq $bar) { "taskbar not found"; Stop-Process -Id $p.Id -Force; exit 1 }
$all = $bar.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
foreach ($e in $all) {
  $n = $e.Current.Name
  if ($n -like '*PopGuard*') { "tray button: name='$n' class=$($e.Current.ClassName) type=$($e.Current.ControlType.ProgrammaticName)" }
}
Stop-Process -Id $p.Id -Force
