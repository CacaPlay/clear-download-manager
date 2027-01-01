param([Parameter(Mandatory=$true)][ValidateSet('baseline','optimized','archive','reports')][string]$Profile,[switch]$Smoke)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$AppId = 'lat.cacaplay.cleardownloadmanager.qa.speed'
$Receipt = Get-Content -LiteralPath (Join-Path $Root 'speed-proof-receipt.json') -Raw | ConvertFrom-Json
if (!$Receipt.benchmarkOnly -or $Receipt.productionDistributionApproved -or $Receipt.files -ne 143) { throw 'Invalid benchmark receipt' }
$Fingerprint = [string]$Receipt.fixturePublicKeySha256
if ($Fingerprint -notmatch '^[0-9a-f]{64}$') { throw 'Invalid benchmark public fingerprint' }
$BuildId = 'ab-' + $Fingerprint.Substring(0,16)
$ProfileRoot = Join-Path (Join-Path $env:APPDATA $AppId) $BuildId
$LocalProfileRoot = Join-Path (Join-Path $env:LOCALAPPDATA $AppId) $BuildId
$InputRoot = Join-Path (Join-Path $env:LOCALAPPDATA $AppId) ('inputs-' + $BuildId)
$Running = Get-Process -Name 'ClearDownloadManagerSpeedDemo' -ErrorAction SilentlyContinue
if ($Profile -eq 'reports') {
    Write-Host "Reports (no query text is saved): $ProfileRoot"
    if (Test-Path -LiteralPath $ProfileRoot) { Start-Process explorer.exe -ArgumentList ('"' + $ProfileRoot + '"') }
    else { Write-Host 'No trials yet. Start A or B first.' }
    return
}
if ($Running) { throw 'Close the speed test completely before starting the other profile or archiving.' }
if ($Profile -eq 'archive') {
    # Reversible only: archive the current benchmark profile folders by rename.
    # Never delete, never touch the stable or ordinary QA identifier.
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    foreach ($path in (@($ProfileRoot,$LocalProfileRoot) | Select-Object -Unique)) {
        if (Test-Path -LiteralPath $path) {
            $item = Get-Item -LiteralPath $path -Force
            if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing reparse point: $path" }
            $destination = $path + '.archive-' + $stamp
            if (Test-Path -LiteralPath $destination) { throw "Archive already exists: $destination" }
            Move-Item -LiteralPath $path -Destination $destination
            Write-Host ("Archived: " + $path + '.archive-' + $stamp)
        }
    }
    return
}
# Check every distributed artifact against the workflow receipt.
$hashes = Get-Content -LiteralPath (Join-Path $Root 'SHA256SUMS.txt')
foreach ($line in $hashes) {
    if ($line -notmatch '^([0-9a-fA-F]{64})  ([A-Za-z0-9._ -]+)$') { throw 'Invalid kit checksum line' }
    $expected = $Matches[1]
    $name = $Matches[2]
    if ($name -eq '.' -or $name -eq '..') { throw 'Invalid kit checksum path' }
    $path = Join-Path $Root $name
    if (!(Test-Path -LiteralPath $path -PathType Leaf) -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expected) {
        throw "Kit SHA256 mismatch: $name"
    }
}
New-Item -ItemType Directory -Path $InputRoot -Force | Out-Null
function Test-ExactFile([string]$Path,[string]$Sha,[long]$Bytes) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { return $false }
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Refusing reparse point: $Path" }
    return ($item.Length -eq $Bytes -and (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -eq $Sha)
}
function Receive-Verified([string]$Url,[string]$Path,[string]$Sha,[long]$Bytes) {
    if (Test-ExactFile $Path $Sha $Bytes) { return }
    if (Test-Path -LiteralPath $Path) { throw "Existing file is invalid; move it aside before retrying: $Path" }
    $Temp = $Path + '.partial-' + ([Guid]::NewGuid().ToString('N'))
    Write-Host "Downloading pinned official software: $Url"
    & curl.exe --fail --location --retry 2 --max-time 600 --output $Temp $Url
    if ($LASTEXITCODE -ne 0 -or !(Test-ExactFile $Temp $Sha $Bytes)) { throw "Download verification failed: $Temp" }
    Move-Item -LiteralPath $Temp -Destination $Path
}
$Legacy = Join-Path $InputRoot 'media-tools-1.0.1.cdmcomponent'
Receive-Verified 'https://github.com/CacaPlay/clear-download-manager/releases/download/components-47742868613-1/media-tools-1.0.1.cdmcomponent' $Legacy '179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88' 88957291

