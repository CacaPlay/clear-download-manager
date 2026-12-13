$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$scriptPath = Join-Path $Root 'scripts/prepare-windows-binaries.ps1'
$parseErrors = $null
$program = [System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref] $null, [ref] $parseErrors)
if ($parseErrors) { throw ($parseErrors | Out-String) }
$function = $program.Find({
  param($node)
  $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Confirm-ApprovedYtDlpDigest'
}, $false)
if (-not $function) { throw 'Missing the runtime digest check.' }
. ([ScriptBlock]::Create($function.Extent.Text))
$record = (Get-Content -LiteralPath (Join-Path $Root 'third-party-source/corresponding-source.json') -Raw | ConvertFrom-Json).runtimes |
  Where-Object id -eq 'yt-dlp'
$digest = $record.binaryAssetSha256
$actual = Confirm-ApprovedYtDlpDigest $record $record.version $record.binarySourceUrl $digest $null
if ($actual -cne $digest) { throw 'An unavailable API should keep the exact approved release checksum.' }
foreach ($case in @('official-mismatch', 'api-mismatch', 'wrong-url', 'wrong-version')) {
  $releaseDigest = $digest
  $apiDigest = $null
  $url = $record.binarySourceUrl
  $version = $record.version
  switch ($case) {
    'official-mismatch' { $releaseDigest = 'f' * 64 }
    'api-mismatch' { $apiDigest = 'f' * 64 }
    'wrong-url' { $url += '.old' }
    'wrong-version' { $version += '.0' }
  }
  $accepted = $true
  try { $null = Confirm-ApprovedYtDlpDigest $record $version $url $releaseDigest $apiDigest }
  catch { $accepted = $false }
  if ($accepted) { throw "Accepted invalid yt-dlp runtime input: $case" }
}
$source = Get-Content -LiteralPath $scriptPath -Raw
if ($source -notmatch 'officialAssetSha256\s*=\s*\$YtDlpExpected\b') {
  throw 'The manifest must record the approved checksum, independent of the optional API.'
}
Write-Host 'PASS: approved digest survives unavailable GitHub metadata; wrong evidence is rejected.'
