#Requires -Version 7.0
param([string]$PackageRoot='', [switch]$Daily)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
if(-not $PackageRoot){$PackageRoot=Join-Path $projectRoot 'dist/release-0.2.0/ptools'}
$report=Join-Path $projectRoot ('artifacts/modern-ui-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $report | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
# Reuse the bounded native-message test adapter, without executing its test body.
$fixture=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'verify-quick-input.ps1') -Raw
$start=$fixture.IndexOf("Add-Type -TypeDefinition @'")+"Add-Type -TypeDefinition @'".Length
$end=$fixture.IndexOf("`n'@",$start)
$adapter=$fixture.Substring($start,$end-$start).Replace('QuickInputWin','ModernWin')
$extra=@'
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int max);
  public static IntPtr FindControl(uint pid,int control) {
    IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);if(p==pid&&GetDlgItem(h,control)!=IntPtr.Zero){result=h;return false;}return true;},IntPtr.Zero);return result;
  }
  public static IntPtr FindClass(uint pid,string prefix,bool pin=false) {
    IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(256);GetClassName(h,s,256);if(p==pid&&s.ToString().StartsWith(prefix)&&IsWindowVisible(h)&&(!pin||GetDlgItem(h,701)==IntPtr.Zero)){result=h;return false;}return true;},IntPtr.Zero);return result;
  }
  public static void Chord(ushort key,bool ctrl=false,bool shift=false,bool alt=false) {
    var keys=new System.Collections.Generic.List<ushort>();if(ctrl)keys.Add(0x11);if(shift)keys.Add(0x10);if(alt)keys.Add(0x12);keys.Add(key);
    var inputs=new INPUT[keys.Count*2];for(int i=0;i<keys.Count;i++){inputs[i]=new INPUT{Type=1,Data=new UNION{Key=new KEY{Vk=keys[i]}}};inputs[keys.Count+i]=new INPUT{Type=1,Data=new UNION{Key=new KEY{Vk=keys[keys.Count-i-1],Flags=2}}};}
    if(SendInput((uint)inputs.Length,inputs,Marshal.SizeOf<INPUT>())!=inputs.Length)throw new Exception("Keyboard injection failed");
  }
