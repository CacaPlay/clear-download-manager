$ErrorActionPreference = 'Stop'
# Dedicated throwaway Windows runner only. No runtime executable is started.
$inputs = Join-Path $env:RUNNER_TEMP 'december-provenance-inputs'
New-Item -ItemType Directory -Path $inputs -ErrorAction Stop | Out-Null
$extract = Join-Path $inputs 'extract'
New-Item -ItemType Directory -Path $extract -ErrorAction Stop | Out-Null

function Confirm-ExactFile([string]$Path, [string]$Digest, [long]$Bytes = 0) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { throw "expected file missing" }
    if ($Bytes -and (Get-Item -LiteralPath $Path).Length -ne $Bytes) { throw "file length differs" }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant() -ne $Digest) { throw "file hash differs" }
}
function Get-ExactDownload([string]$Url, [string]$Name, [string]$Digest, [long]$Bytes) {
    $f = Join-Path $inputs $Name
    curl.exe --fail --location --retry 2 --max-time 180 --output $f $Url
    if ($LASTEXITCODE -ne 0) { throw "exact download failed: $Name" }
    Confirm-ExactFile $f $Digest $Bytes
    return $f
}
function Extract-ExactEntry($Zip, [string]$Name, [string]$Target, [string]$Digest, [long]$Bytes = 0) {
    $entries = @($Zip.Entries | Where-Object FullName -CEQ $Name)
    if ($entries.Count -ne 1) { throw "missing or ambiguous archive entry: $Name" }
    $entry = $entries[0]
    if ($Bytes -and $entry.Length -ne $Bytes) { throw "entry length differs: $Name" }
    [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $Target, $false)
    Confirm-ExactFile $Target $Digest $Bytes
}
function Describe-File([string]$Path, [bool]$Signature = $false) {
    $item = Get-Item -LiteralPath $Path
    $result = [ordered]@{
        bytes = $item.Length
        sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
        fileVersion = $item.VersionInfo.FileVersion
        productVersion = $item.VersionInfo.ProductVersion
    }
    if ($Signature) {
        $sig = Get-AuthenticodeSignature -LiteralPath $Path
        $result.signatureStatus = [string]$sig.Status
        $result.signerThumbprint = if ($sig.SignerCertificate) { $sig.SignerCertificate.Thumbprint } else { $null }
        $result.isMicrosoftSigner = [bool]($sig.SignerCertificate -and $sig.SignerCertificate.Subject -match 'Microsoft')
    }
    return $result
}

$evidencePath = 'docs/audits/media-folder-candidate/runtime-refresh-evidence-20270102.json'
Confirm-ExactFile $evidencePath '3caf5ff5f1826d8282162c1b2661c519c73111c5819083134e8bacb41d78011c'
$evidence = Get-Content -LiteralPath $evidencePath -Raw | ConvertFrom-Json
if ($evidence.status -ne 'RESEARCH_ONLY_NOT_APPROVED_NOT_A_CATALOG' -or $evidence.stable.version -ne '2026.12.12') { throw 'unexpected research identity' }

$folder = Get-ExactDownload 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp_win.zip' 'yt-dlp_win.zip' '838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7' 23971608
$toolcache = Get-ExactDownload 'https://github.com/actions/python-versions/releases/download/3.14.11-48195171397/python-3.14.11-win32-x64.zip' 'python-toolcache.zip' '7a0c1fdb6450f8924c5dbfda7991f8e551b9fbd68923765e00896a2692d1814a' 33109048
$installer = Join-Path $extract 'python-3.14.11-amd64.exe'
$z = [IO.Compression.ZipFile]::OpenRead($toolcache)
try {
    Extract-ExactEntry $z 'python-3.14.11-amd64.exe' $installer '6151191bc5710e215e92edd214056313415330105e563c8028b78054539dabae'
} finally { $z.Dispose() }
$installEvidence = Describe-File $installer $true
$py = Join-Path $env:pythonLocation 'python.exe'
$version = & $py -c 'import sys,sqlite3; print(sys.version.split()[0]); print(sqlite3.sqlite_version)'
if ($LASTEXITCODE -ne 0 -or $version[0] -ne '3.14.11') { throw 'setup-python did not provide exact interpreter patch' }
$pyDll = Join-Path $env:pythonLocation 'DLLs/sqlite3.dll'
if (!(Test-Path -LiteralPath $pyDll -PathType Leaf)) { throw 'exact setup-python SQLite not found' }

