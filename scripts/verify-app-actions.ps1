#Requires -Version 7.0
param([string]$PackageRoot='',[switch]$Daily,[switch]$Baseline)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$report=Join-Path $projectRoot ('artifacts/app-actions-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $report|Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=Get-Content (Join-Path $PSScriptRoot 'verify-quick-input.ps1') -Raw
$start=$source.IndexOf("Add-Type -TypeDefinition @'")+"Add-Type -TypeDefinition @'".Length
$end=$source.IndexOf("`n'@",$start)
$adapter=$source.Substring($start,$end-$start).Replace('QuickInputWin','AppActionsWin')
$extra=@'
  public static void Chord(params ushort[] keys){var input=new INPUT[keys.Length*2];for(int i=0;i<keys.Length;i++){input[i]=new INPUT{Type=1,Data=new UNION{Key=new KEY{Vk=keys[i]}}};input[input.Length-1-i]=new INPUT{Type=1,Data=new UNION{Key=new KEY{Vk=keys[i],Flags=2}}};}if(SendInput((uint)input.Length,input,Marshal.SizeOf<INPUT>())!=input.Length)throw new Exception("Keyboard injection failed");}
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int max);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
  public static IntPtr FindClass(uint pid,string prefix){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(256);GetClassName(h,s,256);if(p==pid&&s.ToString().StartsWith(prefix)&&IsWindowVisible(h)){found=h;return false;}return true;},IntPtr.Zero);return found;}
