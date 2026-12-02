# Turns logo-grid.txt into icon.png (256), logo-512.png, logo-16.png and icon.ico.
# Usage: powershell -ExecutionPolicy Bypass -File assets\make-icons.ps1
Add-Type -AssemblyName System.Drawing
$here = $PSScriptRoot
$rows = Get-Content (Join-Path $here "logo-grid.txt") | Where-Object { $_ -and -not $_.StartsWith("#") }
# Case-sensitive on purpose: g and G are different colours.
$colors = New-Object System.Collections.Hashtable ([StringComparer]::Ordinal)
$colors['k'] = [System.Drawing.Color]::FromArgb(255, 42, 34, 51)
$colors['w'] = [System.Drawing.Color]::FromArgb(255, 255, 246, 248)
$colors['p'] = [System.Drawing.Color]::FromArgb(255, 255, 143, 171)
$colors['g'] = [System.Drawing.Color]::FromArgb(255, 108, 196, 86)
$colors['G'] = [System.Drawing.Color]::FromArgb(255, 70, 150, 60)
$colors['d'] = [System.Drawing.Color]::FromArgb(255, 160, 112, 70)
$colors['D'] = [System.Drawing.Color]::FromArgb(255, 124, 82, 48)
$badge = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 76, 58, 88))
# Big icons sit on a badge of 20x20 cells with cut corners; small ones are bare
# so every pixel of the art stays at least one screen pixel.
function Render([int]$size) {
    $n = 16; $pad = 0
    if ($size -ge 60) { $n = 20; $pad = 2 }
    $scale = [Math]::Max(1, [Math]::Floor($size / $n))
    $off = [Math]::Floor(($size - $n * $scale) / 2)
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gfx = [System.Drawing.Graphics]::FromImage($bmp)
    if ($pad -gt 0) {
        for ($y = 0; $y -lt $n; $y++) { for ($x = 0; $x -lt $n; $x++) {
            $edge = [Math]::Min($x, $n - 1 - $x) + [Math]::Min($y, $n - 1 - $y)
            if ($edge -ge 3) { $gfx.FillRectangle($badge, $off + $x * $scale, $off + $y * $scale, $scale, $scale) }
        } }
    }
    for ($y = 0; $y -lt 16; $y++) {
        for ($x = 0; $x -lt 16; $x++) {
            $ch = [string]$rows[$y][$x]
            if ($colors.ContainsKey($ch)) {
                $b = New-Object System.Drawing.SolidBrush $colors[$ch]
                $gfx.FillRectangle($b, $off + ($x + $pad) * $scale, $off + ($y + $pad) * $scale, $scale, $scale)
                $b.Dispose()
            }
        }
    }
    $gfx.Dispose()
    return $bmp
}
function PngBytes($bmp) { $ms = New-Object System.IO.MemoryStream; $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png); return ,$ms.ToArray() }
(Render 256).Save((Join-Path $here "icon.png"), [System.Drawing.Imaging.ImageFormat]::Png)
(Render 512).Save((Join-Path $here "logo-512.png"), [System.Drawing.Imaging.ImageFormat]::Png)
(Render 16).Save((Join-Path $here "logo-16.png"), [System.Drawing.Imaging.ImageFormat]::Png)
# .ico with PNG entries
$sizes = 16, 24, 32, 48, 64, 128, 256
$pngs = @(); foreach ($s in $sizes) { $pngs += ,(PngBytes (Render $s)) }
$ms = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter $ms
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $b = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
    $w.Write([byte]$b); $w.Write([byte]$b); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$pngs[$i].Length); $w.Write([uint32]$offset)
    $offset += $pngs[$i].Length
}
foreach ($p in $pngs) { $w.Write($p) }
[System.IO.File]::WriteAllBytes((Join-Path $here "icon.ico"), $ms.ToArray())
"icons written"
