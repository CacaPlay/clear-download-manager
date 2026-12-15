[CmdletBinding()]
param(
  [Parameter(Mandatory)][string]$BuildZip,
  [Parameter(Mandatory)][string]$LegacyCatalog,
  [Parameter(Mandatory)][string]$OutputDirectory,
  [Parameter(Mandatory)][string]$ReleaseTag,
  [string]$PreviousV2Catalog
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2.0

# Only a protected release job supplies the existing production signing seed.
if ([string]::IsNullOrWhiteSpace($env:RELEASE_COMPONENT_CATALOG_SIGNING_PRIVATE_KEY)) {
  throw 'The protected release environment must supply the existing component catalog signing key.'
}

$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$manifest = Join-Path $repo 'src-tauri/Cargo.toml'
$config = Get-Content -LiteralPath (Join-Path $repo 'src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json
if ($ReleaseTag -cnotmatch '^components-[1-9][0-9]{0,19}-[1-9][0-9]{0,7}$') {
  throw 'Expected a new immutable, non-latest component release tag.'
}

function Invoke-CatalogTool([string]$Operation, [string]$InputPath, [string]$OutputPath) {
  $arguments = @($Operation, '--input', $InputPath)
  if ($OutputPath) { $arguments += @('--output', $OutputPath) }
  & cargo run --locked --quiet --manifest-path $manifest --features maintainer-tooling --example component-catalog-tool -- @arguments
  if ($LASTEXITCODE -ne 0) { throw "Component catalog tool failed: $Operation." }
}
Invoke-CatalogTool 'verify-production-release-base' $LegacyCatalog
$legacy = Get-Content -LiteralPath $LegacyCatalog -Raw | ConvertFrom-Json
if ($legacy.payload.catalogVersion -cne '1') { throw 'Legacy catalog must be the published v1 document.' }
$sequence = [UInt64]$legacy.payload.sequence
if ($PreviousV2Catalog) {
  Invoke-CatalogTool 'verify-production-release-base' $PreviousV2Catalog
  $previous = Get-Content -LiteralPath $PreviousV2Catalog -Raw | ConvertFrom-Json
  if ($previous.payload.catalogVersion -cne '2') { throw 'The previous generation must be a verified v2 catalog.' }
  if ([UInt64]$previous.payload.sequence -gt $sequence) { $sequence = [UInt64]$previous.payload.sequence }
}

$now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
& python (Join-Path $PSScriptRoot 'stage-stable-catalog.py') $BuildZip $LegacyCatalog $OutputDirectory --tag $ReleaseTag --minimum-cdm-version $config.version --sequence ($sequence + 1) --issued-at $now --expires-at ($now + 7776000)
if ($LASTEXITCODE -ne 0) { throw 'Staging the new Torrent Engine failed.' }

$unsigned = Join-Path $OutputDirectory 'component-catalog-v2.unsigned.json'
$signed = Join-Path $OutputDirectory 'component-catalog-v2.json'
Invoke-CatalogTool 'sign' $unsigned $signed
Invoke-CatalogTool 'verify-production' $signed
& python (Join-Path $PSScriptRoot 'verify-stable-release-assets.py') $OutputDirectory $LegacyCatalog --tag $ReleaseTag --minimum-cdm-version $config.version
if ($LASTEXITCODE -ne 0) { throw 'The signed catalog does not match the release assets.' }
Remove-Item -LiteralPath $unsigned
