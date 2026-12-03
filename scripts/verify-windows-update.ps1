param(
  [Parameter(Mandatory)] [ValidatePattern('\A[\w.-]+/[\w.-]+\z')] [string]$Repository,
  [Parameter(Mandatory)] [ValidatePattern('\A[0-9]+\.[0-9]+\.[0-9]+\z')] [string]$Version,
  [Parameter(Mandatory)] [string]$AssetsPath,
  [string]$ConfigPath = (Join-Path $PSScriptRoot '../src-tauri/tauri.conf.json')
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$installerName = "pc-timer-$Version-windows-x64-setup.exe"
$installer = Join-Path $AssetsPath $installerName
$signature = (Get-Content -Raw -LiteralPath "$installer.sig").Trim()
$manifest = Get-Content -Raw -LiteralPath (Join-Path $AssetsPath 'latest.json') | ConvertFrom-Json -AsHashtable
$platform = $manifest.platforms.'windows-x86_64'
$assetUrl = "https://github.com/$Repository/releases/download/v$Version/$installerName"
if ($manifest.version -isnot [string] -or $manifest.version -cne $Version -or
  $platform.url -isnot [string] -or $platform.url -cne $assetUrl -or
  $platform.signature -isnot [string] -or $platform.signature -cne $signature) {
  throw 'The update manifest does not match the versioned installer and signature.'
}

$tauriConfig = Get-Content -Raw -LiteralPath $ConfigPath | ConvertFrom-Json -AsHashtable
$publicKey = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($tauriConfig.plugins.updater.pubkey)) -split '\r?\n'
if ($publicKey.Count -lt 2) {
  throw 'The updater public key configured in tauri.conf.json is invalid.'
}

$signatureFile = New-TemporaryFile
try {
  [IO.File]::WriteAllBytes($signatureFile.FullName, [Convert]::FromBase64String($signature))
  $trustedComment = & minisign -V -Q -m $installer -P $publicKey[1] -x $signatureFile.FullName
  if (($trustedComment -csplit "`t")[-1] -cne "version:$Version") {
    throw "The verified installer signature does not declare version $Version."
  }
} finally {
  Remove-Item -LiteralPath $signatureFile.FullName
}