$env:CDM_SPEED_PROFILE = $Profile
$env:CDM_SPEED_BASELINE_PACKAGE = $Legacy
Remove-Item Env:CDM_SPEED_FOLDER_PACKAGE -ErrorAction SilentlyContinue
Remove-Item Env:CDM_SPEED_FOLDER_PROOF -ErrorAction SilentlyContinue
$profileName = if ($Profile -eq 'baseline') { 'A-anterior' } else { 'B-optimizado' }
$Webview = Join-Path (Join-Path $LocalProfileRoot $profileName) 'WebView2'
New-Item -ItemType Directory -Path $Webview -Force | Out-Null
$env:WEBVIEW2_USER_DATA_FOLDER = $Webview

if ($Profile -eq 'optimized') {
    $Folder = Join-Path $InputRoot 'yt-dlp_win.zip'
    Receive-Verified 'https://github.com/yt-dlp/yt-dlp/releases/download/2026.08.19/yt-dlp_win.zip' $Folder '30b4c14aafab6082becff7881e41b76df46dc43ea7633479410a91e29da492bf' 18087041
    $Package = Join-Path $InputRoot 'speed-folder-v3.cdmcomponent'
    if (!(Test-ExactFile $Package $Receipt.packageSha256 $Receipt.packageBytes)) {
        if (Test-Path -LiteralPath $Package) { throw "Existing local package is invalid; move it aside: $Package" }
        $temp = $Package + '.partial-' + ([Guid]::NewGuid().ToString('N'))
        & (Join-Path $Root 'speed-demo-prepare.exe') $Folder $Legacy $temp
        if ($LASTEXITCODE -ne 0 -or !(Test-ExactFile $temp $Receipt.packageSha256 $Receipt.packageBytes)) { throw 'Deterministic native package does not match the benchmark proof' }
        Move-Item -LiteralPath $temp -Destination $Package
    }
    $env:CDM_SPEED_FOLDER_PACKAGE = $Package
    $env:CDM_SPEED_FOLDER_PROOF = Join-Path $Root 'speed-folder-proof.json'
}
Write-Host "Starting $profileName. Close completely before switching."
Write-Host "Privacy-safe backend timing reports: $(Join-Path $ProfileRoot $profileName)"
if ($Smoke) {
    if (!$env:CI) { throw 'Smoke is a CI-only validation mode' }
    $marker = Join-Path (Join-Path $ProfileRoot $profileName) 'speed-demo-ready.json'
    if (Test-Path -LiteralPath $marker) { Remove-Item -LiteralPath $marker }
    $process = Start-Process -FilePath (Join-Path $Root 'ClearDownloadManagerSpeedDemo.exe') -WorkingDirectory $Root -PassThru
    try {
        $deadline = (Get-Date).AddSeconds(120)
        while (!(Test-Path -LiteralPath $marker)) {
            if ($process.HasExited -or (Get-Date) -gt $deadline) { throw "QA app failed to reach ready: $profileName" }
            Start-Sleep -Milliseconds 250
        }
        $ready = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json
        if (!$ready.ready -or $ready.profile -ne $profileName -or $ready.folder -ne ($Profile -eq 'optimized')) { throw 'Wrong speed profile' }
        Write-Host "STARTUP SMOKE VERIFIED: $($ready | ConvertTo-Json -Compress)"
        $process.Refresh()
        if (!$process.CloseMainWindow() -or !$process.WaitForExit(30000)) { throw 'QA app did not close normally' }
    } finally {
        if (!$process.HasExited) { Stop-Process -Id $process.Id -Force }
    }
} else {
    $process = Start-Process -FilePath (Join-Path $Root 'ClearDownloadManagerSpeedDemo.exe') -WorkingDirectory $Root -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "Speed test app exited with code $($process.ExitCode)" }
}