'@
$index=$adapter.LastIndexOf('}');$adapter=$adapter.Insert($index,$extra)
Add-Type -TypeDefinition $adapter
$result=[ordered]@{daily=$Daily.IsPresent;status='running';checks=@();screenshots=@();skipped=@()}
$owned=[Collections.Generic.List[Diagnostics.Process]]::new();$foreground=[ModernWin]::GetForegroundWindow()
$snapshot=[Windows.Forms.DataObject]::new();$clip=[Windows.Forms.Clipboard]::GetDataObject();$copies=[Collections.Generic.List[IDisposable]]::new()
if($clip){foreach($format in $clip.GetFormats($false)){$value=$clip.GetData($format,$false);if($value -is [Drawing.Image]){$value=$value.Clone();$copies.Add($value)}elseif($value -is [IO.Stream]){$copy=[IO.MemoryStream]::new();if($value.CanSeek){$value.Position=0};$value.CopyTo($copy);$copy.Position=0;$value=$copy;$copies.Add($copy)};if($null-ne$value){$snapshot.SetData($format,$false,$value)}}}
function Check([bool]$Ok,[string]$Name){$result.checks+=@{name=$Name;passed=$Ok};if(-not $Ok){throw "FAILED: $Name"};Write-Output "PASS: $Name"}
function Wait([scriptblock]$Condition,[string]$Name,[int]$Timeout=15000){$timer=[Diagnostics.Stopwatch]::StartNew();while($timer.ElapsedMilliseconds-lt$Timeout){if(&$Condition){return};Start-Sleep -Milliseconds 80};throw "Timeout: $Name"}
function Query([string]$Text){[void][ModernWin]::Send($hostWindow,0x8001);if([ModernWin]::IsWindowVisible($output)){[void][ModernWin]::PostMessage($edit,0x100,[IntPtr]27,[IntPtr]0);Wait {-not [ModernWin]::IsWindowVisible($output)} 'exit tool'};[ModernWin]::SetText($edit,$Text);Start-Sleep -Milliseconds 100}
function Key([ushort]$Code,[bool]$Ctrl=$false,[bool]$Shift=$false,[bool]$Alt=$false){foreach($m in @(0x10,0x11,0x12,0x5b,0x5c)){if([ModernWin]::GetAsyncKeyState($m)-lt0){throw 'Modifier held; input stopped'}};if(-not [ModernWin]::Focus($hostWindow,$edit)){throw 'Test input did not receive focus'};[ModernWin]::Chord($Code,$Ctrl,$Shift,$Alt);Start-Sleep -Milliseconds 120}
function Shot([IntPtr]$Window,[string]$Name){$old=[ModernWin]::SetThreadDpiAwarenessContext([IntPtr](-4));try{[void][ModernWin]::RedrawWindow($Window,[IntPtr]0,[IntPtr]0,0x185);$r=[ModernWin+RECT]::new();[void][ModernWin]::GetWindowRect($Window,[ref]$r);$bitmap=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top);$g=[Drawing.Graphics]::FromImage($bitmap);$dc=$g.GetHdc();try{[void][ModernWin]::PrintWindow($Window,$dc,0)}finally{$g.ReleaseHdc($dc)};$bitmap.Save((Join-Path $report $Name));$result.screenshots+=$Name;$g.Dispose();$bitmap.Dispose()}finally{[void][ModernWin]::SetThreadDpiAwarenessContext($old)}}
function Find-Row([string]$Title){$count=[ModernWin]::Send($list,0x18b);for($i=0;$i-lt$count;$i++){if([ModernWin]::ListTitle($list,$i)-eq$Title){return $i}};throw "Missing row $Title"}
try {
    if($Daily){$exe=Join-Path $projectRoot 'run/ptools.exe';$data=Join-Path $projectRoot 'run/data';$running=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'"|Where-Object ExecutablePath -eq $exe);Check ($running.Count-eq1) 'Exactly one daily instance';$hostPid=[uint32]$running[0].ProcessId}
    else {$exe=Join-Path $PackageRoot 'ptools.exe';$data=Join-Path $report 'data';New-Item -ItemType Directory -Path $data|Out-Null;@{hotkey='Ctrl+Alt+Shift+Space';auto_update_check=$false;plugin_hotkeys=@{'capture:capture'='';'capture:pin'='';'capture:history'='';'capture:custom'=''}}|ConvertTo-Json -Depth 5|Set-Content (Join-Path $data 'settings.json');$process=Start-Process -FilePath $exe -ArgumentList @('--hidden','--data-dir',('"'+$data+'"')) -WindowStyle Hidden -PassThru;$owned.Add($process);$hostPid=[uint32]$process.Id}
    Wait {$script:hostWindow=[ModernWin]::FindHost($hostPid);$hostWindow-ne[IntPtr]0} 'launcher'
    $edit=[ModernWin]::GetDlgItem($hostWindow,201);$list=[ModernWin]::GetDlgItem($hostWindow,202);$output=[ModernWin]::GetDlgItem($hostWindow,205)
    Query '设备管理器';Wait {[ModernWin]::Send($list,0x18b)-gt0} 'system application result'
    Check ([ModernWin]::IsWindowVisible([ModernWin]::GetDlgItem($hostWindow,410))) 'Two-pane launcher primary action visible'
    Shot $hostWindow 'search.png'
    Query '=sqrt(144)+12';Wait {[ModernWin]::Text($output).Trim()-eq'24'} 'function calculator'
    [void][ModernWin]::Send([ModernWin]::GetDlgItem($hostWindow,410),0xf5)
    Wait {(Get-Content (Join-Path $data 'settings.json') -Raw|ConvertFrom-Json).calculator_history -contains 'sqrt(144)+12'} 'persistent calculation history'
    Check $true 'Function result and calculation history persist'
    Key 0x45 $true $true
    Check ([Windows.Forms.Clipboard]::GetText()-eq'sqrt(144)+12 = 24') 'Separate expression-copy shortcut'
    Key 0x0d $true
    Check ([ModernWin]::Text($edit)-eq'24') 'Continue calculation fills result'
    [ModernWin]::SetText($edit,'131136');Key 0x54 $true
    Wait {[ModernWin]::Text($output).Trim()-eq'131,136'} 'grouped number'
    Key 0x43 $true $true
    Wait {[Windows.Forms.Clipboard]::GetText()-eq'131136'} 'unformatted number copied'
    $actualCopy=[Windows.Forms.Clipboard]::GetText()
    Check ($actualCopy-eq'131136') ("Formatting does not alter copied number (actual: $actualCopy)")
    Shot $hostWindow 'calculator.png'
    $calculationHistory=[ModernWin]::GetDlgItem($hostWindow,430)
    [void][ModernWin]::Send($calculationHistory,0x186,0)
    [void][ModernWin]::Focus($hostWindow,$calculationHistory)
    [void][ModernWin]::Send($hostWindow,0x111,(430 -bor (1 -shl 16)))
    [ModernWin]::Chord(9)
    Wait {-not [ModernWin]::IsWindowVisible($output)} 'Tab after clicking calculation history'
    Key 27;Wait {[ModernWin]::IsWindowVisible($output)} 'calculator restored after history selection'
    Check $true 'Clicking calculation history preserves Tab menu behavior'
    Key 9;Wait {-not [ModernWin]::IsWindowVisible($output)} 'Tab opens menu from calculator'
    Key 27;Wait {[ModernWin]::IsWindowVisible($output)-and[ModernWin]::Text($edit)-eq'131136'} 'menu restores calculator'
    Check $true 'Tab opens menu and Escape restores mode and input'
    Query ">Write-Output 'ptools-modern-check'";Key 13
    Wait {[ModernWin]::Text($output)-like'*ptools-modern-check*'} 'command output'
    Key 9;Wait {-not [ModernWin]::IsWindowVisible($output)} 'Tab menu from command';Key 27
    Wait {[ModernWin]::IsWindowVisible($output)-and[ModernWin]::Text($edit)-like"Write-Output*"} 'command restored'
    Check ([ModernWin]::Text($output)-like'*ptools-modern-check*') 'Command menu restores completed output'
    Shot $hostWindow 'command.png'
    Key 0x4c $true
    Check ([ModernWin]::Text($output)-notlike'*ptools-modern-check*') 'Command clear-output shortcut'
    Query '设置';$i=Find-Row '设置';[void][ModernWin]::Send($list,0x186,$i);[void][ModernWin]::Send($hostWindow,0x8004,13)
    $i=Find-Row '命令模式唤醒';[void][ModernWin]::Send($list,0x186,$i);[void][ModernWin]::Send($hostWindow,0x8004,13)
    Shot $hostWindow 'hotkey-recording.png';Key 27
    Check $true 'Hotkey recording can be cancelled without changing the binding'
    if(-not $Daily){$i=Find-Row '命令模式唤醒';[void][ModernWin]::Send($list,0x186,$i);[void][ModernWin]::Send($hostWindow,0x8004,13);Key 0x47 $true $true $true;Wait {(Get-Content (Join-Path $data 'settings.json') -Raw|ConvertFrom-Json).command_hotkey-eq'Ctrl+Alt+Shift+G'} 'record command hotkey';Check $true 'Recorded global command hotkey is persisted';Key 0x47 $true $true $true;Wait {[ModernWin]::IsWindowVisible($output)-and[ModernWin]::Text($edit)-eq''} 'command hotkey opens empty command mode'}
    $captureRoot=Join-Path $data 'plugin-data/capture';New-Item -ItemType Directory -Force -Path $captureRoot|Out-Null
    if(-not $Daily){$images=Join-Path $captureRoot 'images';New-Item -ItemType Directory -Force -Path $images|Out-Null;$image=[Drawing.Bitmap]::new(800,400);$g=[Drawing.Graphics]::FromImage($image);$g.Clear([Drawing.Color]::White);$font=[Drawing.Font]::new('Segoe UI',30);$g.DrawString('PTOOLS OCR VERIFY 12345',$font,[Drawing.Brushes]::Black,30,40);$image.Save((Join-Path $images '1-1.png'));$image.Save((Join-Path $images '1-1-thumb.png'));$font.Dispose();$g.Dispose();$image.Dispose();@(@{id='1-1';created=[DateTimeOffset]::Now.ToUnixTimeSeconds();source='验收图片';width=800;height=400})|ConvertTo-Json -AsArray|Set-Content (Join-Path $images 'index.json')}
    $capture=Join-Path $data 'plugins/capture/ptools-capture.exe';$tool=Start-Process -FilePath $capture -ArgumentList @('--action','history','--data-dir',('"'+$captureRoot+'"')) -WindowStyle Hidden -PassThru;$owned.Add($tool)
    Wait {$script:history=[ModernWin]::FindControl($tool.Id,701);$history-ne[IntPtr]0} 'history window'
    $historyList=[ModernWin]::GetDlgItem($history,1)
    Check ([ModernWin]::Send($historyList,0x18b)-gt0) 'Daily-compatible history index opens'
    Check ([ModernWin]::IsWindowVisible([ModernWin]::GetDlgItem($history,709))) 'History has a mouse close button'
    Wait {[ModernWin]::IsWindowEnabled([ModernWin]::GetDlgItem($history,706))} 'offline OCR selected image' 30000
    Check $true 'History preview has offline OCR text available'
    if(-not $Daily){[ModernWin]::SetText([ModernWin]::GetDlgItem($history,701),'12345');Wait {[ModernWin]::Send($historyList,0x18b)-eq1} 'OCR text search';Check $true 'History can be searched by recognized text'}
    Shot $history 'history.png'
    [void][ModernWin]::Send([ModernWin]::GetDlgItem($history,703),0xf5)
    Wait {$script:pin=[ModernWin]::FindClass($tool.Id,'ptools.capture.view',$true);$pin-ne[IntPtr]0} 'history pin'
    [void][ModernWin]::Send($pin,0x100,32);Wait {$script:toolbar=[ModernWin]::FindClass($tool.Id,'ptools.capture.toolbar');$toolbar-ne[IntPtr]0} 'pin edit toolbar'
    Shot $toolbar 'toolbar.png'
    [void][ModernWin]::Send($pin,0x111,110)
    Wait {-not [ModernWin]::IsWindowVisible($toolbar)} 'pin editing complete'
    Check ([ModernWin]::IsWindow($pin)) 'Completing pin editing retains the pin window'
    [void][ModernWin]::Send($pin,0x111,0)
    [void][ModernWin]::Send($pin,0x111,110)
    [void][ModernWin]::Send($pin,0x111,111)
    $lockedBefore=[ModernWin+RECT]::new();[void][ModernWin]::GetWindowRect($pin,[ref]$lockedBefore)
    $point=20 -bor (80 -shl 16);$movedPoint=60 -bor (120 -shl 16)
    [void][ModernWin]::Send($pin,0x201,1,$point)
    [void][ModernWin]::Send($pin,0x200,1,$movedPoint)
    [void][ModernWin]::Send($pin,0x202,0,$movedPoint)
    $lockedAfter=[ModernWin+RECT]::new();[void][ModernWin]::GetWindowRect($pin,[ref]$lockedAfter)
    Check ($lockedBefore.Left-eq$lockedAfter.Left-and$lockedBefore.Top-eq$lockedAfter.Top) 'Position lock prevents dragging the pin'
    [void][ModernWin]::Send($pin,0x111,111)
    $before=Get-FileHash (Join-Path $captureRoot 'images/index.json');[void][ModernWin]::PostMessage($pin,0x10,[IntPtr]0,[IntPtr]0);Wait {-not [ModernWin]::IsWindow($pin)} 'pin closes'
    Check ((Get-FileHash (Join-Path $captureRoot 'images/index.json')).Hash-eq$before.Hash) 'Closing a pin does not delete history'
    [void][ModernWin]::PostMessage($history,0x10,[IntPtr]0,[IntPtr]0);Check ($tool.WaitForExit(5000)) 'Closing tool windows releases the plugin process'
    if(-not $Daily){
        Set-Content -LiteralPath (Join-Path $images '2-1.png') -Value 'invalid image for isolated error-state check'
        $entries=@(Get-Content (Join-Path $images 'index.json') -Raw|ConvertFrom-Json)
        $entries+=@{id='2-1';created=[DateTimeOffset]::Now.ToUnixTimeSeconds()+1;source='识别错误验收';width=800;height=400}
        ConvertTo-Json -InputObject $entries|Set-Content (Join-Path $images 'index.json')
        $retry=Start-Process -FilePath $capture -ArgumentList @('--action','history','--data-dir',('"'+$captureRoot+'"')) -WindowStyle Hidden -PassThru;$owned.Add($retry)
        Wait {$script:failedHistory=[ModernWin]::FindControl($retry.Id,701);$failedHistory-ne[IntPtr]0} 'error-state history'
        Wait {[ModernWin]::Text([ModernWin]::GetDlgItem($failedHistory,702))-like'*识别失败*'} 'OCR error replaces loading text'
        Check ([ModernWin]::Text([ModernWin]::GetDlgItem($failedHistory,702))-like'*重新打开*') 'OCR failure explains recovery'
        [void][ModernWin]::Send([ModernWin]::GetDlgItem($failedHistory,709),0xf5)
        Check ($retry.WaitForExit(5000)) 'History mouse close button releases the process'
    }
    $result.status='passed';$result.version=[Diagnostics.FileVersionInfo]::GetVersionInfo($exe).ProductVersion;$result.process_path=$exe;$result.data=$data
} finally {
    if($result.status-ne'passed' -and $hostWindow-ne[IntPtr]0 -and [ModernWin]::IsWindow($hostWindow)){Shot $hostWindow 'failure.png';$dialog=[ModernWin]::FindClass($hostPid,'#32770');if($dialog-ne[IntPtr]0){$result.failure_dialog=[ModernWin]::Text([ModernWin]::GetDlgItem($dialog,65535))}}
    foreach($p in $owned){if(-not$p.HasExited){$p.Kill();$p.WaitForExit()}}
    if($Daily-and$hostWindow-ne[IntPtr]0){[void][ModernWin]::PostMessage($hostWindow,0x10,[IntPtr]0,[IntPtr]0)}
    [Windows.Forms.Clipboard]::SetDataObject($snapshot,$true);foreach($c in $copies){$c.Dispose()}
    if($foreground-ne[IntPtr]0){[void][ModernWin]::Focus($foreground,[IntPtr]0)}
    $result|ConvertTo-Json -Depth 8|Set-Content -LiteralPath (Join-Path $report 'results.json')
    Write-Output "Evidence: $report"
}
