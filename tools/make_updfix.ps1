# Build the local auto-update fixture (fake GitHub Release) used by
# shot_update_fixture.ps1 / shot_apply_test.ps1.
#
#   powershell -File tools\make_updfix.ps1
#   python -m http.server 8765 --bind 127.0.0.1 --directory tools\updfix
#
# The fixture advertises v9.9.9 and serves the given exe as the portable asset,
# so the running app sees "new version available" without touching GitHub.
# ASCII only: PowerShell 5.1 reads this file as ANSI on some hosts.
param(
    [string]$Exe = 'E:\de-fillter\target\debug\popguard.exe',
    [int]$Port = 8765,
    [string]$Version = '9.9.9'
)
$ErrorActionPreference = 'Stop'
$dir = Split-Path -Parent $MyInvocation.MyCommand.Path
$fix = Join-Path $dir 'updfix'
New-Item -ItemType Directory -Force -Path (Join-Path $fix 'releases') | Out-Null

$name = "PopGuard-$Version-portable.exe"
Copy-Item $Exe (Join-Path $fix $name) -Force
$file = Get-Item (Join-Path $fix $name)
$hash = (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLower()
"$hash  $name" | Set-Content (Join-Path $fix 'SHA256SUMS.txt') -Encoding ascii

$base = "http://127.0.0.1:$Port"
$json = '{"tag_name":"v' + $Version + '","name":"PopGuard ' + $Version + '","body":"本地夹具：验证自动更新的检查 / 下载 / 校验链路。","html_url":"' + $base + '/page","assets":[{"name":"' + $name + '","browser_download_url":"' + $base + '/' + $name + '","size":' + $file.Length + '}]}'
$utf8 = New-Object System.Text.UTF8Encoding $false
[IO.File]::WriteAllText((Join-Path $fix 'releases\latest'), $json, $utf8)

Write-Output "fixture ready: $fix"
Write-Output "  asset  $name ($($file.Length) bytes)"
Write-Output "  sha256 $hash"
Write-Output "serve: python -m http.server $Port --bind 127.0.0.1 --directory `"$fix`""
Write-Output "point the app at it with POPGUARD_UPDATE_API=$base/releases/latest"
