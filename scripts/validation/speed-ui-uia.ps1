# CI-only alternate accessibility-tree observation, never interact with a user PC.
param(
    [Parameter(Mandatory=$true)][int]$AppPid,
    [Parameter(Mandatory=$true)][int]$DebugPort,
    [Parameter(Mandatory=$true)][ValidateSet('Probe','Trial','Provision')][string]$Mode,
    [string]$Query=''
)
$ErrorActionPreference='Stop'
if ($env:CI -ne 'true' -or !$env:RUNNER_TEMP) { throw 'Disposable runner only' }
$AllowedQueries=@('NASA Hubble public domain images','NASA Apollo archive film','National Park Service geology','USGS earthquake education','NOAA ocean science','NASA James Webb telescope','NASA public domain archive')
if ($Mode -ne 'Probe' -and $AllowedQueries -cnotcontains $Query) { throw 'Only fixed educational metadata queries' }

function Emit($value) {$value | ConvertTo-Json -Compress -Depth 6}
try {
    Add-Type -AssemblyName UIAutomationClient
    Add-Type -AssemblyName UIAutomationTypes
    $scope=[System.Windows.Automation.TreeScope]::Descendants
    $nameProp=[System.Windows.Automation.AutomationElement]::NameProperty
    $typeProp=[System.Windows.Automation.AutomationElement]::ControlTypeProperty
    function Find-Name($Root,[string[]]$Names) {
        foreach ($Name in $Names) {
            $cond=[System.Windows.Automation.PropertyCondition]::new($nameProp,$Name)
            $found=$Root.FindAll($scope,$cond)
            if ($found.Count -eq 1) {return $found.Item(0)}
        }
        return $null
    }
    function Get-Root {
        $p=Get-Process -Id $AppPid -ErrorAction SilentlyContinue
        if (!$p) {return $null}
        $p.Refresh()
        if ($p.MainWindowHandle -eq [IntPtr]::Zero) {return $null}
        return [System.Windows.Automation.AutomationElement]::FromHandle($p.MainWindowHandle)
    }
    function Get-Input($Root) {
        if (!$Root) {return $null}
        $e=Find-Name $Root @('Universal download input','Entrada universal de descarga')
        if (!$e) {return $null}
        $pattern=[System.Windows.Automation.ValuePattern]::Pattern
        if ($e.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::IsValuePatternAvailableProperty)) {
            $v=$e.GetCurrentPattern($pattern)
            if (!$v.Current.IsReadOnly) {return $e}
        }
        # Chromium can expose an editable descendant of a labelled combobox.
        $cond=[System.Windows.Automation.PropertyCondition]::new($typeProp,[System.Windows.Automation.ControlType]::Edit)
        $edits=$e.FindAll($scope,$cond)
        if ($edits.Count -eq 1 -and $edits.Item(0).GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::IsValuePatternAvailableProperty)) {
            $v=$edits.Item(0).GetCurrentPattern($pattern)
            if (!$v.Current.IsReadOnly) {return $edits.Item(0)}
        }
        return $null
    }
    function Put-Query($InputElement,[string]$Text) {
        # The previous ValuePattern-only provisioning could not prove an
        # input event. Paste the fixed educational query as a real user would,
        # only into the verified foreground app HWND on this disposable runner.
        Add-Type -AssemblyName System.Windows.Forms
        if (-not ('CdmFixtureWindow' -as [type])) {
            Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class CdmFixtureWindow {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
}
"@
        }
        $native=Get-Process -Id $AppPid
        $native.Refresh()
        $handle=$native.MainWindowHandle
        if($handle -eq [IntPtr]::Zero){throw 'No native window'}
        [void][CdmFixtureWindow]::SetForegroundWindow($handle)
        $InputElement.SetFocus()
        Start-Sleep -Milliseconds 60
        if([CdmFixtureWindow]::GetForegroundWindow() -ne $handle){throw 'Foreground window did not match disposable CDM'}
        $focused=[System.Windows.Automation.AutomationElement]::FocusedElement
        if(!$focused -or (($focused.GetRuntimeId() -join ',') -ne ($InputElement.GetRuntimeId() -join ','))){throw 'Foreground search input did not match'}
        [System.Windows.Forms.Clipboard]::SetText($Text)
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        if([CdmFixtureWindow]::GetForegroundWindow() -ne $handle){throw 'Foreground changed'}
        $clock=[Diagnostics.Stopwatch]::StartNew()
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        $accepted=$false
        for($i=0;$i -lt 12;$i++){
            $current=Get-Input (Get-Root)
            if($current){
                $value=$current.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
                if($value.Current.Value -ceq $Text){$accepted=$true;break}
            }
            Start-Sleep -Milliseconds 35
        }
        if(!$accepted){throw 'Paste was not observed at the actual input'}
        return $clock
    }
    function Public-Ready {
        $root=Join-Path (Join-Path $env:LOCALAPPDATA 'lat.cacaplay.cacatools.downloadmanager') 'components/media-tools'
        $pointerPath=Join-Path $root 'active.json'
        if (!(Test-Path -LiteralPath $pointerPath -PathType Leaf)) {return @{ready=$false;exactPins=$false}}
        try{
            $pointer=Get-Content -LiteralPath $pointerPath -Raw|ConvertFrom-Json
            if ($pointer.directory -notmatch '^[a-zA-Z0-9_.-]+$' -or $pointer.directory -in @('.','..') -or !$pointer.catalog_sequence -or $pointer.package_sha256 -ne '179cb2578997240a8d4977a9880ec8d02a5ee5543fcd0381ad7fb9b42d78bf88') {return @{ready=$false;exactPins=$false}}
            $dir=Join-Path (Join-Path $root 'versions') $pointer.directory
            $proof=Join-Path $dir 'catalog.json'
            if ((Get-FileHash -LiteralPath $proof -Algorithm SHA256).Hash.ToLowerInvariant() -ne $pointer.catalog_sha256) {return @{ready=$false;exactPins=$false}}
            $m=Get-Content -LiteralPath (Join-Path $dir 'component.json') -Raw|ConvertFrom-Json
            $expected=@{'yt-dlp.exe'='66674953fe251b89f4d08c5f0e35e0728679bd67ab3d7d05c0562af101dd3e7a';'deno.exe'='924397800533d3eb0ed0c889b20ad70e18b970d93acd8135bc043f425e528266';'ffmpeg.exe'='e88ac9e6896275df773cde74e48a88312c3c76814956682440a0f8e52c35b74f';'ffprobe.exe'='787482513fe1031d2b8ec400aae34204f6f18d1ea9cc27d8b0643e5d3772c6c3'}
            if ($m.id -ne 'media-tools' -or $m.version -ne '1.0.1' -or $m.files.Count -ne 4) {return @{ready=$false;exactPins=$false}}
            $seen=@{}
            foreach($f in $m.files) {
                if (!$expected.ContainsKey($f.name) -or $seen.ContainsKey($f.name) -or $expected[$f.name] -ne $f.sha256) {return @{ready=$false;exactPins=$false}}
                $seen[$f.name]=$true
                $file=Get-Item -LiteralPath (Join-Path $dir $f.name) -ErrorAction Stop
                if (($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $file.Length -ne $f.size -or (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -ne $f.sha256) {return @{ready=$false;exactPins=$false}}
            }
            $yt=($m.files|Where-Object {$_.name -eq 'yt-dlp.exe'}).version
            return @{ready=$true;exactPins=$true;version=$m.version;ytDlp=$yt}
        }catch{return @{ready=$false;exactPins=$false}}
    }
    if ($Mode -eq 'Probe') {
        $root=$null;$searchInput=$null
        try{$root=Get-Root;$searchInput=Get-Input $root}catch{}
        $native=Get-Process -Id $AppPid -ErrorAction SilentlyContinue
        $hasWindow=$native -and $native.MainWindowHandle -ne [IntPtr]::Zero
        $proc=@(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
        $desc=@($AppPid)
        for($i=0;$i -lt 5;$i++) {
            $next=@($proc | Where-Object {$desc -contains [int]$_.ParentProcessId} | ForEach-Object {[int]$_.ProcessId})
            $oldCount=$desc.Count
            $desc=@(($desc+$next)|Sort-Object -Unique)
            if($desc.Count -eq $oldCount){break}
        }
        $web=@($proc|Where-Object {$desc -contains [int]$_.ProcessId -and $_.Name -eq 'msedgewebview2.exe'})
        $flags=@($web|Where-Object {$_.CommandLine -match ('--remote-debugging-port[= ]'+$DebugPort+'(?:\s|$)')})
        $listener=@(Get-NetTCPConnection -LocalPort $DebugPort -State Listen -ErrorAction SilentlyContinue)
        Emit @{outcome='uia-probed';inputReady=[bool]$searchInput;mainWindowPresent=[bool]$hasWindow;webviewDescendants=$web.Count;debugFlagInDescendant=($flags.Count -gt 0);portListening=($listener.Count -gt 0)}
        exit 0
    }
    $root=Get-Root
    $searchInput=Get-Input $root
    if (!$searchInput) {Emit @{outcome='input-missing';count=0};exit 0}
    if($Mode -eq 'Provision'){
        $ready=Public-Ready
        if($ready.ready){Emit $ready;exit 0}
        $null=Put-Query $searchInput $Query
        $deadline=(Get-Date).AddSeconds(150)
        $accepted=$false
        while((Get-Date) -lt $deadline){
            $root=Get-Root
            if(!$root){break}
            if(!$accepted){
                $button=Find-Name $root @('Download and install','Descargar e instalar')
                if($button -and !$button.Current.IsOffscreen -and $button.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::IsInvokePatternAvailableProperty)){
                    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
                    $accepted=$true
                }
            }
            if(Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA 'lat.cacaplay.cacatools.downloadmanager/components/media-tools/active.json')){
                $ready=Public-Ready
                if($ready.ready){Emit $ready;exit 0}
            }
            Start-Sleep -Milliseconds 500
        }
        Emit @{ready=$false;exactPins=$false;outcome='public-native-install-inconclusive';promptAccepted=$accepted}
        exit 0
    }
    $watch=Put-Query $searchInput $Query
    $first=$null;$ten=$null;$complete=$null;$count=0;$outcome='ui-timeout';$listboxFound=$false;$readyFound=$false;$maxOptions=0
    $optionCond=[System.Windows.Automation.PropertyCondition]::new($typeProp,[System.Windows.Automation.ControlType]::ListItem)
    while($watch.ElapsedMilliseconds -lt 22000) {
        $root=Get-Root
        if(!$root){$outcome='qa-infrastructure-error';break}
        $panel=Find-Name $root @('Search suggestions','Sugerencias de búsqueda')
        if($panel){
            $listboxFound=$true
            $options=$panel.FindAll($scope,$optionCond)
            $count=$options.Count
            $maxOptions=[Math]::Max($maxOptions,$count)
            $visible=$false
            foreach($item in $options){if(!$item.Current.IsOffscreen){$visible=$true;break}}
            $ms=$watch.ElapsedMilliseconds
            if($visible -and $null -eq $first){$first=$ms}
            if($visible -and $count -ge 10 -and $null -eq $ten){$ten=$ms}
            $ready=Find-Name $panel @('Ready','Listos')
            $empty=Find-Name $panel @('No matches found.','No se encontraron coincidencias.')
            $failure=Find-Name $panel @('Retry search','Reintentar búsqueda')
            $required=Find-Name $panel @('Download and install','Descargar e instalar')
            if($required){$outcome='ui-component-required';break}
            if($failure){$outcome='ui-error';break}
            if($ready){$readyFound=$true}
            if($ready -and ($count -gt 0 -or $empty)){
                $complete=$ms
                $outcome=if($count -gt 0 -and $null -ne $first){'ok'}elseif($empty){'empty'}else{'qa-infrastructure-error'}
                break
            }
        }
        Start-Sleep -Milliseconds 50
    }
    Emit @{outcome=$outcome;count=$count;firstVisibleMs=$first;firstTenMs=$ten;firstThumbnailMs=$null;allReadyMs=$complete;inputAccepted=$true;listboxFound=$listboxFound;readyFound=$readyFound;maxOptions=$maxOptions}
} catch {
    # Never print UI names, provider messages, commands or paths.
    Emit @{outcome='uia-internal-error';inputReady=$false;count=0}
}
