param(
  [Parameter(Mandatory=$true)][string]$Program,
  [Parameter(Mandatory=$true)][string]$DatabasePath,
  [Parameter(Mandatory=$true)][string]$Media,
  [Parameter(Mandatory=$true)][string]$Source,
  [Parameter(Mandatory=$true)][string]$Evidence
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase,System.Drawing,System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class CdmNative {
    [StructLayout(LayoutKind.Sequential)]
    public struct Frame { public int Left, Top, Right, Bottom; }
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr window, int attr, out Frame frame, int size);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr window, int command);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint msg, UIntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
}
'@
[void][CdmNative]::SetProcessDPIAware()
New-Item -ItemType Directory -Path $Evidence | Out-Null
$ae = [Windows.Automation.AutomationElement]
$desc = [Windows.Automation.TreeScope]::Descendants
function Wait-For([string]$Label, [scriptblock]$Check, [int]$Seconds = 18) {
  $end = [DateTime]::UtcNow.AddSeconds($Seconds)
  do {
    try { $found = & $Check; if ($found) { return $found } }
    catch [Windows.Automation.ElementNotAvailableException] {}
    Start-Sleep -Milliseconds 200
  } while ([DateTime]::UtcNow -lt $end)
  throw "QA_BLOCKED: $Label"
}
function Foreground([int]$AppId) {
  $w = [CdmNative]::GetForegroundWindow()
  [uint32]$owner = 0
  [void][CdmNative]::GetWindowThreadProcessId($w, [ref]$owner)
  if ($owner -eq $AppId) { return $w }
}
function Find-Exact([IntPtr]$Window, [string[]]$Names) {
  $root = $ae::FromHandle($Window)
  foreach ($name in $Names) {
    $cond = [Windows.Automation.PropertyCondition]::new($ae::NameProperty, $name)
    foreach ($element in $root.FindAll($desc,$cond)) {
      if (-not $element.Current.BoundingRectangle.IsEmpty -and -not $element.Current.IsOffscreen) { return $element }
    }
  }
}
function Save-Names([IntPtr]$Window, [string]$Name) {
  if ($Window -eq [IntPtr]::Zero -or -not [CdmNative]::IsWindow($Window)) { return }
  $root = $ae::FromHandle($Window)
  $root.FindAll($desc,[Windows.Automation.Condition]::TrueCondition) |
    ForEach-Object { '{0}: {1}' -f $_.Current.ControlType.ProgrammaticName,$_.Current.Name } |
    Set-Content -LiteralPath (Join-Path $Evidence "$Name.txt")
}
function Input-At([IntPtr]$Window, [Windows.Rect]$Box, [int]$Clicks = 0, [double]$X = .5, [double]$Y = .5) {
  if ([CdmNative]::GetForegroundWindow() -ne $Window) { throw 'QA_BLOCKED: target window no longer focused' }
  if (-not [CdmNative]::SetCursorPos([int]($Box.X+$X*$Box.Width),[int]($Box.Y+$Y*$Box.Height))) { throw 'QA_BLOCKED: pointer could not move' }
  for ($i=0; $i -lt $Clicks; $i++) {
    [CdmNative]::mouse_event(2,0,0,0,[UIntPtr]::Zero)
    [CdmNative]::mouse_event(4,0,0,0,[UIntPtr]::Zero)
    if ($Clicks -gt 1) { Start-Sleep -Milliseconds 65 }
  }
}
function Capture([Windows.Rect]$Box, [string]$Name) {
  $size = [Drawing.Size]::new([int]$Box.Width,[int]$Box.Height)
  $bitmap = [Drawing.Bitmap]::new($size.Width,$size.Height)
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  try {
    $graphics.CopyFromScreen([int]$Box.X,[int]$Box.Y,0,0,$size)
    $bitmap.Save((Join-Path $Evidence "$Name.png"),[Drawing.Imaging.ImageFormat]::Png)
    # The close glyph is white and centered. Count only its inner region.
    $score = 0
    for ($y=[int]($size.Height*.3); $y -lt [int]($size.Height*.7); $y++) {
      for ($x=[int]($size.Width*.3); $x -lt [int]($size.Width*.7); $x++) {
        $p = $bitmap.GetPixel($x,$y)
        if ($p.R -gt 170 -and $p.G -gt 170 -and $p.B -gt 170) { $score++ }
      }
    }
    return $score
  } finally { $graphics.Dispose(); $bitmap.Dispose() }
}
function Desktop-Image([IntPtr]$Window, [string]$Name) {
  $bounds = [Windows.Forms.Screen]::FromHandle($Window).Bounds
  $bitmap = [Drawing.Bitmap]::new($bounds.Width,$bounds.Height)
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  try {
    $graphics.CopyFromScreen($bounds.X,$bounds.Y,0,0,$bounds.Size)
    $bitmap.Save((Join-Path $Evidence "$Name.png"),[Drawing.Imaging.ImageFormat]::Png)
  } finally { $graphics.Dispose(); $bitmap.Dispose() }
  Write-Output "WINDOW_GEOMETRY $Name screen=$bounds player=$(Window-Box $Window)"
}
function Window-Box([IntPtr]$Window) {
  return $ae::FromHandle($Window).Current.BoundingRectangle
}
function Is-Full([IntPtr]$Window) {
  $r = Window-Box $Window
  $s = [Windows.Forms.Screen]::FromHandle($Window).Bounds
  return ([Math]::Abs($r.Left-$s.Left) -le 2 -and [Math]::Abs($r.Top-$s.Top) -le 2 -and
    [Math]::Abs($r.Right-$s.Right) -le 2 -and [Math]::Abs($r.Bottom-$s.Bottom) -le 2)
}
function Send-PlayerKey([IntPtr]$Window, [byte]$Key) {
  if ([CdmNative]::GetForegroundWindow() -ne $Window) { throw 'QA_BLOCKED: keyboard target lost focus' }
  [CdmNative]::keybd_event($Key,0,0,[UIntPtr]::Zero)
  [CdmNative]::keybd_event($Key,0,2,[UIntPtr]::Zero)
}
function Visible-Frame([IntPtr]$Window) {
  $rect = New-Object 'CdmNative+Frame'
  if ([CdmNative]::DwmGetWindowAttribute($Window,9,[ref]$rect,16) -ne 0) { throw 'QA_BLOCKED: DWM visible frame unavailable' }
  return [Windows.Rect]::new($rect.Left,$rect.Top,($rect.Right-$rect.Left),($rect.Bottom-$rect.Top))
}
function Read-ClockSeconds([IntPtr]$Window) {
  $root = $ae::FromHandle($Window)
  $condition = [Windows.Automation.PropertyCondition]::new($ae::ControlTypeProperty,[Windows.Automation.ControlType]::Text)
  foreach ($e in $root.FindAll($desc,$condition)) {
    $c = $e.Current
    if (-not $c.IsOffscreen -and -not $c.BoundingRectangle.IsEmpty -and $c.Name -match '^(\d+):([0-5]\d)$') {
      [pscustomobject]@{ Seconds = 60 * [int]$Matches[1] + [int]$Matches[2]; X = $c.BoundingRectangle.X }
    }
  }
}
function Measure-LoadedFit([IntPtr]$Window,[int]$Seconds,[string]$Label) {
  $before = Visible-Frame $Window
  $rootBox = Window-Box $Window
  Input-At $Window $rootBox 0 .40 .47
  try {
    [void](Wait-For "expected duration ${Seconds}s was not visible for $Label" {
      $clock = @(Read-ClockSeconds $Window | Sort-Object X)
      $clock.Count -ge 2 -and $clock[-1].Seconds -eq $Seconds
    } 8)
  } catch {
    Save-Names $Window "$Label-metadata-uia"
    Desktop-Image $Window "$Label-metadata-not-visible"
    throw
  }
  Start-Sleep -Milliseconds 550
  $frame = Visible-Frame $Window
  $screen = [Windows.Forms.Screen]::FromHandle($Window)
  $work = $screen.WorkingArea
  Write-Host "LOADED_FIT fixture=$Label duration=$Seconds screen=$($screen.Bounds) work=$work before=$before after=$frame"
  if ([CdmNative]::IsZoomed($Window) -or (Is-Full $Window)) { throw 'QA_BLOCKED: fit must be measured in normal mode' }
  $close = Wait-For 'Close is not exposed after metadata' { Find-Exact $Window @('Close','Cerrar') }
  foreach ($region in @($frame,$close.Current.BoundingRectangle)) {
    if ($region.Left -lt $work.Left -or $region.Right -gt $work.Right -or $region.Top -lt $work.Top -or $region.Bottom -gt $work.Bottom) {
      throw "Normal-mode $Label player or Close was outside the work area"
    }
  }
  Desktop-Image $Window "$Label-loaded-fit" | Out-Host
  Write-Host "PASS_LOADED_FIT: $Label at $($screen.Bounds.Width)x$($screen.Bounds.Height)"
  return $frame
}
function Open-Player([IntPtr]$Main,[int]$AppId,[string]$Title = 'Installed CDM fixture') {
  $row = Wait-For 'fixture row is not exposed to Windows UI Automation' { Find-Exact $Main @($Title) }
  Input-At $Main $row.Current.BoundingRectangle 2
  $target = Wait-For 'double-click did not open the chooser or player' {
    $candidate = Foreground $AppId
    if ($candidate -and $candidate -ne $Main) { return $candidate }
    if (Find-Exact $Main @('Just once','Solo una vez')) { return $Main }
  }
  $choice = Find-Exact $target @('Built-in player','Reproductor integrado')
  if ($choice) {
    Input-At $target $choice.Current.BoundingRectangle 1
    $once = Wait-For 'chooser Just once button was not exposed' { Find-Exact $target @('Just once','Solo una vez') }
    Input-At $target $once.Current.BoundingRectangle 1
  }
  return Wait-For 'the installed player did not become the foreground window' {
    $candidate = Foreground $AppId
    if ($candidate -and $candidate -ne $Main -and (Find-Exact $candidate @('Maximize or restore','Maximizar o restaurar'))) { return $candidate }
  }
}
$ffmpeg = Get-Command ffmpeg.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ffmpeg) { throw 'QA_BLOCKED: ffmpeg is not available on the isolated Windows runner' }
$landscape = Join-Path (Split-Path $Media) 'landscape-20s.mp4'
$portrait = Join-Path (Split-Path $Media) 'portrait-31s.mp4'
& $ffmpeg.Source -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=640x360:rate=24' -t 20 -c:v libx264 -pix_fmt yuv420p -movflags '+faststart' $landscape
if ($LASTEXITCODE -ne 0) { throw 'QA_BLOCKED: could not make landscape fixture' }
& $ffmpeg.Source -hide_banner -loglevel error -y -f lavfi -i 'testsrc2=size=360x640:rate=24' -t 31 -c:v libx264 -pix_fmt yuv420p -movflags '+faststart' $portrait
if ($LASTEXITCODE -ne 0) { throw 'QA_BLOCKED: could not make portrait fixture' }
$app = $null
$main = [IntPtr]::Zero
$player = [IntPtr]::Zero
$landFrame = $null
$fitFailure = $null
$playFailure = $null
try {
  $app = Start-Process -FilePath $Program -WorkingDirectory (Split-Path $Program) -PassThru
  [void](Wait-For 'disposable Test database is not ready' { if ((Test-Path -LiteralPath $DatabasePath) -and (Foreground $app.Id)) { $true } })
  Stop-Process -Id $app.Id -Force
  $app.WaitForExit()
  & python scripts/qa-installed-player/windows-native.py seed $DatabasePath $landscape $Source
  if ($LASTEXITCODE -ne 0) { throw 'QA_BLOCKED: landscape fixture seed failed' }
  $renameFixture = @'
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.execute('UPDATE jobs SET title=? WHERE title=?', ('CDM landscape fixture', 'Installed CDM fixture'))
'@
  $renameScript = Join-Path (Split-Path $Media) 'rename-qa-fixture.py'
  Set-Content -LiteralPath $renameScript -Value $renameFixture -Encoding Ascii
  & python $renameScript $DatabasePath
  if ($LASTEXITCODE -ne 0) { throw 'QA_BLOCKED: landscape label change failed' }
  & python scripts/qa-installed-player/windows-native.py seed $DatabasePath $portrait $Source
  if ($LASTEXITCODE -ne 0) { throw 'QA_BLOCKED: portrait fixture seed failed' }
  $app = Start-Process -FilePath $Program -WorkingDirectory (Split-Path $Program) -PassThru
  $main = Wait-For 'CDM main window did not focus after restart' { Foreground $app.Id }
  $player = Open-Player $main $app.Id 'CDM landscape fixture'
  try { $landFrame = Measure-LoadedFit $player 20 'landscape' }
  catch { $fitFailure = $_; Write-Output "LANDSCAPE_FIT_UNVERIFIED: $($_.Exception.Message)" }
  if ($landFrame) {
    try {
      $clocks = @(Read-ClockSeconds $player | Sort-Object X)
      $first = $clocks[0].Seconds
      if ($first -eq 0) {
        $play = Find-Exact $player @('Play','Reproducir')
        if ($play -and $play.Current.IsEnabled) { Input-At $player $play.Current.BoundingRectangle 1 }
      }
      [void](Wait-For 'landscape playback clock did not advance' {
        $clock = @(Read-ClockSeconds $player | Sort-Object X)
        $clock.Count -ge 2 -and $clock[-1].Seconds -eq 20 -and $clock[0].Seconds -gt $first
      } 8)
      Write-Output 'PASS_PLAYBACK_ADVANCES: the local landscape fixture playback clock advanced'
    } catch { $playFailure = $_; Write-Output "PLAYBACK_UNVERIFIED: $($_.Exception.Message)" }
  }
  $hoverFailure = $null
  try {
    $initialBox = Window-Box $player
    Input-At $player $initialBox 0 .42 .49
    Start-Sleep -Milliseconds 350
    $max = Wait-For 'Maximize or restore not exposed' { Find-Exact $player @('Maximize or restore','Maximizar o restaurar') }
    Input-At $player $max.Current.BoundingRectangle 1
    Start-Sleep -Milliseconds 550
    if (-not [CdmNative]::IsZoomed($player)) {
      $actual = Window-Box $player
      Write-Output "MAXIMIZE_CLICK_NOT_VERIFIED: HWND=$player initial=$initialBox actual=$actual"
      if ([CdmNative]::GetForegroundWindow() -ne $player) { throw 'QA_BLOCKED: player lost focus after Maximize click' }
      [void][CdmNative]::ShowWindowAsync($player,3)
      Write-Output 'Checking hover in a window maximized by Windows; the app Maximize button itself is not verified.'
    }
    [void](Wait-For 'Win32 did not report the player maximized' { [CdmNative]::IsZoomed($player) })
    $box = Window-Box $player
    Input-At $player $box 0 .42 .49
    $close = Wait-For 'Close not exposed in maximized player' { Find-Exact $player @('Close','Cerrar') }
    $closeBox = $close.Current.BoundingRectangle
    Write-Output "CLOSE_RECT $closeBox"
    Desktop-Image $player 'desktop-before-idle'
    $before = Capture $closeBox 'close-visible'
    Start-Sleep -Milliseconds 2600
    Desktop-Image $player 'desktop-idle'
    $hidden = Capture $closeBox 'close-idle'
    Input-At $player $box 0 .55 .49
    Start-Sleep -Milliseconds 450
    Desktop-Image $player 'desktop-after-motion'
    $shown = Capture $closeBox 'close-after-mouse-motion'
    Write-Output "CLOSE_GLYPH visible=$before idle=$hidden restored=$shown"
    if ($before -lt 8 -or $hidden -gt ($before / 2) -or $shown -lt ($before * .75)) {
      throw 'QA_BLOCKED: image measurements did not establish the close glyph hiding and returning; inspect evidence'
    }
    if (-not [CdmNative]::IsZoomed($player) -or -not (Window-Box $player).Equals($box)) { throw 'QA_BLOCKED: player geometry changed' }
    Input-At $player $closeBox 1
    [void](Wait-For 'Close did not remove the exact player window while keeping CDM open' { -not [CdmNative]::IsWindow($player) -and [CdmNative]::IsWindow($main) })
    Write-Output 'PASS_MAXIMIZED_CLOSE: real pointer restored Close and closed the maximized player without resizing'
  } catch {
    $hoverFailure = $_
    Write-Output "MAXIMIZED_ASSERTION_UNVERIFIED: $($_.Exception.Message)"
    # Close via Win32 only to reset the window; never count it as a Close-button pass.
    if ([CdmNative]::IsWindow($player)) {
      [void][CdmNative]::PostMessage($player,16,[UIntPtr]::Zero,[IntPtr]::Zero)
    }
  }
  [void](Wait-For 'main window did not regain focus after Close' { (Foreground $app.Id) -eq $main })
  $player = Open-Player $main $app.Id
  try {
    $portraitFrame = Measure-LoadedFit $player 31 'portrait'
    if ($landFrame) {
      $landRatio = $landFrame.Width / $landFrame.Height
      $portraitRatio = $portraitFrame.Width / $portraitFrame.Height
      Write-Output "LOADED_RATIOS landscape=$landRatio portrait=$portraitRatio"
      if (($landRatio - $portraitRatio) -lt .10) { throw 'Loaded landscape and portrait windows did not meaningfully differ' }
      Write-Output 'PASS_METADATA_RESIZE: both loaded windows fit and the portrait window was proportionally taller'
    }
  } catch { $fitFailure = $_; Write-Output "PORTRAIT_FIT_UNVERIFIED: $($_.Exception.Message)" }
  $box = Window-Box $player
  Input-At $player $box 0 .45 .46
  if ([CdmNative]::IsZoomed($player)) {
    [void][CdmNative]::ShowWindowAsync($player,9)
    [void](Wait-For 'restored player was not ready for the independent Esc test' { -not [CdmNative]::IsZoomed($player) })
    Input-At $player (Window-Box $player) 0 .43 .48
  }
  if (Is-Full $player) { throw 'QA_BLOCKED: window already covers the whole monitor before fullscreen' }
  # The footer button moves into More controls in compact mode. Use the documented in-player key.
  Send-PlayerKey $player 0x46
  [void](Wait-For 'F did not enter monitor-filling fullscreen' { Is-Full $player })
  Desktop-Image $player 'fullscreen-before-escape'
  Write-Output 'PASS_FULLSCREEN_ENTRY: physical F entered native player fullscreen'
  Send-PlayerKey $player 0x1B
  [void](Wait-For 'physical Escape did not leave fullscreen with the same player still open' {
    [CdmNative]::IsWindow($player) -and (Foreground $app.Id) -eq $player -and -not (Is-Full $player) -and -not [CdmNative]::IsZoomed($player)
  })
  Desktop-Image $player 'normal-after-escape'
  Write-Output 'PASS_FULLSCREEN_ESCAPE: physical Escape exited native player fullscreen'
  if ($fitFailure) { throw $fitFailure }
  if ($playFailure) { throw $playFailure }
  if ($hoverFailure) { throw $hoverFailure }
} catch {
  # Screenshots and the accessibility tree contain only the disposable test app.
  try { Save-Names $main 'main-uia'; Save-Names $player 'player-uia' } catch { Write-Warning 'Could not collect UI Automation diagnostics.' }
  throw
} finally {
  if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force }
}
