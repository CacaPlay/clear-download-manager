# This smoke is for an ephemeral GitHub Windows runner, never a developer profile.
param([Parameter(Mandatory = $true)][string]$Candidate)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'Stable upgrade smoke requires a disposable GitHub-hosted runner.'
}
$Candidate = (Resolve-Path -LiteralPath $Candidate).Path
$work = Join-Path $env:RUNNER_TEMP ('cdm-stable-upgrade-' + [Guid]::NewGuid().ToString('N'))
$install = Join-Path $work 'install'
$profile = Join-Path $work 'profile'
$old = Join-Path $work '1.0.2.exe'
$env:CDM_DATA_DIR = $profile
New-Item -ItemType Directory -Path $work | Out-Null
Invoke-WebRequest -Uri 'https://github.com/CacaPlay/clear-download-manager/releases/download/v1.0.2/ClearDownloadManagerSetup.exe' -OutFile $old
if ((Get-FileHash -LiteralPath $old -Algorithm SHA256).Hash -ine 'af7a36fc063e1c028406b82cba362071d2ca02597e9178295261160a5a6b981e') {
  throw 'The public 1.0.2 installer did not match its approved SHA-256.'
}
function Install-Cdm([string]$Setup) {
  # NSIS requires unquoted /D= to be the last argument.
  $process = Start-Process -FilePath $Setup -ArgumentList "/S /D=$install" -Wait -PassThru
  if ($process.ExitCode -ne 0) { throw "NSIS installer failed ($($process.ExitCode))." }
  if (-not (Test-Path -LiteralPath (Join-Path $install 'clear-download-manager.exe') -PathType Leaf)) {
    throw 'The installer did not write the executable to the requested directory.'
  }
}
function Wait-ForFile([string]$File, [System.Diagnostics.Process]$Process) {
  for ($attempt=0; $attempt -lt 45; $attempt++) {
    $Process.Refresh()
    if ($Process.HasExited) { throw "CDM quit before it created $File." }
    if (Test-Path -LiteralPath $File -PathType Leaf) { return }
    Start-Sleep -Seconds 1
  }
  throw "Timed out waiting for $File."
}
$exe = Join-Path $install 'clear-download-manager.exe'
$db = Join-Path $profile 'clear-download-manager.sqlite3'
Install-Cdm $old
$p = Start-Process -FilePath $exe -PassThru
try {
  # Accept the legacy filename only on the public baseline.
  for ($i=0; $i -lt 45; $i++) {
    if (Test-Path -LiteralPath $db) { break }
    $legacy = Join-Path $profile 'cacatools.sqlite3'
    if (Test-Path -LiteralPath $legacy) { $db = $legacy; break }
    $p.Refresh()
    if ($p.HasExited) { throw 'Public CDM quit before opening its database.' }
    Start-Sleep -Seconds 1
  }
  if (-not (Test-Path -LiteralPath $db)) { throw 'Public CDM did not start in the isolated profile.' }
} finally {
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
}
# A private sentinel table is not read by CDM. Verify the installer and the migration retain it.
python -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('CREATE TABLE cdm_upgrade_probe(value TEXT NOT NULL)'); c.execute('INSERT INTO cdm_upgrade_probe VALUES (?)', ('retained',)); c.commit()" $db
if ($LASTEXITCODE -ne 0) { throw 'Could not record the upgrade probe.' }
$oldHash = (Get-FileHash -LiteralPath $exe).Hash
Install-Cdm $Candidate
if ((Get-FileHash -LiteralPath $exe).Hash -eq $oldHash) { throw 'The candidate did not replace the old executable.' }
$p = Start-Process -FilePath $exe -PassThru
try {
  $db = Join-Path $profile 'clear-download-manager.sqlite3'
  Wait-ForFile $db $p
  Start-Sleep -Seconds 2
  $p.Refresh()
  if ($p.HasExited) { throw 'The candidate did not remain running after upgrade.' }
  python -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); assert c.execute('SELECT value FROM cdm_upgrade_probe').fetchone() == ('retained',)" $db
  if ($LASTEXITCODE -ne 0) { throw 'The candidate did not retain the previous database probe.' }
  foreach ($hostName in @('lat.cacaplay.cleardownloadmanager','lat.cacaplay.cacatools.downloadmanager')) {
    $key = Get-Item -LiteralPath "HKCU:\Software\Google\Chrome\NativeMessagingHosts\$hostName"
    $manifest = Get-Content -LiteralPath ($key.GetValue('')) -Raw | ConvertFrom-Json
    if ($manifest.name -ne $hostName -or -not (Test-Path -LiteralPath $manifest.path)) {
      throw "The candidate did not retain the browser host contract for $hostName."
    }
  }
  if (Get-ChildItem -LiteralPath $install -Recurse -File -Filter 'aria2c.exe' | Select-Object -First 1) {
    throw 'The installed core contains an obsolete aria2 executable.'
  }
} finally {
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; $p.WaitForExit() }
}
Write-Host 'PASS: stable 1.0.2 installed, in-place Core upgrade retained the database and both browser hosts, and installed Core has no aria2c.'