'@
$adapter=$adapter.Insert($adapter.LastIndexOf('}'),$extra);Add-Type -TypeDefinition $adapter
$oldDpi=[AppActionsWin]::SetThreadDpiAwarenessContext([IntPtr](-4));$previous=[AppActionsWin]::GetForegroundWindow()
$result=[ordered]@{status='running';daily=$Daily.IsPresent;baseline=$Baseline.IsPresent;checks=@();frames=@();limits=@('Real installed Windows Terminal; elevated launch and Windows uninstall are not invoked.','Uninstall is cancelled at ptools confirmation. Native menu availability is verified separately without invocation.')}
$owned=$null;$background=$null
function Check([bool]$ok,[string]$name,$evidence=$null){$result.checks+=@{name=$name;passed=$ok;evidence=$evidence};if(-not$ok){throw "FAILED: $name"};Write-Output "CHECK: $name"}
function Wait([scriptblock]$condition,[string]$name){$watch=[Diagnostics.Stopwatch]::StartNew();while($watch.ElapsedMilliseconds-lt15000){[Windows.Forms.Application]::DoEvents();if(&$condition){return};Start-Sleep -Milliseconds 50};throw "Timeout: $name"}
function Bounds([IntPtr]$h){$r=[AppActionsWin+RECT]::new();[void][AppActionsWin]::GetWindowRect($h,[ref]$r);return $r}
function Shot([IntPtr]$h,[string]$name){Check ([AppActionsWin]::IsWindowVisible($h)) 'Captured target is visible';Start-Sleep -Milliseconds 160;$r=Bounds $h;$b=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top);$g=[Drawing.Graphics]::FromImage($b);try{$g.CopyFromScreen($r.Left,$r.Top,0,0,$b.Size);$b.Save((Join-Path $report $name));$result.frames+=$name}finally{$g.Dispose();$b.Dispose()}}
function Actions {$labels=@();foreach($id in 410..417){$h=[AppActionsWin]::GetDlgItem($hostWindow,$id);if($h-ne[IntPtr]0-and[AppActionsWin]::IsWindowVisible($h)){$labels+=@{id=$id;text=[AppActionsWin]::Text($h)}}};return $labels}
try{
    if($Daily){$exe=Join-Path $projectRoot 'run/ptools.exe';$running=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'"|Where-Object ExecutablePath -eq $exe);Check ($running.Count-eq1) 'Exactly one daily host';$processId=$running[0].ProcessId;$data=Join-Path $projectRoot 'run/data'}
    else{$exe=Join-Path $PackageRoot 'ptools.exe';$data=Join-Path $report 'host-data';New-Item -ItemType Directory -Path $data|Out-Null;@{hotkey='Ctrl+Alt+Shift+Space';auto_update_check=$false;disabled_plugins=@('capture')}|ConvertTo-Json|Set-Content (Join-Path $data 'settings.json');$index=Start-Process $exe -ArgumentList @('--data-dir',$data,'--refresh-index') -WindowStyle Hidden -PassThru;Check ($index.WaitForExit(60000)-and$index.ExitCode-eq0) 'Real application index refresh';$owned=Start-Process $exe -ArgumentList @('--data-dir',$data,'--show') -WindowStyle Hidden -PassThru;$processId=$owned.Id}
    $result.runtime=@{exe=$exe;data=$data;pid=$processId;sha256=(Get-FileHash $exe).Hash;version=(Get-Item $exe).VersionInfo.ProductVersion;git_head=(& git -C $projectRoot rev-parse HEAD);worktree=(& git -C $projectRoot status --short)}
    Wait {$script:hostWindow=[AppActionsWin]::FindHost($processId);$hostWindow-ne[IntPtr]0} 'launcher'
    $edit=[AppActionsWin]::GetDlgItem($hostWindow,201);$list=[AppActionsWin]::GetDlgItem($hostWindow,202)
    [void][AppActionsWin]::Send($hostWindow,0x8001)
    $background=[Windows.Forms.Form]::new();$background.FormBorderStyle='None';$background.StartPosition='Manual';$background.BackColor=[Drawing.Color]::White;$background.Show()
    $number=0
    foreach($screen in [Windows.Forms.Screen]::AllScreens){
        $background.Bounds=$screen.Bounds;[void][AppActionsWin]::SetWindowPos($background.Handle,[IntPtr](-1),$screen.Bounds.X,$screen.Bounds.Y,$screen.Bounds.Width,$screen.Bounds.Height,0x50)
        $offsetY=if($screen.Primary){1100}else{140};[void][AppActionsWin]::SetWindowPos($hostWindow,[IntPtr](-1),($screen.Bounds.X+200),($screen.Bounds.Y+$offsetY),0,0,0x41)
        [void][AppActionsWin]::Focus($hostWindow,$edit);[AppActionsWin]::SetText($edit,'终端')
        if(-not$Baseline-and$number-eq0){$r=Bounds $list;$x=$r.Left+30;$y=$r.Top+25;[Windows.Forms.Cursor]::Position=[Drawing.Point]::new($x,$y);[void][AppActionsWin]::PostMessage($hostWindow,0x7B,$list,[IntPtr](($y-shl16)-bor($x-band0xffff)));Wait {$script:coldPopup=[AppActionsWin]::FindClass($processId,'#32768');$coldPopup-ne[IntPtr]0} 'first-selection context menu';Shot $hostWindow 'cold-context.png';[AppActionsWin]::Chord(0x1b);Wait {-not[AppActionsWin]::IsWindow($coldPopup)} 'cold context closes';Check (@(Actions|Where-Object text -like '卸载应用*').Count-eq1) 'First context waits for actual native capabilities'}
        if(-not$Baseline){Wait {@(Actions|Where-Object text -like '卸载应用*').Count-eq1} 'packaged Terminal actions'}else{Start-Sleep -Milliseconds 800}
        $labels=@(Actions);$dpi=[AppActionsWin]::GetDpiForWindow($hostWindow);$bounds=Bounds $hostWindow
        Check ($bounds.Bottom-le$screen.Bounds.Bottom-and$bounds.Right-le$screen.Bounds.Right) 'Launcher fits actual monitor' @{dpi=$dpi;bounds=$bounds;work_area=$screen.WorkingArea}
        Shot $hostWindow "terminal-$dpi.png";$result.checks+=@{name='Terminal native action labels';passed=$true;evidence=@{dpi=$dpi;actions=$labels}}
        if(-not$Baseline){
            Check (@($labels|Where-Object text -like '以管理员身份运行*').Count-eq1) 'Native packaged admin action and Ctrl+Enter available' $labels
            $r=Bounds $list;$x=$r.Left+30;$y=$r.Top+25;[Windows.Forms.Cursor]::Position=[Drawing.Point]::new($x,$y)
            [void][AppActionsWin]::PostMessage($hostWindow,0x7B,$list,[IntPtr](($y-shl16)-bor($x-band0xffff)))
            Wait {$script:popup=[AppActionsWin]::FindClass($processId,'#32768');$popup-ne[IntPtr]0} 'application action context menu';Shot $hostWindow "context-$dpi.png";[AppActionsWin]::Chord(0x1b);Wait {-not[AppActionsWin]::IsWindow($popup)} 'context menu closes with Escape'
            Check ([AppActionsWin]::IsWindowVisible($hostWindow)) 'Context cancellation retains launcher';[void][AppActionsWin]::Focus($hostWindow,$edit);$uninstall=@($labels|Where-Object text -like '卸载应用*')[0];[void][AppActionsWin]::PostMessage([AppActionsWin]::GetDlgItem($hostWindow,$uninstall.id),0xf5,[IntPtr]0,[IntPtr]0)
            Wait {$script:dialog=[AppActionsWin]::FindClass($processId,'#32770');$dialog-ne[IntPtr]0} 'ptools uninstall confirmation'
            Shot $dialog "uninstall-confirm-$dpi.png";$no=[AppActionsWin]::GetDlgItem($dialog,7);Check ($no-ne[IntPtr]0) 'Uninstall No button available; cancellation only';[void][AppActionsWin]::PostMessage($no,0xf5,[IntPtr]0,[IntPtr]0)
            Wait {-not[AppActionsWin]::IsWindow($dialog)} 'uninstall cancelled';Check ([AppActionsWin]::IsWindowVisible($hostWindow)) 'Cancelled uninstall retains launcher'
        }
        [AppActionsWin]::SetText($edit,'Windows PowerShell');Wait {@(Actions|Where-Object text -like '复制完整路径*').Count-eq1} 'traditional application actions';Check (@(Actions|Where-Object text -like '打开文件所在位置*').Count-eq1) 'Traditional path location and copy preserved';Shot $hostWindow "traditional-$dpi.png"
        [void][AppActionsWin]::Focus($hostWindow,$edit);$r=Bounds $hostWindow;[Windows.Forms.Cursor]::Position=[Drawing.Point]::new(($r.Left+100),($r.Top+200));[void][AppActionsWin]::PostMessage($hostWindow,0x8003,[IntPtr]0,[IntPtr]0x205);Wait {$script:trayPopup=[AppActionsWin]::FindClass($processId,'#32768');$trayPopup-ne[IntPtr]0} 'tray menu shared rendering';Shot $hostWindow "tray-$dpi.png";[AppActionsWin]::Chord(0x1b);Wait {-not[AppActionsWin]::IsWindow($trayPopup)} 'tray menu cancelled without changing settings'
        $number++
    }
    $shell=New-Object -ComObject Shell.Application;$terminal=$shell.Namespace('shell:AppsFolder').ParseName('Microsoft.WindowsTerminal_8wekyb3d8bbwe!App');Check ($null-ne$terminal) 'Windows Terminal remains installed'
    $result.status='passed'
}catch{$result.status='failed';$result.error=$_.Exception.Message;throw}
finally{if($background){$background.Close();$background.Dispose()};if($owned-and-not$owned.HasExited){$owned.Kill();[void]$owned.WaitForExit(5000)};if($Daily-and$hostWindow-ne[IntPtr]0){[void][AppActionsWin]::Send($hostWindow,0x10)};[void][AppActionsWin]::SetThreadDpiAwarenessContext($oldDpi);if($previous-ne[IntPtr]0){[void][AppActionsWin]::SetForegroundWindow($previous)};$result|ConvertTo-Json -Depth 10|Set-Content (Join-Path $report 'result.json');Write-Output "RESULT: $report"}