# Compare only relevant named DLLs in known official build/redistributable roots.
$roots = [System.Collections.Generic.List[object]]::new()
$roots.Add(@{ category='CPython-root'; path=$env:pythonLocation })
$roots.Add(@{ category='CPython-DLLs'; path=(Join-Path $env:pythonLocation 'DLLs') })
$roots.Add(@{ category='Windows-System32'; path=(Join-Path $env:SystemRoot 'System32') })
$kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/Redist'
$ucrt = Join-Path $kits 'ucrt/DLLs/x64'
if (Test-Path -LiteralPath $ucrt -PathType Container) { $roots.Add(@{ category='Windows-SDK-UCRT-x64'; path=$ucrt }) }
if (Test-Path -LiteralPath $kits -PathType Container) {
    foreach ($sdk in Get-ChildItem -LiteralPath $kits -Directory) {
        if ($sdk.Name -notmatch '^10\.0\.[0-9.]+$') { continue }
        $dir = Join-Path $sdk.FullName 'ucrt/DLLs/x64'
        if (Test-Path -LiteralPath $dir -PathType Container) { $roots.Add(@{ category=('Windows-SDK-UCRT-x64-' + $sdk.Name); path=$dir }) }
    }
}
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
    $vs = & $vswhere -latest -products '*' -property installationPath
    if ($LASTEXITCODE -eq 0 -and $vs) {
        $redist = Join-Path $vs 'VC/Redist/MSVC'
        if (Test-Path -LiteralPath $redist -PathType Container) {
            foreach ($ver in Get-ChildItem -LiteralPath $redist -Directory) {
                $x64 = Join-Path $ver.FullName 'x64'
                if (!(Test-Path -LiteralPath $x64 -PathType Container)) { continue }
                foreach ($crt in Get-ChildItem -LiteralPath $x64 -Directory -Filter 'Microsoft.VC*.CRT') {
                    $roots.Add(@{ category=('VS-redist-' + $ver.Name + '-' + $crt.Name); path=$crt.FullName })
                }
            }
        }
    }
}
$rows = [System.Collections.Generic.List[object]]::new()
$z = [IO.Compression.ZipFile]::OpenRead($folder)
try {
    foreach ($pin in $evidence.stable.onedir.files) {
        if ($pin.path -notmatch '^_internal/(sqlite3\.dll|python314\.dll|python3\.dll|libffi-8\.dll|libcrypto-3\.dll|libssl-3\.dll|ucrtbase\.dll|VCRUNTIME140(?:_1)?\.dll|api-ms-win-[A-Za-z0-9-]+\.dll)$') { continue }
        $name = Split-Path $pin.path -Leaf
        $target = Join-Path $extract $name
        Extract-ExactEntry $z $pin.path $target $pin.sha256 $pin.bytes
        $isMs = $name -match '^(ucrtbase|vcruntime|api-ms-win-)'
        $actual = Describe-File $target $isMs
        $comparisons = [System.Collections.Generic.List[object]]::new()
        foreach ($root in $roots) {
            $candidate = Join-Path $root.path $name
            if (!(Test-Path -LiteralPath $candidate -PathType Leaf)) { continue }
            $desc = Describe-File $candidate $false
            $comparisons.Add([ordered]@{
                category=$root.category
                bytes=$desc.bytes; sha256=$desc.sha256
                fileVersion=$desc.fileVersion; productVersion=$desc.productVersion
                matchesBundled=($desc.sha256 -eq $actual.sha256)
            })
        }
        $rows.Add([ordered]@{ name=$name; runtime=$actual; comparisons=$comparisons.ToArray() })
    }
} finally { $z.Dispose() }
$sqlite = $rows | Where-Object name -EQ 'sqlite3.dll'
$pySqlite = Describe-File $pyDll $false
$report = [ordered]@{
    qaOnly=$true; sourceDistributionApproved=$false; redistributableRightsConfirmed=$false
    upstreamVersion='2026.12.12'; pythonVersion=$version[0]; loadedSQLiteVersion=$version[1]
    wrapperSha256='7a0c1fdb6450f8924c5dbfda7991f8e551b9fbd68923765e00896a2692d1814a'
    pythonInstaller=$installEvidence; runtimeFolderSha256='838224680e56894d2873fad6441c29a6f52641d96f7ecfd03dd3c799be53a9d7'
    setupPythonSQLite=$pySqlite; runtimeSQLite=$sqlite.runtime
    sqliteExactMatch=($pySqlite.sha256 -eq $sqlite.runtime.sha256)
    inspectedFiles=$rows.ToArray()
}
$receipt = Join-Path $env:RUNNER_TEMP 'december-provenance-receipt.json'
$report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $receipt -Encoding UTF8
Write-Host ("Exact interpreter: {0}; SQLite {1}; SQLite bytes matched: {2}; inspected DLLs: {3}" -f $version[0], $version[1], $report.sqliteExactMatch, $rows.Count)
