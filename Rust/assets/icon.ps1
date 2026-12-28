using namespace System.Drawing
using namespace System.Drawing.Drawing2D
using namespace System.Drawing.Imaging
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$all=@()
foreach($size in @(16,20,24,32,40,48,64,96,128,256)){
 $canvas=[Bitmap]::new(1024,1024)
 $g=[Graphics]::FromImage($canvas)
 $g.SmoothingMode='AntiAlias'
 $g.ScaleTransform(4,4)
 $shape=[GraphicsPath]::new()
 $shape.AddArc(4,4,112,112,180,90)
 $shape.AddArc(140,4,112,112,270,90)
 $shape.AddArc(140,140,112,112,0,90)
 $shape.AddArc(4,140,112,112,90,90)
 $shape.CloseFigure()
 $bg=[LinearGradientBrush]::new([Point]::new(50,4),[Point]::new(190,250),[Color]::FromArgb(62,111,255),[Color]::FromArgb(20,26,92))
 $g.FillPath($bg,$shape)
 $g.DrawPath([Pen]::new([Color]::FromArgb(90,172,218,255),2),$shape)
 $w=if($size -le 24){22}else{18}
 function Draw-Trace([string]$color,[int[]]$coords){
 $pen=[Pen]::new([ColorTranslator]::FromHtml($color),$w)
 $pen.StartCap='Round';$pen.EndCap='Round';$pen.LineJoin='Round'
 $points=for($i=0;$i -lt $coords.Count;$i+=2){[Point]::new($coords[$i],$coords[$i+1])}
 $g.DrawLines($pen,[Point[]]$points)
 $pen.Dispose()
 }
 Draw-Trace '#ffffff' @(37,146,62,146,90,73,125,73)
 Draw-Trace '#ffffff' @(73,117,104,117,122,153)
 Draw-Trace '#40F4D1' @(100,194,160,72,183,151,217,151)
 $g.FillEllipse([SolidBrush]::new([Color]::FromArgb(65,245,211)),147,175,24,24)
 $g.Dispose();$bg.Dispose();$shape.Dispose()
 $bitmap=[Bitmap]::new($size,$size)
 $gg=[Graphics]::FromImage($bitmap)
 $gg.InterpolationMode='HighQualityBicubic';$gg.PixelOffsetMode='Half'
 $gg.DrawImage($canvas,0,0,$size,$size)
 $gg.Dispose();$canvas.Dispose()
 $stream=[IO.MemoryStream]::new()
 $bitmap.Save($stream,[ImageFormat]::Png)
 $all+=@{size=$size;bytes=$stream.ToArray()}
 if($size -eq 256){[IO.File]::WriteAllBytes("$PSScriptRoot\TraceDesk.png",$stream.ToArray())}
 $stream.Dispose();$bitmap.Dispose()
}
$writer=[IO.BinaryWriter]::new([IO.File]::Create("$PSScriptRoot\TraceDesk.ico"))
$writer.Write([uint16]0);$writer.Write([uint16]1);$writer.Write([uint16]$all.Count)
$offset=6+16*$all.Count
foreach($im in $all){
 $n=[byte]($im.size%256)
 $writer.Write($n);$writer.Write($n);$writer.Write([uint16]0)
 $writer.Write([uint16]1);$writer.Write([uint16]32)
 $writer.Write([int]$im.bytes.Length);$writer.Write([int]$offset)
 $offset+=$im.bytes.Length
}
foreach($im in $all){$writer.Write([byte[]]$im.bytes)}
$writer.Dispose()
