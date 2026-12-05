param([string]$In, [int]$X, [int]$Y, [int]$W, [int]$H, [int]$Scale = 2, [string]$Out)
Add-Type -AssemblyName System.Drawing
$src = New-Object System.Drawing.Bitmap $In
$bmp = New-Object System.Drawing.Bitmap ($W * $Scale), ($H * $Scale)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.InterpolationMode = 'NearestNeighbor'
$g.DrawImage($src, (New-Object System.Drawing.Rectangle 0, 0, ($W * $Scale), ($H * $Scale)), (New-Object System.Drawing.Rectangle $X, $Y, $W, $H), 'Pixel')
$bmp.Save($Out)
$g.Dispose(); $bmp.Dispose(); $src.Dispose()
"saved $Out"
