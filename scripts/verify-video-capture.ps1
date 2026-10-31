#Requires -Version 7.0
param([Parameter(Mandatory)][string]$Executable,[Parameter(Mandatory)][string]$FixtureRoot,[string]$BaselineExecutable='',[switch]$Prepared)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
$report=Join-Path $projectRoot ('artifacts/video-capture-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $report|Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=Get-Content (Join-Path $PSScriptRoot 'verify-quick-input.ps1') -Raw
$start=$source.IndexOf("Add-Type -TypeDefinition @'")+"Add-Type -TypeDefinition @'".Length;$end=$source.IndexOf("`n'@",$start)
$adapter=$source.Substring($start,$end-$start).Replace('QuickInputWin','VideoVerifyWin')
$extra=@'
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);
 [DllImport("user32.dll")]public static extern bool UpdateWindow(IntPtr h);
 [DllImport("dwmapi.dll")]public static extern int DwmFlush();
 [DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int attr,out int value,int size);
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(Point point);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint flags);
 [StructLayout(LayoutKind.Sequential)]struct Point{public int X,Y;}
 public static string Visibility(IntPtr h){DwmGetWindowAttribute(h,14,out int cloak,4);GetWindowRect(h,out RECT r);return "cloaked="+cloak+";center_root_matches="+(GetAncestor(WindowFromPoint(new Point{X=(r.Left+r.Right)/2,Y=(r.Top+r.Bottom)/2}),2)==h)+";foreground_matches="+(GetAncestor(GetForegroundWindow(),2)==h);}
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
 public static IntPtr Named(string title,uint process=0,string cls="") {IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(1024);GetWindowText(h,s,1024);var c=new StringBuilder(256);GetClassName(h,c,256);if((process==0||process==p)&&s.ToString().StartsWith(title)&&c.ToString().StartsWith(cls)){result=h;return false;}return true;},IntPtr.Zero);return result;}
