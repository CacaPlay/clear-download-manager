[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version,
    [Parameter(Mandatory)][string]$BuildRoot,
    [Parameter(Mandatory)][string]$OutputDir
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (-not $IsWindows -or -not [Environment]::Is64BitProcess) {
    throw 'Use 64-bit PowerShell on a Windows host.'
}

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program failed with exit code $LASTEXITCODE."
    }
}

function Get-CdmMsvcGenerator {
    param([string]$VsWhere)
    $generators = (Invoke-Checked 'cmake' @('-E', 'capabilities') | ConvertFrom-Json).generators.name
    foreach ($candidate in @(
        @{ Name = 'Visual Studio 18 2026'; Range = '[18.0,19.0)' },
        @{ Name = 'Visual Studio 17 2022'; Range = '[17.0,18.0)' }
    )) {
        if ($candidate.Name -notin $generators) { continue }
        $installation = Invoke-Checked $VsWhere @(
            '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64',
            '-version', $candidate.Range, '-latest', '-property', 'installationPath'
        )
        if ($installation) { return $candidate.Name }
    }
    throw 'No supported Visual Studio C++ installation found. Use VS 2022 or VS 2026 with a matching CMake.'
}

$vsWhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (!(Test-Path -LiteralPath $vsWhere -PathType Leaf)) { throw 'Visual Studio Installer did not provide vswhere.exe.' }
$generator = Get-CdmMsvcGenerator $vsWhere
Write-Host "Torrent engine generator: $generator (MSVC x64)"

function Copy-CdmBoostNotices {
    param([string]$Installed, [string]$Triplet, [string]$Notices)
    # The share directory also contains CMake support folders without a port.
    $status = Get-Content -Raw -LiteralPath (Join-Path $Installed 'vcpkg/status')
    $architecture = [regex]::Escape($Triplet)
    $ports = @(
        foreach ($paragraph in ($status -split '\r?\n(?:\s*\r?\n)+')) {
            if ($paragraph -cmatch "(?m)^Architecture: $architecture\r?$" -and
                $paragraph -cmatch '(?m)^Status: install ok installed\r?$' -and
                $paragraph -cmatch '(?m)^Package: (boost-[a-z0-9-]+)\r?$') {
                $Matches[1]
            }
        }
    )
    if ('boost-json' -cnotin $ports) { throw "Missing boost-json in the installed $Triplet inventory." }
    $share = Join-Path $Installed "$Triplet/share"
    foreach ($port in ($ports | Sort-Object -Unique)) {
        # The pinned vcpkg port is an uninstall/CMake helper, not runtime code.
        if ($port -ceq 'boost-uninstall') { continue }
        Copy-Item -LiteralPath (Join-Path $share "$port/copyright") -Destination (Join-Path $Notices "$port.txt")
    }
}

$BuildRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($BuildRoot)
$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
New-Item -ItemType Directory -Path $BuildRoot, $OutputDir -Force | Out-Null

$manifest = Get-Content -Raw (Join-Path $PSScriptRoot 'vcpkg.json') | ConvertFrom-Json
$pin = $manifest.'builtin-baseline'
$vcpkg = Join-Path $BuildRoot 'vcpkg'
if (!(Test-Path -LiteralPath $vcpkg)) {
    Invoke-Checked 'git' @('init', $vcpkg)
    Invoke-Checked 'git' @('-C', $vcpkg, 'fetch', '--depth=1', 'https://github.com/microsoft/vcpkg.git', $pin)
    Invoke-Checked 'git' @('-C', $vcpkg, 'checkout', '--detach', 'FETCH_HEAD')
}
$head = Invoke-Checked 'git' @('-C', $vcpkg, 'rev-parse', 'HEAD')
if ($head -ne $pin) { throw 'Wrong vcpkg checkout. Use a fresh BuildRoot.' }
$env:VCPKG_DISABLE_METRICS = '1'
if (!(Test-Path -LiteralPath (Join-Path $vcpkg 'vcpkg.exe'))) {
    Invoke-Checked (Join-Path $vcpkg 'bootstrap-vcpkg.bat') @('-disableMetrics')
}

