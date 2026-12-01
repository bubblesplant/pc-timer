#Requires -Version 7.4

param(
  [string] $CMakePath = 'cmake.exe',
  [string] $WorkRoot,
  [string] $ResourceDirectory
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-StrictMode -Version Latest

if (-not $IsWindows) { throw 'This build requires Windows x64 and Visual Studio 2022 C++ Build Tools.' }

$repository = Split-Path -Parent $PSScriptRoot
if (-not $WorkRoot) { $WorkRoot = Join-Path $repository 'src-tauri/target/ocr-build' }
if (-not $ResourceDirectory) { $ResourceDirectory = Join-Path $repository 'src-tauri/ocr' }
$WorkRoot = [IO.Path]::GetFullPath($WorkRoot)
$ResourceDirectory = [IO.Path]::GetFullPath($ResourceDirectory)
$cmake = (Get-Command -Name $CMakePath -CommandType Application -TotalCount 1).Source
$lock = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'windows-ocr-sources.json') | ConvertFrom-Json -AsHashtable
$cache = Join-Path $WorkRoot 'downloads'
$run = Join-Path $WorkRoot ('b-' + [Guid]::NewGuid().ToString('N').Substring(0, 8))
$staging = Join-Path $run 'ocr'
New-Item -ItemType Directory -Path $cache, $run, (Join-Path $staging 'tessdata'), (Join-Path $staging 'licenses') -Force | Out-Null

