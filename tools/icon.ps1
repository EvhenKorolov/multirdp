# Рисует icons/icon.ico: две карточки рабочих столов.
Add-Type -AssemblyName System.Drawing
function New-Card($g, $x, $y, $w, $h, $r, $color) {
  $p = [System.Drawing.Drawing2D.GraphicsPath]::new(); $d = 2 * $r
  $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
  $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90); $p.CloseFigure()
  $g.FillPath([System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml($color)), $p)
}
$images = foreach ($s in 16, 24, 32, 48, 64, 256) {
  $b = [System.Drawing.Bitmap]::new($s, $s); $g = [System.Drawing.Graphics]::FromImage($b)
  $g.SmoothingMode = 'AntiAlias'; $g.ScaleTransform($s / 32, $s / 32)
  New-Card $g 9 3 21 15 3.5 '#e76624'
  New-Card $g 5.5 7.5 21 15 3.5 '#00a888'
  New-Card $g 1 11 23 16.5 4 '#101315'
  New-Card $g 2 12 21 14.5 3.2 '#338ced'
  $pen = [System.Drawing.Pen]::new([System.Drawing.Color]::White, 2.4); $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
  $g.DrawLines($pen, [System.Drawing.PointF[]]@([System.Drawing.PointF]::new(7, 16), [System.Drawing.PointF]::new(10.5, 19.2), [System.Drawing.PointF]::new(7, 22.4)))
  $g.DrawLine($pen, 13.5, 22.4, 18, 22.4)
  $m = [IO.MemoryStream]::new(); $b.Save($m, 'Png'); , @{ Size = $s; Data = $m.ToArray() }
}
$out = [IO.MemoryStream]::new(); $w = [IO.BinaryWriter]::new($out)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$images.Count); $at = 6 + 16 * $images.Count
foreach ($i in $images) {
  $w.Write([byte]($i.Size % 256)); $w.Write([byte]($i.Size % 256)); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32)
  $w.Write([uint32]$i.Data.Length); $w.Write([uint32]$at); $at += $i.Data.Length
}
foreach ($i in $images) { $w.Write([byte[]]$i.Data) }
[IO.File]::WriteAllBytes("$PSScriptRoot\..\icons\icon.ico", $out.ToArray())
