param(
  [string]$Executable = "$env:LOCALAPPDATA\Programs\Clear Download Manager\clear-download-manager.exe",
  [int]$Seconds = 8,
  [switch]$TestEdition
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = "Stop"
if (-not (Test-Path $Executable)) {
  throw "clear-download-manager.exe was not found at: $Executable"
}
if ($Seconds -lt 4) { $Seconds = 4 }

$Executable = (Resolve-Path $Executable).Path
$SmokeRoot = Join-Path $env:TEMP ("cdm-startup-smoke-" + [Guid]::NewGuid().ToString("N"))
$SmokeAppData = Join-Path $SmokeRoot "AppData\Roaming"
$SmokeLocalAppData = Join-Path $SmokeRoot "AppData\Local"
$SmokeDataDir = Join-Path $SmokeRoot "CDMData"
$SmokeDownloadsDir = Join-Path $SmokeRoot "Downloads"
$ExpectedDataDir = $SmokeDataDir
$ExpectedDownloadsDir = $SmokeDownloadsDir
$TestProfile = $null
$OwnsTestProfile = $false
$OwnsTestDownloads = $false
if ($TestEdition) {
  # Test intentionally ignores the legacy overrides. Use the same known
  # roaming folder as Tauri and refuse to start against an existing profile.
  $Roaming = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
  if (-not $Roaming -or -not (Test-Path -LiteralPath $Roaming -PathType Container)) {
    throw "The Windows roaming profile could not be resolved."
  }
  $TestProfile = Join-Path $Roaming "lat.cacaplay.cacatools.downloadmanager.test"
  if (Test-Path -LiteralPath $TestProfile) {
    throw "Refusing to reuse an existing Test profile. Run the build smoke in a disposable Windows account."
  }
  $ExpectedDataDir = $TestProfile
  # shell:Downloads resolves the known folder, including redirected profiles.
  $DownloadsNamespace = (New-Object -ComObject Shell.Application).NameSpace("shell:Downloads")
  if ($null -eq $DownloadsNamespace -or -not $DownloadsNamespace.Self.Path) {
    throw "The Windows Downloads folder could not be resolved."
  }
  $ExpectedDownloadsDir = Join-Path $DownloadsNamespace.Self.Path "Clear Download Manager Test"
  if (Test-Path -LiteralPath $ExpectedDownloadsDir) {
    throw "Refusing to reuse an existing Test downloads folder. Run the build smoke in a disposable Windows account."
  }
}
$ExpectedDatabase = Join-Path $ExpectedDataDir "clear-download-manager.sqlite3"
$SmokeStdOut = Join-Path $SmokeRoot "stdout.txt"
$SmokeStdErr = Join-Path $SmokeRoot "stderr.txt"
New-Item -ItemType Directory -Path $SmokeAppData, $SmokeLocalAppData -Force | Out-Null

$PreviousAppData = $env:APPDATA
$PreviousLocalAppData = $env:LOCALAPPDATA
$PreviousCdmDataDir = [Environment]::GetEnvironmentVariable("CDM_DATA_DIR", "Process")
$PreviousCdmDownloadsDir = [Environment]::GetEnvironmentVariable("CDM_DOWNLOADS_DIR", "Process")
$PreviousRustBacktrace = [Environment]::GetEnvironmentVariable("RUST_BACKTRACE", "Process")
$Process = $null
try {
  if ($TestEdition) {
    # No -Force: do not take ownership if another process created it first.
    New-Item -ItemType Directory -Path $TestProfile -ErrorAction Stop | Out-Null
    $OwnsTestProfile = $true
    $OwnsTestDownloads = $true
  }
  # For the stable build these overrides select a disposable queue. For
  # Test they are sentinel paths that must remain unused.
  $env:APPDATA = $SmokeAppData
  $env:LOCALAPPDATA = $SmokeLocalAppData
  $env:CDM_DATA_DIR = $SmokeDataDir
  $env:CDM_DOWNLOADS_DIR = $SmokeDownloadsDir
  $env:RUST_BACKTRACE = "1"
  $Process = Start-Process -FilePath $Executable -PassThru `
    -RedirectStandardOutput $SmokeStdOut `
    -RedirectStandardError $SmokeStdErr
  $ProcessInfo = Get-CimInstance Win32_Process -Filter "ProcessId=$($Process.Id)" -ErrorAction SilentlyContinue
  $LaunchedPath = [string]$ProcessInfo.ExecutablePath
  if (-not $LaunchedPath -or ((Resolve-Path -LiteralPath $LaunchedPath).Path -ne $Executable)) {
    throw "The smoke process path does not match the requested executable. Requested: $Executable; launched: $LaunchedPath"
  }
  Write-Host "OK: exact executable path verified: $LaunchedPath"
  $env:APPDATA = $PreviousAppData
  $env:LOCALAPPDATA = $PreviousLocalAppData
  if ($null -eq $PreviousCdmDataDir) { Remove-Item Env:CDM_DATA_DIR -ErrorAction SilentlyContinue }
  else { $env:CDM_DATA_DIR = $PreviousCdmDataDir }
  if ($null -eq $PreviousCdmDownloadsDir) { Remove-Item Env:CDM_DOWNLOADS_DIR -ErrorAction SilentlyContinue }
  else { $env:CDM_DOWNLOADS_DIR = $PreviousCdmDownloadsDir }
  if ($null -eq $PreviousRustBacktrace) { Remove-Item Env:RUST_BACKTRACE -ErrorAction SilentlyContinue }
  else { $env:RUST_BACKTRACE = $PreviousRustBacktrace }

  $Deadline = (Get-Date).AddSeconds($Seconds)
  $HasWindow = $false
  while ((Get-Date) -lt $Deadline) {
    Start-Sleep -Milliseconds 500
    $Process.Refresh()
    if ($Process.HasExited) {
      $CrashDetails = @()
      if (Test-Path $SmokeStdErr) { $CrashDetails += (Get-Content -LiteralPath $SmokeStdErr -Raw -ErrorAction SilentlyContinue).Trim() }
      if (Test-Path $SmokeStdOut) { $CrashDetails += (Get-Content -LiteralPath $SmokeStdOut -Raw -ErrorAction SilentlyContinue).Trim() }
      $CrashText = ($CrashDetails | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) -join [Environment]::NewLine
      if (-not [string]::IsNullOrWhiteSpace($CrashText)) {
        throw "Clear Download Manager exited during the isolated smoke test with code $($Process.ExitCode).`n$CrashText"
      }
      throw "Clear Download Manager exited during the isolated smoke test with code $($Process.ExitCode)."
    }
    if ($Process.MainWindowHandle -ne 0 -and
        (-not $TestEdition -or $Process.MainWindowTitle -eq "Clear Download Manager Test")) {
      $HasWindow = $true
    }
  }

  if (-not $HasWindow) {
    throw "Clear Download Manager remained running but did not create the expected visible main window during the smoke test."
  }

  if (-not (Test-Path -LiteralPath $ExpectedDatabase -PathType Leaf)) {
    throw "Clear Download Manager opened a window but did not create its isolated SQLite database at: $ExpectedDatabase"
  }
  if (-not (Test-Path -LiteralPath $ExpectedDownloadsDir -PathType Container)) {
    throw "Clear Download Manager opened a window but did not initialize its isolated downloads directory."
  }

  if ($TestEdition -and ((Test-Path -LiteralPath $SmokeDataDir) -or (Test-Path -LiteralPath $SmokeDownloadsDir))) {
    throw "The Test build unexpectedly wrote to a legacy override path."
  }

  Write-Host "OK: isolated Clear Download Manager window is running. PID $($Process.Id); memory $([math]::Round($Process.WorkingSet64 / 1MB, 1)) MB"
  Write-Host "OK: isolated SQLite database and downloads directory initialized in a disposable test root."
}
finally {
  $env:APPDATA = $PreviousAppData
  $env:LOCALAPPDATA = $PreviousLocalAppData
  if ($null -eq $PreviousCdmDataDir) { Remove-Item Env:CDM_DATA_DIR -ErrorAction SilentlyContinue }
  else { $env:CDM_DATA_DIR = $PreviousCdmDataDir }
  if ($null -eq $PreviousCdmDownloadsDir) { Remove-Item Env:CDM_DOWNLOADS_DIR -ErrorAction SilentlyContinue }
  else { $env:CDM_DOWNLOADS_DIR = $PreviousCdmDownloadsDir }
  if ($null -eq $PreviousRustBacktrace) { Remove-Item Env:RUST_BACKTRACE -ErrorAction SilentlyContinue }
  else { $env:RUST_BACKTRACE = $PreviousRustBacktrace }
  if ($Process -and -not $Process.HasExited) {
    & taskkill.exe /PID $Process.Id /T /F 2>$null | Out-Null
  }
  Remove-Item -LiteralPath $SmokeRoot -Recurse -Force -ErrorAction SilentlyContinue
  if ($OwnsTestProfile) {
    Remove-Item -LiteralPath $TestProfile -Recurse -Force
  }
  # Only remove our freshly created folder if it is still empty.
  if ($OwnsTestDownloads -and (Test-Path -LiteralPath $ExpectedDownloadsDir -PathType Container) -and
      @(Get-ChildItem -LiteralPath $ExpectedDownloadsDir -Force).Count -eq 0) {
    [System.IO.Directory]::Delete($ExpectedDownloadsDir, $false)
  }
}
Write-Host "OK: process tree closed and isolated smoke data removed."