'@
$adapter=$adapter.Insert($adapter.LastIndexOf('}'),$extra);Add-Type -TypeDefinition $adapter
$dpi=[VideoVerifyWin]::SetThreadDpiAwarenessContext([IntPtr](-4));$foreground=[VideoVerifyWin]::GetForegroundWindow()
$snapshot=[Windows.Forms.DataObject]::new();$original=[Windows.Forms.Clipboard]::GetDataObject();$copies=[Collections.Generic.List[IDisposable]]::new()
if($original){foreach($format in $original.GetFormats($false)){$value=$original.GetData($format,$false);if($value-is[Drawing.Image]){$value=$value.Clone();$copies.Add($value)}elseif($value-is[IO.Stream]){$stream=[IO.MemoryStream]::new();if($value.CanSeek){$value.Position=0};$value.CopyTo($stream);$stream.Position=0;$value=$stream;$copies.Add($stream)}elseif($value-is[Array]){$value=$value.Clone()}elseif($value-isnot[string]-and$null-ne$value){throw 'Unsupported clipboard format; no test input sent'};if($null-ne$value){$snapshot.SetData($format,$false,$value)}}}
$result=[ordered]@{status='running';captures=@();limits=@('Synthetic SDR MP4 actually playing in isolated Edge on enabled HDR and SDR outputs; streaming sites and genuine HDR10 content are separate compatibility cases');clipboard_restored=$false}
$owned=[Collections.Generic.List[Diagnostics.Process]]::new();$browser=[IntPtr]0
function Wait([scriptblock]$condition,[string]$name){$watch=[Diagnostics.Stopwatch]::StartNew();while($watch.ElapsedMilliseconds-lt15000){if(&$condition){return};Start-Sleep -Milliseconds 80};throw "Timeout: $name"}
function Bounds([IntPtr]$window){$r=[VideoVerifyWin+RECT]::new();[void][VideoVerifyWin]::GetWindowRect($window,[ref]$r);return $r}
function Shot([IntPtr]$window,[string]$name){if(-not[VideoVerifyWin]::IsWindowVisible($window)-or[VideoVerifyWin]::Visibility($window)-notlike'cloaked=0;center_root_matches=True;*'){throw 'Refusing invisible or covered scene'};$r=Bounds $window;$b=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top);$g=[Drawing.Graphics]::FromImage($b);try{$g.CopyFromScreen($r.Left,$r.Top,0,0,$b.Size);$b.Save((Join-Path $report $name))}finally{$g.Dispose();$b.Dispose()}}
try{
 $edge=Join-Path ${env:ProgramFiles(x86)} 'Microsoft/Edge/Application/msedge.exe';$profile=Join-Path $report 'edge-profile';$page=[uri]::new((Join-Path ([IO.Path]::GetFullPath($FixtureRoot)) 'index.html')).AbsoluteUri
 $p=Start-Process $edge -ArgumentList @("--user-data-dir=$profile",'--no-first-run','--no-default-browser-check','--disable-background-mode','--autoplay-policy=no-user-gesture-required',"--app=$page") -WindowStyle Normal -PassThru;$owned.Add($p)
 Wait {$script:browser=[VideoVerifyWin]::Named('PTOOLS VIDEO ');$browser-ne[IntPtr]0} 'video fixture loaded'
 # Make the video visible at physical high DPI before waiting for playback.
 $initial=[Windows.Forms.Screen]::PrimaryScreen.Bounds
 [void][VideoVerifyWin]::SetWindowPos($browser,[IntPtr](-1),$initial.Left+20,$initial.Top+20,[Math]::Min(2100,$initial.Width-40),[Math]::Min(1300,$initial.Height-40),0x40)
 [void][VideoVerifyWin]::SetForegroundWindow($browser)
 $result.fixture_focus=[VideoVerifyWin]::Focus($browser,[IntPtr]0)
 $result.fixture_visibility=[VideoVerifyWin]::Visibility($browser)
 try { Wait {$script:browser=[VideoVerifyWin]::Named('PTOOLS VIDEO PLAYING');$browser-ne[IntPtr]0} 'video is genuinely playing' }
 catch { $browser=[VideoVerifyWin]::Named('PTOOLS VIDEO ');if($browser-ne[IntPtr]0){Shot $browser 'playback-wait.png';$result.playback_wait_title=[VideoVerifyWin]::Text($browser)};throw }
 $screens=@([Windows.Forms.Screen]::AllScreens|Sort-Object {$_.Bounds.Left})
 $programs=@();if($BaselineExecutable){$programs+=@{label='baseline';exe=$BaselineExecutable}};$programs+=@{label='candidate';exe=$Executable}
 foreach($screen in $screens){
  $bounds=$screen.Bounds;$width=[Math]::Min(2100,$bounds.Width-40);$height=[Math]::Min(1300,$bounds.Height-40)
  [void][VideoVerifyWin]::SetWindowPos($browser,[IntPtr](-1),$bounds.Left+20,$bounds.Top+20,$width,$height,0x40);Start-Sleep -Milliseconds 1200
  # Edge applies WM_DPICHANGED's suggested size asynchronously on a monitor move.
  [void][VideoVerifyWin]::SetWindowPos($browser,[IntPtr](-1),$bounds.Left+20,$bounds.Top+20,$width,$height,0x40);Start-Sleep -Milliseconds 350
  $screenLabel=if($screen.Primary){'primary'}else{'secondary'};Shot $browser "$screenLabel-browser-before.png"
  foreach($program in $programs){
   $label="$screenLabel-$($program.label)";$data=Join-Path $report $label;New-Item -ItemType Directory -Path $data|Out-Null
   @{detect_ui=$false;include_cursor=$false}|ConvertTo-Json|Set-Content (Join-Path $data 'settings.json')
   $br=Bounds $browser;$watch=[Diagnostics.Stopwatch]::StartNew();$usePrepared=$Prepared.IsPresent-and$program.label-eq'candidate'
   if($usePrepared){
    $info=[Diagnostics.ProcessStartInfo]::new($program.exe);$info.UseShellExecute=$false;$info.CreateNoWindow=$true;$info.RedirectStandardInput=$true;$info.RedirectStandardError=$true;$info.ArgumentList.Add('--interactive')
    $capture=[Diagnostics.Process]::Start($info);$owned.Add($capture)
    $capture.StandardInput.WriteLine((@{protocol_version=2;operation='prepare';action='capture';data_dir=$data}|ConvertTo-Json -Compress));$capture.StandardInput.Flush()
    Wait {$script:controller=[VideoVerifyWin]::Named('ptools capture controller',$capture.Id,'ptools.capture.controller');$controller-ne[IntPtr]0} 'prepared controller'
    Wait {try{[void][VideoVerifyWin]::Send($controller,0x8017);$script:ready=Get-Content (Join-Path $data '.capture-diagnostics.json') -Raw|ConvertFrom-Json;$ready.keep_warm-and$null-ne$ready.hdr.activity.prewarm_ms}catch{$false}} 'prepared WGC device'
    if($ready.hdr.activity.prewarm_error-or$ready.hdr.activity.frames_received-ne0-or$ready.hdr.activity.sessions_started-ne0){throw 'Preparation failed or captured a frame'}
    $watch.Restart();$capture.StandardInput.WriteLine((@{protocol_version=2;operation='invoke';action='capture';data_dir=$data}|ConvertTo-Json -Compress));$capture.StandardInput.Flush()
   }else{
    $capture=Start-Process $program.exe -ArgumentList @('--action','capture','--data-dir',$data) -WindowStyle Hidden -RedirectStandardError (Join-Path $report ("$label-capture.log")) -PassThru;$owned.Add($capture)
   }
   Wait {$script:overlay=[VideoVerifyWin]::Named('ptools 截图',$capture.Id,'ptools.capture.view');$overlay-ne[IntPtr]0-and[VideoVerifyWin]::IsWindowVisible($overlay)} 'native capture overlay'
   $captureOpenMs=$watch.ElapsedMilliseconds;$capture.Refresh();$cpuMs=$capture.TotalProcessorTime.TotalMilliseconds;[void][VideoVerifyWin]::UpdateWindow($overlay);[void][VideoVerifyWin]::DwmFlush();Start-Sleep -Milliseconds 120;$r=Bounds $overlay
   $x=$br.Left-$r.Left;$y=$br.Top-$r.Top;$right=$x+($br.Right-$br.Left);$bottom=$y+($br.Bottom-$br.Top)
   [void][VideoVerifyWin]::Send($overlay,0x201,1,(($y-shl16)-bor($x-band65535)))
   [void][VideoVerifyWin]::Send($overlay,0x200,1,(($bottom-shl16)-bor($right-band65535)))
   [void][VideoVerifyWin]::Send($overlay,0x202,0,(($bottom-shl16)-bor($right-band65535)))
   [void][VideoVerifyWin]::UpdateWindow($overlay);[void][VideoVerifyWin]::DwmFlush();Start-Sleep -Milliseconds 120
   # Only our browser rectangle is captured; no other desktop window is persisted.
   $freeze=[Drawing.Bitmap]::new($br.Right-$br.Left,$br.Bottom-$br.Top);$g=[Drawing.Graphics]::FromImage($freeze);try{$g.CopyFromScreen($br.Left,$br.Top,0,0,$freeze.Size);$freeze.Save((Join-Path $report "$label-frozen.png"))}finally{$g.Dispose();$freeze.Dispose()}
   [void][VideoVerifyWin]::Send($overlay,0x100,13)
   Wait {[Windows.Forms.Clipboard]::ContainsImage()} 'image copied from native capture'
   $image=[Windows.Forms.Clipboard]::GetImage();try{$image.Save((Join-Path $report "$label-export.png"),[Drawing.Imaging.ImageFormat]::Png)}finally{$image.Dispose()}
   if($usePrepared){
    if($capture.HasExited){throw 'Prepared worker exited after copying'}
    [void][VideoVerifyWin]::Send($controller,0x8017);$diagnostics=Get-Content (Join-Path $data '.capture-diagnostics.json') -Raw|ConvertFrom-Json
    if($diagnostics.hdr.activity.active_sessions-ne0-or$diagnostics.open_windows-ne0){throw 'Capture session/window survived export'}
    $capture.StandardInput.Close()
   }
   if(-not$capture.WaitForExit(5000)){throw 'Capture process did not exit after copying/EOF'}
   if($usePrepared){$capture.StandardError.ReadToEnd()|Set-Content (Join-Path $report ("$label-capture.log"))}
   $result.captures+=@{label=$label;version=[Diagnostics.FileVersionInfo]::GetVersionInfo($program.exe).ProductVersion;path=$program.exe;sha256=(Get-FileHash $program.exe).Hash;capture_open_ms=$captureOpenMs;capture_cpu_ms=$cpuMs;monitor=$screen.DeviceName;monitor_bounds=$bounds.ToString();export="$label-export.png";frozen="$label-frozen.png"}
   Write-Output "PASS: $label native capture and export ($captureOpenMs ms to open)"
  }
 }
 $result.status='captured-requires-pixel-analysis'
}finally{
 if($browser-ne[IntPtr]0){[void][VideoVerifyWin]::PostMessage($browser,0x10,[IntPtr]0,[IntPtr]0)}
 foreach($p in $owned){if(-not$p.HasExited){$p.Kill($true);$p.WaitForExit()}}
 # Edge's launcher can exit after handing off to its actual browser process.
 if($profile){foreach($p in @(Get-CimInstance Win32_Process -Filter "Name='msedge.exe'"|Where-Object {$_.CommandLine-and$_.CommandLine.Contains($profile)-and$_.CommandLine-notlike'*--type=*'})){try{(Get-Process -Id $p.ProcessId -ErrorAction Stop).Kill($true)}catch{}}}
 [Windows.Forms.Clipboard]::SetDataObject($snapshot,$true);$result.clipboard_restored=$true;foreach($c in $copies){$c.Dispose()}
 if($foreground-ne[IntPtr]0){[void][VideoVerifyWin]::Focus($foreground,[IntPtr]0)};[void][VideoVerifyWin]::SetThreadDpiAwarenessContext($dpi)
 $result|ConvertTo-Json -Depth 7|Set-Content (Join-Path $report 'results.json');Write-Output "Evidence: $report"
}
