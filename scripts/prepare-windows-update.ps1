param(
  [Parameter(Mandatory)] [ValidatePattern('\A[\w.-]+/[\w.-]+\z')] [string]$Repository,
  [Parameter(Mandatory)] [ValidatePattern('\A[0-9]+\.[0-9]+\.[0-9]+\z')] [string]$Version,
  [Parameter(Mandatory)] [string]$SignaturePath,
  [Parameter(Mandatory)] [string]$AssetsPath,
  [string]$Notes = ''
)

$ErrorActionPreference = 'Stop'
$installerName = "pc-timer-$Version-windows-x64-setup.exe"
$signatureName = "$installerName.sig"
$signature = (Get-Content -Raw -LiteralPath $SignaturePath).Trim()

$manifest = [ordered]@{
  version = $Version
  pub_date = [DateTimeOffset]::UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", [Globalization.CultureInfo]::InvariantCulture)
  notes = $Notes
  platforms = @{
    'windows-x86_64' = [ordered]@{
      url = "https://github.com/$Repository/releases/download/v$Version/$installerName"
      signature = $signature
    }
  }
}
[IO.File]::WriteAllText((Join-Path $AssetsPath 'latest.json'), ($manifest | ConvertTo-Json -Depth 5) + "`n")
Copy-Item -LiteralPath $SignaturePath -Destination (Join-Path $AssetsPath $signatureName)
foreach ($name in @('latest.json', $signatureName)) {
  $hash = (Get-FileHash -LiteralPath (Join-Path $AssetsPath $name) -Algorithm SHA256).Hash.ToLowerInvariant()
  "$hash  $name"
}
