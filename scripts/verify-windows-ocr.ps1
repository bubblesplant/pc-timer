#Requires -Version 7.4

param([Parameter(Mandatory)] [string] $ResourceDirectory)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-StrictMode -Version Latest

$resource = (Resolve-Path -LiteralPath $ResourceDirectory).Path
$executable = Join-Path $resource 'tesseract.exe'
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$dumpbin = & $vswhere -latest -version '[17.0,18.0)' -products '*' `
  -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe' |
  Select-Object -First 1
if (-not $dumpbin) { throw 'Could not find the Visual Studio 2022 x64 PE inspection tool.' }
$pe = & $dumpbin /NOLOGO /HEADERS /DEPENDENTS $executable
if (-not ($pe -match '^\s*8664 machine \(x64\)')) { throw 'Expected a Windows x64 OCR engine.' }
$imports = @($pe | ForEach-Object { if ($_ -match '^\s+([a-z0-9_.-]+\.dll)\s*$') { $Matches[1] } })
$systemImports = @('KERNEL32.dll', 'ADVAPI32.dll', 'USER32.dll', 'SHELL32.dll', 'SHLWAPI.dll', 'GDI32.dll', 'OLE32.dll')
if (-not $imports -or ($imports | Where-Object { $_ -notin $systemImports })) {
  throw "The standalone OCR engine may only import Windows system DLLs. Found: $($imports -join ', ')"
}

Add-Type -AssemblyName System.Drawing.Common

function Write-FixtureGlyph($Graphics, $Pen, [int] $Left, [object[]] $Strokes) {
  foreach ($stroke in $Strokes) {
    $points = for ($index = 0; $index -lt $stroke.Length; $index += 2) {
      [Drawing.Point]::new(($Left + $stroke[$index]), (125 + $stroke[$index + 1]))
    }
    $Graphics.DrawLines($Pen, [Drawing.Point[]]$points)
  }
}

function New-OcrFixture {
  $width = 720
  $height = 250
  $header = [Text.Encoding]::ASCII.GetBytes("P6`n$width $height`n255`n")
  $byteCount = $width * $height * 3
  $image = [byte[]]::new($header.Length + $byteCount)
  $header.CopyTo($image, 0)
  $bitmap = [Drawing.Bitmap]::new($width, $height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  $font = [Drawing.Font]::new('Arial', 58, [Drawing.FontStyle]::Bold, [Drawing.GraphicsUnit]::Pixel)
  $pen = [Drawing.Pen]::new([Drawing.Color]::Black, 9)
  try {
    $graphics.Clear([Drawing.Color]::White)
    $graphics.TextRenderingHint = [Drawing.Text.TextRenderingHint]::SingleBitPerPixelGridFit
    $graphics.DrawString('HELLO WORLD', $font, [Drawing.Brushes]::Black, 24, 24)
    $pen.StartCap = $pen.EndCap = [Drawing.Drawing2D.LineCap]::Round
    $pen.LineJoin = [Drawing.Drawing2D.LineJoin]::Round
    Write-FixtureGlyph $graphics $pen 30 @(
      @(8, 20, 79, 20, 79, 58, 8, 58, 8, 20),
      @(43, 5, 43, 85)
    )
    Write-FixtureGlyph $graphics $pen 130 @(
      @(41, 8, 49, 20),
      @(5, 28, 86, 28),
      @(62, 30, 58, 45, 50, 58, 34, 73, 8, 84),
      @(23, 36, 31, 53, 42, 67, 61, 77, 84, 86)
    )
    $graphics.Flush([Drawing.Drawing2D.FlushIntention]::Sync)
    $pixels = $bitmap.LockBits([Drawing.Rectangle]::new(0, 0, $width, $height),
      [Drawing.Imaging.ImageLockMode]::ReadOnly, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
    try {
      if ($pixels.Stride -ne ($width * 3)) { throw 'Unexpected OCR fixture stride.' }
      [Runtime.InteropServices.Marshal]::Copy($pixels.Scan0, $image, $header.Length, $byteCount)
    } finally {
      $bitmap.UnlockBits($pixels)
    }
    return ,$image
  } finally {
    $pen.Dispose()
    $font.Dispose()
    $graphics.Dispose()
    $bitmap.Dispose()
  }
}

function Invoke-OcrFixture([string] $Language, [byte[]] $Image) {
  $start = [Diagnostics.ProcessStartInfo]::new($executable)
  $start.UseShellExecute = $false
  $start.CreateNoWindow = $true
  $start.WorkingDirectory = $resource
  $start.RedirectStandardInput = $true
  $start.RedirectStandardOutput = $true
  $start.RedirectStandardError = $true
  $start.StandardOutputEncoding = [Text.Encoding]::UTF8
  $start.StandardErrorEncoding = [Text.Encoding]::UTF8
  $start.Environment.Clear()
  foreach ($argument in @('stdin', 'stdout', '--tessdata-dir', 'tessdata', '-l', $Language, '--oem', '1', '--psm', '11', '-c', 'tessedit_create_tsv=1')) {
    $start.ArgumentList.Add($argument)
  }
  $process = [Diagnostics.Process]::Start($start)
  try {
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    if (-not $process.StandardInput.BaseStream.WriteAsync($Image, 0, $Image.Length).Wait(15000)) {
      throw "OCR test did not read $Language fixture input."
    }
    $process.StandardInput.Close()
    if (-not $process.WaitForExit(15000)) { throw "OCR fixture timed out for $Language." }
    if ($process.ExitCode -ne 0) { throw "OCR test for $Language failed: $($stderr.GetAwaiter().GetResult())" }
    return $stdout.GetAwaiter().GetResult()
  } finally {
    if (-not $process.HasExited) { $process.Kill() }
    $process.Dispose()
  }
}

$fixture = New-OcrFixture
$cases = [ordered]@{ eng = @('HELLOWORLD'); chi_sim = @('中文'); 'eng+chi_sim' = @('HELLOWORLD', '中文') }
foreach ($case in $cases.GetEnumerator()) {
  $tsv = Invoke-OcrFixture $case.Key $fixture
  if (-not $tsv.StartsWith("level`tpage_num`tblock_num`tpar_num`tline_num`tword_num`tleft`ttop`twidth`theight`tconf`ttext")) {
    throw "Expected Tesseract TSV output for $($case.Key)."
  }
  $boxes = @($tsv | ConvertFrom-Csv -Delimiter "`t" | Where-Object { $_.level -eq '5' -and $_.text })
  if (-not $boxes -or ($boxes | Where-Object { [int]$_.left -le 0 -or [int]$_.top -le 0 -or [int]$_.width -le 0 -or [int]$_.height -le 0 })) {
    throw "Missing or invalid OCR word boxes for $($case.Key)."
  }
  $text = ($boxes.text -join '') -replace '\s', ''
  foreach ($expected in $case.Value) {
    if (-not $text.Contains($expected)) { throw "Expected $expected for $($case.Key), found: $text" }
  }
  Write-Host "Verified $($case.Key) offline OCR with $($boxes.Count) word boxes."
}
