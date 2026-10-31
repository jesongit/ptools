#Requires -Version 7.0
param([string]$Executable='', [string]$BaselineExecutable='', [switch]$BaselinePrepared, [switch]$Daily, [int]$Samples=5)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
if($Daily){$Executable=Join-Path $projectRoot 'run/ptools.exe';if($BaselineExecutable){throw 'Daily cannot launch a baseline'}}
if(-not $Executable){throw 'Executable is required'}
$report=Join-Path $projectRoot ('artifacts/capture-standby-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $report|Out-Null
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Threading;using System.Diagnostics;using System.Runtime.InteropServices;
public static class StandbyWin {
 [StructLayout(LayoutKind.Sequential)]public struct Io{public ulong ReadOps,WriteOps,OtherOps,ReadBytes,WriteBytes,OtherBytes;}
 [DllImport("kernel32.dll")]static extern bool GetProcessIoCounters(IntPtr process,out Io counters);
 public static Io ProcessIo(int pid){using(var p=Process.GetProcessById(pid)){if(!GetProcessIoCounters(p.Handle,out Io io))throw new Exception("I/O counters unavailable");return io;}}
 delegate bool EnumProc(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(EnumProc f,IntPtr l);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]static extern IntPtr GetDlgItem(IntPtr h,int id);
 [DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]static extern bool ShowWindow(IntPtr h,int mode);
 [DllImport("user32.dll")]static extern bool AttachThreadInput(uint a,uint b,bool attach);
 [DllImport("kernel32.dll")]static extern uint GetCurrentThreadId();
 [DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int attr,out int value,int size);
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(Point point);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint flags);
 [StructLayout(LayoutKind.Sequential)]struct Point{public int X,Y;}
 public static bool Visible(IntPtr h){DwmGetWindowAttribute(h,14,out int cloak,4);GetWindowRect(h,out Rect r);return IsWindowVisible(h)&&cloak==0&&GetAncestor(WindowFromPoint(new Point{X=(r.Left+r.Right)/2,Y=(r.Top+r.Bottom)/2}),2)==h;}
 public static bool FocusHost(IntPtr h){uint own=GetCurrentThreadId(),fg=GetWindowThreadProcessId(GetForegroundWindow(),out _),target=GetWindowThreadProcessId(h,out _);bool a=own!=fg&&AttachThreadInput(own,fg,true),b=own!=target&&target!=fg&&AttachThreadInput(own,target,true);try{Send(h,0x8001);ShowWindow(h,1);SetForegroundWindow(h);for(int i=0;i<20;i++){if(GetForegroundWindow()==h&&IsWindowVisible(h))return true;Thread.Sleep(10);}return false;}finally{if(b)AttachThreadInput(own,target,false);if(a)AttachThreadInput(own,fg,false);}}
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,uint m,IntPtr w,IntPtr l);
 [DllImport("user32.dll")]public static extern bool UpdateWindow(IntPtr h);
 [DllImport("dwmapi.dll")]public static extern int DwmFlush();
 [DllImport("user32.dll")]public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out Rect r);
 [StructLayout(LayoutKind.Sequential)]public struct Rect{public int Left,Top,Right,Bottom;}
 [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW")]static extern IntPtr SendRaw(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint timeout,out UIntPtr result);
 public static void Send(IntPtr h,uint m,long w=0){if(SendRaw(h,m,new IntPtr(w),IntPtr.Zero,2,10000,out _)==IntPtr.Zero)throw new Exception("Window query timed out");}
 public static IntPtr Find(uint pid,string cls,bool visible=false){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(256);GetClassName(h,s,256);if(p==pid&&s.ToString().StartsWith(cls)&&(!visible||IsWindowVisible(h))){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr Host(uint pid){IntPtr found=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);if(p==pid&&GetDlgItem(h,201)!=IntPtr.Zero){found=h;return false;}return true;},IntPtr.Zero);return found;}
 public static IntPtr WaitView(uint pid){var t=Stopwatch.StartNew();while(t.ElapsedMilliseconds<15000){var h=Find(pid,"ptools.capture.view",true);if(h!=IntPtr.Zero){UpdateWindow(h);DwmFlush();if(Visible(h))return h;}Thread.Sleep(2);}throw new Exception("Capture overlay is unavailable or covered");}
}
'@
function Wait([scriptblock]$Condition,[string]$Name){$t=[Diagnostics.Stopwatch]::StartNew();while($t.ElapsedMilliseconds-lt15000){if(&$Condition){return};Start-Sleep -Milliseconds 30};throw "Timeout: $Name"}
function Resources([Diagnostics.Process]$Process){$Process.Refresh();$io=[StandbyWin]::ProcessIo($Process.Id);[ordered]@{pid=$Process.Id;working_set_bytes=$Process.WorkingSet64;private_bytes=$Process.PrivateMemorySize64;peak_working_set_bytes=$Process.PeakWorkingSet64;cpu_ms=$Process.TotalProcessorTime.TotalMilliseconds;handles=$Process.HandleCount;threads=$Process.Threads.Count;io_read_bytes=$io.ReadBytes;io_write_bytes=$io.WriteBytes}}
function Gpu([int]$ProcessId){
 try {
  $memory=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction Stop|Where-Object Name -like "pid_${ProcessId}_*")
  $engines=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction Stop|Where-Object Name -like "pid_${ProcessId}_*"|Select-Object Name,UtilizationPercentage)
  $boardMemory=$null;if(Get-Command nvidia-smi -ErrorAction SilentlyContinue){$boardMemory=@(& nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits)}
  return @{available=($memory.Count-gt0);dedicated_bytes=($memory|Measure-Object DedicatedUsage -Sum).Sum;shared_bytes=($memory|Measure-Object SharedUsage -Sum).Sum;engines=$engines;board_total_used_mib=$boardMemory;scope='Windows per-process counters plus optional NVIDIA whole-board memory; no board-power meter'}
 }catch{return @{available=$false;reason=$_.Exception.Message}}
}
function Diagnostics([int]$ProcessId,[string]$Data){
 $controller=[StandbyWin]::Find($ProcessId,'ptools.capture.controller')
 if($controller-eq[IntPtr]0){throw 'Controller missing'}
 [StandbyWin]::Send($controller,0x8017)
 Get-Content (Join-Path $Data '.capture-diagnostics.json') -Raw|ConvertFrom-Json
}
function Idle([Diagnostics.Process]$Process,[string]$Data,[int]$Seconds=10){
 $before=Diagnostics $Process.Id $Data;$start=Resources $Process;$timer=[Diagnostics.Stopwatch]::StartNew()
 Start-Sleep -Seconds $Seconds
 $finish=Resources $Process;$end=Diagnostics $Process.Id $Data
 if($before.hdr.activity.sessions_started-ne$end.hdr.activity.sessions_started-or$before.hdr.activity.frames_received-ne$end.hdr.activity.frames_received-or$end.hdr.activity.active_sessions-ne0-or$end.open_windows-ne0){throw 'Idle worker captured frames or retained a tool window/session'}
 $delta=$finish.cpu_ms-$start.cpu_ms
 @{duration_ms=$timer.ElapsedMilliseconds;cpu_ms=$delta;cpu_percent_machine=100*$delta/$timer.ElapsedMilliseconds/[Environment]::ProcessorCount;io_read_bytes=$finish.io_read_bytes-$start.io_read_bytes;io_write_bytes=$finish.io_write_bytes-$start.io_write_bytes;before=$start;after=$finish;diagnostics_before=$before;diagnostics_after=$end;gpu=(Gpu $Process.Id)}
}
$result=[ordered]@{status='running';timestamp=(Get-Date).ToString('o');daily=$Daily.IsPresent;source_commit=(git -C $projectRoot rev-parse HEAD);worktree=@(git -C $projectRoot status --short);logical_processors=[Environment]::ProcessorCount;cases=@();limitations=@('Registered hotkey dispatch via native WM_HOTKEY, not physical key injection','No board-power meter; GPU counters are per-process samples','No saved desktop images or clipboard/history changes from this probe')}
$owned=[Collections.Generic.List[Diagnostics.Process]]::new();$dpi=[StandbyWin]::SetThreadDpiAwarenessContext([IntPtr](-4))
try {
 $cases=@();if($BaselineExecutable){$cases+=@{label='baseline';exe=$BaselineExecutable;warm=$BaselinePrepared.IsPresent}};$cases+=@{label='candidate';exe=$Executable;warm=$true}
 foreach($case in $cases){
  if($Daily){
   $hosts=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'"|Where-Object ExecutablePath -eq $Executable)
   if($hosts.Count-ne1){throw 'Daily host is not unique'};$hostProcess=Get-Process -Id $hosts[0].ProcessId;$data=Join-Path $projectRoot 'run/data'
  }else{
   $data=Join-Path $report "$($case.label)-data";New-Item -ItemType Directory -Path $data|Out-Null
   @{hotkey='Ctrl+Alt+Shift+Space';disabled_plugins=@('applications');plugin_hotkeys=@{'capture:capture'='Ctrl+Alt+Shift+4';'capture:pin'='';'capture:history'='';'capture:custom'='';'capture:quick'='';'capture:settings'=''}}|ConvertTo-Json -Depth 5|Set-Content (Join-Path $data 'settings.json')
   $hostProcess=Start-Process $case.exe -ArgumentList @('--hidden','--data-dir',$data) -WindowStyle Hidden -PassThru;$owned.Add($hostProcess)
  }
  Wait {$script:hostWindow=[StandbyWin]::Host($hostProcess.Id);$hostWindow-ne[IntPtr]0} 'host controller'
  $pluginData=Join-Path $data 'plugin-data/capture';$capturePath=Join-Path $data 'plugins/capture/ptools-capture.exe'
  $entry=[ordered]@{label=$case.label;host_path=$case.exe;host_sha256=(Get-FileHash $case.exe).Hash;host_pid=$hostProcess.Id;host_version=[Diagnostics.FileVersionInfo]::GetVersionInfo($case.exe).ProductVersion;samples=@()}
  if($case.warm){
   Wait {$script:children=@(Get-CimInstance Win32_Process -Filter "Name='ptools-capture.exe'"|Where-Object {$_.ParentProcessId-eq$hostProcess.Id-and$_.ExecutablePath-eq$capturePath});$children.Count-eq1} 'host-owned standby process'
   $worker=Get-Process -Id $children[0].ProcessId
   Wait {try{$script:ready=Diagnostics $worker.Id $pluginData;$ready.keep_warm-and$null-ne$ready.hdr.activity.prewarm_ms}catch{$false}} 'prewarm completed'
   if($ready.hdr.activity.prewarm_error){throw "Prewarm failed: $($ready.hdr.activity.prewarm_error)"}
   if(-not$Daily-and($ready.hdr.activity.sessions_started-ne0-or$ready.hdr.activity.frames_received-ne0)){throw 'Prewarm captured a frame'}
   $entry.prewarm=$ready;$entry.idle_before=Idle $worker $pluginData
  }
  for($i=0;$i-lt$Samples;$i++){
   if(-not[StandbyWin]::FocusHost($hostWindow)){throw 'Cannot focus isolated host; no dispatch sent'}
   $cpuStart=0;if($case.warm){$worker.Refresh();$cpuStart=$worker.TotalProcessorTime.TotalMilliseconds}
   $timer=[Diagnostics.Stopwatch]::StartNew();[void][StandbyWin]::PostMessage($hostWindow,0x312,[IntPtr]1000,[IntPtr]0)
   if(-not$case.warm){Wait {$script:children=@(Get-CimInstance Win32_Process -Filter "Name='ptools-capture.exe'"|Where-Object {$_.ParentProcessId-eq$hostProcess.Id-and$_.ExecutablePath-eq$capturePath});$children.Count-eq1} 'on-demand capture';$worker=Get-Process -Id $children[0].ProcessId}
   $view=[StandbyWin]::WaitView($worker.Id);$openMs=$timer.Elapsed.TotalMilliseconds
   $bounds=[StandbyWin+Rect]::new();[void][StandbyWin]::GetWindowRect($view,[ref]$bounds)
   $sample=@{index=$i;open_composed_ms=$openMs;pid=$worker.Id;resources=(Resources $worker);dpi=[StandbyWin]::GetDpiForWindow($view);bounds=$bounds}
   $sample.capture_cpu_ms=$sample.resources.cpu_ms-$cpuStart
   if($case.warm-and$i-eq0){$sample.active_diagnostics=Diagnostics $worker.Id $pluginData}
   if($i-eq0){$sample.gpu=Gpu $worker.Id}
   [StandbyWin]::Send($view,0x100,27)
   if($case.warm){Wait {[StandbyWin]::Find($worker.Id,'ptools.capture.view',$true)-eq[IntPtr]0} 'capture closed';$sample.diagnostics=Diagnostics $worker.Id $pluginData;if($sample.diagnostics.hdr.activity.active_sessions-ne0){throw 'Session left open'}}
   elseif(-not$worker.WaitForExit(5000)){throw 'Standalone legacy worker did not exit'}
   $entry.samples+=,$sample;Start-Sleep -Milliseconds 400
  }
  $entry.capture_path=$capturePath;$entry.capture_sha256=(Get-FileHash $capturePath).Hash
  if($case.warm){
   $entry.idle_after=Idle $worker $pluginData;$entry.standby_pid_reused=(@($entry.samples.pid|Select-Object -Unique).Count-eq1);if(-not$entry.standby_pid_reused){throw 'Worker was respawned'}
   if(-not[StandbyWin]::FocusHost($hostWindow)){throw 'Cannot focus host after idle'}
   $resume=[Diagnostics.Stopwatch]::StartNew();[void][StandbyWin]::PostMessage($hostWindow,0x312,[IntPtr]1000,[IntPtr]0)
   $view=[StandbyWin]::WaitView($worker.Id);$entry.resume_after_idle_ms=$resume.Elapsed.TotalMilliseconds
   [StandbyWin]::Send($view,0x100,27);Start-Sleep -Milliseconds 2200
   $entry.final_diagnostics=Diagnostics $worker.Id $pluginData
   if($entry.final_diagnostics.hdr.activity.devices_created-ne$entry.prewarm.hdr.activity.devices_created){throw 'Device was recreated after idle'}
  }
  $result.cases+=,$entry
  if(-not$Daily){$hostProcess.Kill();$hostProcess.WaitForExit();if($case.warm-and-not$worker.WaitForExit(5000)){throw 'Host exit left the standby process alive'}}
 }
 if(-not$Daily){
  $disabledData=Join-Path $report 'disabled-data';New-Item -ItemType Directory -Path $disabledData|Out-Null
  @{hotkey='Ctrl+Alt+Shift+Space';disabled_plugins=@('capture','applications')}|ConvertTo-Json|Set-Content (Join-Path $disabledData 'settings.json')
  $disabledHost=Start-Process $Executable -ArgumentList @('--hidden','--data-dir',$disabledData) -WindowStyle Hidden -PassThru;$owned.Add($disabledHost)
  Wait {[StandbyWin]::Host($disabledHost.Id)-ne[IntPtr]0} 'disabled host ready';Start-Sleep -Seconds 2
  $result.disabled_plugin_has_no_worker=@(Get-CimInstance Win32_Process -Filter "Name='ptools-capture.exe'"|Where-Object ParentProcessId -eq $disabledHost.Id).Count-eq0
  if(-not$result.disabled_plugin_has_no_worker){throw 'Disabled capture plugin was started'}
  $disabledHost.Kill();$disabledHost.WaitForExit()
 }
 $result.status='passed'
}finally{
 foreach($p in $owned){if(-not$p.HasExited){$p.Kill($true);$p.WaitForExit()}}
 [void][StandbyWin]::SetThreadDpiAwarenessContext($dpi)
 $result|ConvertTo-Json -Depth 14|Set-Content (Join-Path $report 'results.json')
 Write-Output "Evidence: $report"
}
$result.cases|ForEach-Object {[pscustomobject]@{label=$_.label;open_ms=($_.samples.open_composed_ms|ForEach-Object {[Math]::Round($_)})-join',';idle_working_set_mib=if($_.idle_after){[Math]::Round($_.idle_after.after.working_set_bytes/1MB,1)}else{0};idle_cpu_ms=$_.idle_after.cpu_ms}}
