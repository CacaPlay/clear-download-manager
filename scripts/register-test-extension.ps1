[CmdletBinding()]
param(
  [Parameter(Mandatory)] [ValidatePattern('^[a-p]{32}$')] [string] $ExtensionId,
  [Parameter(Mandatory)] [string] $TestExe,
  [ValidateSet('Chrome', 'Edge')] [string] $Browser = 'Chrome'
)
$ErrorActionPreference = 'Stop'
if ($ExtensionId -eq 'aonppfnabjnicjjeoofkfjofolfibggp') { throw 'Load the unpacked Test extension, not the public extension.' }
$App = Get-Item -LiteralPath $TestExe
if ($App.PSIsContainer -or $App.Name -ine 'clear-download-manager.exe' -or $App.Directory.Name -notlike '*Test*') {
  throw 'Select clear-download-manager.exe inside the installed Clear Download Manager Test directory.'
}
$HostName = 'lat.cacaplay.cleardownloadmanager.test'
$HostExecutable = Get-Item -LiteralPath (Join-Path $PSScriptRoot 'clear-download-manager-test-native-host.exe')
$HostManifest = Join-Path $PSScriptRoot "$HostName.json"
$Config = [ordered] @{
  name = $HostName
  description = 'Clear Download Manager Test bridge'
  path = $HostExecutable.FullName
  type = 'stdio'
  allowed_origins = @("chrome-extension://$ExtensionId/")
}
$Utf8 = [System.Text.UTF8Encoding]::new($false)
[System.IO.File]::WriteAllText($HostManifest, ($Config | ConvertTo-Json -Depth 4), $Utf8)
[System.IO.File]::WriteAllText((Join-Path $PSScriptRoot 'test-app-path.txt'), $App.FullName, $Utf8)
$Root = if ($Browser -eq 'Chrome') { 'HKCU:\Software\Google\Chrome\NativeMessagingHosts' } else { 'HKCU:\Software\Microsoft\Edge\NativeMessagingHosts' }
$Key = Join-Path $Root $HostName
New-Item -Path $Key -Force | Out-Null
Set-Item -Path $Key -Value $HostManifest
Write-Host "Registered the isolated CDM Test bridge for $Browser. The public extension was not changed."
