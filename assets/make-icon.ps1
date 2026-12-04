# Genera assets/icon.png (256 px) y assets/icon.ico (16-256 px) del icono de PathShift.
# Uso:  pwsh -File assets/make-icon.ps1
Add-Type -AssemblyName System.Drawing

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    $p
}

# Dibuja el icono en un lienzo de $size px (el diseño está en unidades de 256).
function New-Icon([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 256.0
    $g.ScaleTransform($s, $s)

    $blue = [System.Drawing.Color]::FromArgb(255, 37, 99, 235)
    $teal = [System.Drawing.Color]::FromArgb(255, 20, 184, 166)

    # Fondo: cuadrado redondeado con degradado azul -> turquesa.
    $bg = New-RoundRect 8 8 240 240 52
    $grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        (New-Object System.Drawing.PointF(8, 8)), (New-Object System.Drawing.PointF(248, 248)), $blue, $teal)
    $g.FillPath($grad, $bg)

    # Carpeta blanca (pestaña + cuerpo).
    $white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
    $g.FillPath($white, (New-RoundRect 46 62 76 40 12))
    $g.FillPath($white, (New-RoundRect 46 80 164 118 16))

    # Flecha "shift" dentro de la carpeta, del color del degradado.
    $arrowBrush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        (New-Object System.Drawing.PointF(78, 0)), (New-Object System.Drawing.PointF(182, 0)), $blue, $teal)
    $pen = New-Object System.Drawing.Pen($arrowBrush, 20)
    $pen.StartCap = 'Round'
    $g.DrawLine($pen, 82, 139, 146, 139)
    $head = New-Object System.Drawing.Drawing2D.GraphicsPath
    $head.AddPolygon([System.Drawing.PointF[]]@(
        (New-Object System.Drawing.PointF(138, 107)),
        (New-Object System.Drawing.PointF(184, 139)),
        (New-Object System.Drawing.PointF(138, 171))))
    $g.FillPath($arrowBrush, $head)

    $g.Dispose()
    $bmp
}

function Get-PngBytes([System.Drawing.Bitmap]$bmp) {
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    , $ms.ToArray()   # la coma evita que PowerShell desarme el byte[]
}

$dir = $PSScriptRoot
$big = New-Icon 256
$big.Save((Join-Path $dir 'icon.png'), [System.Drawing.Imaging.ImageFormat]::Png)

# ICO con entradas PNG (formato válido desde Windows Vista).
$sizes = 16, 24, 32, 48, 64, 128, 256
$images = New-Object 'System.Collections.Generic.List[byte[]]'
foreach ($n in $sizes) { $images.Add((Get-PngBytes (New-Icon $n))) }
$out = New-Object System.IO.MemoryStream
$w = New-Object System.IO.BinaryWriter($out)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $n = $sizes[$i]; $len = $images[$i].Length
    $dim = if ($n -ge 256) { 0 } else { $n }
    $w.Write([byte]$dim); $w.Write([byte]$dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$len); $w.Write([uint32]$offset)
    $offset += $len
}
foreach ($img in $images) { $w.Write($img) }
$w.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $dir 'icon.ico'), $out.ToArray())
"icon.png e icon.ico generados en $dir"