$build = Join-Path $BuildRoot 'x64-release'
$installed = Join-Path $BuildRoot 'vcpkg_installed'
Invoke-Checked 'cmake' @(
    '-S', $PSScriptRoot, '-B', $build, '-G', $generator, '-A', 'x64',
    "-DCMAKE_TOOLCHAIN_FILE=$vcpkg/scripts/buildsystems/vcpkg.cmake",
    '-DVCPKG_TARGET_TRIPLET=x64-windows-static', "-DVCPKG_INSTALLED_DIR=$installed",
    "-DCDM_ENGINE_VERSION=$Version"
)
$stamp = [guid]::NewGuid().ToString('N')
$staging = Join-Path $BuildRoot "staging-$stamp"
$pending = Join-Path $OutputDir ".pending-$stamp.zip"
$zip = Join-Path $OutputDir "cdm-torrent-engine-$Version-win-x64.zip"
$zipMetadata = [System.IO.Path]::ChangeExtension($zip, '.json')
try {
    $notices = Join-Path $staging 'licenses'
    New-Item -ItemType Directory -Path $notices | Out-Null
    $source = Join-Path $build '_deps/libtorrent-src'
    Copy-Item -LiteralPath (Join-Path $source 'COPYING') -Destination (Join-Path $notices 'libtorrent.txt')
    Copy-Item -LiteralPath (Join-Path $source 'deps/try_signal/LICENSE') -Destination (Join-Path $notices 'try_signal.txt')
    $shared = Join-Path $installed 'x64-windows-static/share'
    Copy-Item -LiteralPath (Join-Path $shared 'openssl/copyright') -Destination (Join-Path $notices 'openssl.txt')
    Copy-CdmBoostNotices $installed 'x64-windows-static' $notices
    Write-Host "Third-party notices verified; compiling the torrent engine."

    Invoke-Checked 'cmake' @('--build', $build, '--config', 'Release', '--parallel', '4', '--target', 'cdm-torrent-engine')
    $exe = Join-Path $build 'Release/cdm-torrent-engine.exe'

    # Locate dumpbin alongside the exact linker saved by CMake.
    $linker = Select-String -LiteralPath (Join-Path $build 'CMakeCache.txt') -Pattern '^CMAKE_LINKER:FILEPATH=(.+)$'
    if (-not $linker) { throw 'CMake did not report an MSVC linker path.' }
    $dumpbin = Join-Path (Split-Path $linker.Matches[0].Groups[1].Value) 'dumpbin.exe'
    $binary = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($exe))
    try {
        if ($binary.ReadUInt16() -ne 0x5A4D) { throw 'Engine has no DOS image header.' }
        $binary.BaseStream.Position = 0x3C
        $binary.BaseStream.Position = $binary.ReadUInt32()
        if ($binary.ReadUInt32() -ne 0x4550 -or $binary.ReadUInt16() -ne 0x8664) {
            throw 'Engine is not an x64 PE.'
        }
    } finally {
        $binary.Dispose()
    }
    $dependencies = @(Invoke-Checked $dumpbin @('/DEPENDENTS', $exe) |
        ForEach-Object { if ($_ -match '^\s+([a-zA-Z0-9_.-]+\.dll)\s*$') { $Matches[1].ToLowerInvariant() } } |
        Sort-Object -Unique)
    if ($dependencies.Count -eq 0) { throw 'Could not read PE imports.' }
    foreach ($dll in $dependencies) {
        if ($dll -match '^(vcruntime|msvcp|msvcr|concrt|libcrypto|libssl|boost|libtorrent|torrent-rasterbar)') {
            throw "Unexpected runtime dependency in a static build: $dll"
        }
        if ($dll -notmatch '^api-ms-win-' -and !(Test-Path -LiteralPath (Join-Path "$env:windir/System32" $dll))) {
            throw "Runtime DLL is not part of the Windows host: $dll"
        }
    }

    $stagedExe = Join-Path $staging 'cdm-torrent-engine.exe'
    Copy-Item -LiteralPath $exe -Destination $stagedExe

    # Run from the clean package directory, without the build tree on PATH.
    $oldPath = $env:PATH
    Push-Location -LiteralPath $staging
    try {
        $env:PATH = "$env:windir/System32;$env:windir"
        $versionOutput = Invoke-Checked $stagedExe @('--version')
    } finally {
        Pop-Location
        $env:PATH = $oldPath
    }
    if (($versionOutput -join " ") -notmatch '(?<![\d.])2\.1\.3(?:\.0)?(?![\d.])') {
        throw 'Packaged executable did not report libtorrent 2.1.3.'
    }

    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $staging, $pending, [System.IO.Compression.CompressionLevel]::Optimal, $false)
    $metadata = [ordered]@{
        version = $Version
        libtorrent_version = '2.1.3'
        target = 'windows-x86_64'
        executable_bytes = (Get-Item -LiteralPath $stagedExe).Length
        zip_bytes = (Get-Item -LiteralPath $pending).Length
        sha256 = (Get-FileHash -LiteralPath $pending -Algorithm SHA256).Hash.ToLowerInvariant()
        imports = $dependencies
    }
    Move-Item -LiteralPath $pending -Destination $zip -Force
    $metadata | ConvertTo-Json | Set-Content -LiteralPath $zipMetadata -Encoding utf8
    $metadata | ConvertTo-Json
} finally {
    if (Test-Path -LiteralPath $pending) { Remove-Item -LiteralPath $pending -Force }
    if (Test-Path -LiteralPath $staging) { Remove-Item -LiteralPath $staging -Recurse -Force }
}
