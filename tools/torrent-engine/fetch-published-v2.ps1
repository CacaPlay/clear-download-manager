[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$path = 'distribution/components/component-catalog-v2.json'
$checked = Join-Path $repo $path
if (-not (Test-Path -LiteralPath $checked -PathType Leaf)) { throw 'The signed v2 catalog must be deployed on main before releasing CDM.' }
if (Test-Path -LiteralPath $OutputDirectory) { throw 'Use a fresh verification directory.' }
New-Item -ItemType Directory -Path $OutputDirectory | Out-Null
$catalog = Join-Path $OutputDirectory 'component-catalog-v2.json'
Invoke-WebRequest -Uri "https://raw.githubusercontent.com/CacaPlay/clear-download-manager/main/$path" -TimeoutSec 25 -OutFile $catalog
if ((Get-FileHash -LiteralPath $catalog).Hash -cne (Get-FileHash -LiteralPath $checked).Hash) {
  throw 'The live v2 catalog is not byte-identical to the approved release source.'
}
& cargo run --manifest-path (Join-Path $repo 'src-tauri/Cargo.toml') --locked --quiet --features maintainer-tooling --example component-catalog-tool -- verify-production --input $catalog
if ($LASTEXITCODE -ne 0) { throw 'Live v2 catalog did not verify against production trust.' }
$document = Get-Content -LiteralPath $catalog -Raw | ConvertFrom-Json
$torrent = @($document.payload.components | Where-Object id -eq 'torrent-engine')
$tag = 'components-49185119083-1'
$expectedMinimum = '1.1.0'
if ($torrent.Count -ne 1 -or $torrent[0].releaseTag -cne $tag) { throw 'Unexpected Torrent Engine release.' }
$prefix = "https://github.com/CacaPlay/clear-download-manager/releases/download/$tag"
foreach ($name in @('torrent-engine-2.0.0.cdmcomponent', 'LIBTORRENT-THIRD-PARTY-NOTICES.txt')) {
  Invoke-WebRequest -Uri "$prefix/$name" -TimeoutSec 30 -OutFile (Join-Path $OutputDirectory $name)
}
& python (Join-Path $PSScriptRoot 'verify-stable-release-assets.py') $OutputDirectory (Join-Path $repo 'distribution/components/component-catalog-v1.json') --tag $tag --minimum-cdm-version $expectedMinimum
if ($LASTEXITCODE -ne 0) { throw 'Published component failed its exact asset inventory.' }