function Get-Sha256([string] $Path) {
  (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-LockedFile([string] $Name, [string] $Url, [string] $Digest, [switch] $GitHubContent) {
  $path = Join-Path $cache $Name
  if ((Test-Path -LiteralPath $path -PathType Leaf) -and (Get-Sha256 $path) -ceq $Digest) {
    return $path
  }
  $partial = Join-Path $run "$Name.download"
  $headers = if ($GitHubContent) { @('--header', 'Accept: application/vnd.github.raw+json') } else { @() }
  & curl.exe --fail --show-error --silent --location --proto '=https' --proto-redir '=https' `
    --connect-timeout 20 --max-time 600 --retry 2 @headers --output $partial $Url
  if ((Get-Sha256 $partial) -cne $Digest) { throw "SHA256 mismatch for $Name; no downloaded code was built." }
  Move-Item -LiteralPath $partial -Destination $path -Force
  return $path
}

$leptonicaArchive = Get-LockedFile "$($lock.leptonica.directory).tar.gz" $lock.leptonica.url $lock.leptonica.sha256
$tesseractArchive = Get-LockedFile "$($lock.tesseract.directory).tar.gz" $lock.tesseract.url $lock.tesseract.sha256
$langFiles = @('eng.traineddata', 'chi_sim.traineddata', 'LICENSE')
$modelUri = 'https://api.github.com/repos/tesseract-ocr/tessdata_fast/contents'
foreach ($name in $langFiles) {
  $model = Get-LockedFile "tessdata-fast-$name" "$modelUri/${name}?ref=$($lock.tessdata_fast.commit)" $lock.tessdata_fast[$name] -GitHubContent
  $destination = if ($name -ceq 'LICENSE') { 'licenses/tessdata-fast.txt' } else { "tessdata/$name" }
  Copy-Item -LiteralPath $model -Destination (Join-Path $staging $destination)
}

& tar.exe -xf $leptonicaArchive -C $run
& tar.exe -xf $tesseractArchive -C $run
$leptonica = Join-Path $run $lock.leptonica.directory
$tesseract = Join-Path $run $lock.tesseract.directory
$leptonicaBuild = Join-Path $run 'leptonica-build'
$leptonicaInstall = Join-Path $run 'leptonica-install'
$tesseractBuild = Join-Path $run 'tesseract-build'
$tesseractInstall = Join-Path $run 'tesseract-install'

$common = @(
  '-G', 'Visual Studio 17 2022', '-A', 'x64',
  '-DBUILD_SHARED_LIBS=OFF', '-DSW_BUILD=OFF',
  '-DCMAKE_POLICY_DEFAULT_CMP0091=NEW', '-DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded',
  '-DCMAKE_FIND_USE_PACKAGE_REGISTRY=OFF', '-DCMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY=OFF'
)

Write-Host 'Building a static Leptonica with PNM input (no third-party image libraries).'
& $cmake -S $leptonica -B $leptonicaBuild @common "-DCMAKE_INSTALL_PREFIX=$leptonicaInstall" `
  -DBUILD_PROG=OFF -DENABLE_ZLIB=OFF -DENABLE_PNG=OFF -DENABLE_GIF=OFF -DENABLE_JPEG=OFF `
  -DENABLE_TIFF=OFF -DENABLE_WEBP=OFF -DENABLE_OPENJPEG=OFF
& $cmake --build $leptonicaBuild --config Release --parallel 4
& $cmake --install $leptonicaBuild --config Release

Write-Host 'Building the offline Tesseract LSTM command with a static C runtime.'
$leptonicaConfig = Join-Path $leptonicaInstall 'lib/cmake/leptonica'
& $cmake -S $tesseract -B $tesseractBuild @common "-DCMAKE_INSTALL_PREFIX=$tesseractInstall" `
  "-DLeptonica_DIR=$leptonicaConfig" -DBUILD_TRAINING_TOOLS=OFF -DBUILD_TESTS=OFF -DGRAPHICS_DISABLED=ON `
  -DOPENMP_BUILD=OFF -DENABLE_NATIVE=OFF -DENABLE_CCACHE=OFF `
  -DDISABLE_TIFF=ON -DDISABLE_ARCHIVE=ON -DDISABLE_CURL=ON -DINSTALL_CONFIGS=OFF
& $cmake --build $tesseractBuild --config Release --parallel 4
& $cmake --install $tesseractBuild --config Release

Copy-Item -LiteralPath (Join-Path $tesseractInstall 'bin/tesseract.exe') -Destination $staging
Copy-Item -LiteralPath (Join-Path $tesseract 'LICENSE') -Destination (Join-Path $staging 'licenses/tesseract.txt')
Copy-Item -LiteralPath (Join-Path $tesseract 'AUTHORS') -Destination (Join-Path $staging 'licenses/tesseract-authors.txt')
Copy-Item -LiteralPath (Join-Path $leptonica 'leptonica-license.txt') -Destination (Join-Path $staging 'licenses/leptonica.txt')

& (Join-Path $PSScriptRoot 'verify-windows-ocr.ps1') -ResourceDirectory $staging

$digests = [ordered]@{
  PC_TIMER_OCR_ENGINE_SHA256 = Get-Sha256 (Join-Path $staging 'tesseract.exe')
  PC_TIMER_OCR_ENG_SHA256 = Get-Sha256 (Join-Path $staging 'tessdata/eng.traineddata')
  PC_TIMER_OCR_CHI_SIM_SHA256 = Get-Sha256 (Join-Path $staging 'tessdata/chi_sim.traineddata')
}
$metadata = [ordered]@{
  tesseract = $lock.tesseract
  leptonica = $lock.leptonica
  tessdata_fast = $lock.tessdata_fast
  runtimeSha256 = $digests
}
$metadata | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $staging 'sources.json') -Encoding utf8NoBOM

New-Item -ItemType Directory -Path $ResourceDirectory, (Join-Path $ResourceDirectory 'licenses'), (Join-Path $ResourceDirectory 'tessdata') -Force | Out-Null
$files = @(
  'tesseract.exe', 'sources.json', 'tessdata/eng.traineddata', 'tessdata/chi_sim.traineddata',
  'licenses/tesseract.txt', 'licenses/tesseract-authors.txt', 'licenses/leptonica.txt', 'licenses/tessdata-fast.txt'
)
foreach ($name in $files) {
  $source = Join-Path $staging $name
  $destination = Join-Path $ResourceDirectory $name
  Copy-Item -LiteralPath $source -Destination $destination -Force
  if ((Get-Sha256 $destination) -cne (Get-Sha256 $source)) { throw "Staged resource $name did not match its source." }
}
foreach ($item in $digests.GetEnumerator()) {
  [Environment]::SetEnvironmentVariable($item.Key, $item.Value, 'Process')
  if ($env:GITHUB_ENV) { "$($item.Key)=$($item.Value)" >> $env:GITHUB_ENV }
}
Write-Host "Verified offline OCR resources: $ResourceDirectory"
