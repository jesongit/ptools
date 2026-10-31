#Requires -Version 7.0
param([string]$Executable='', [string]$BaselineExecutable='')
$ErrorActionPreference='Stop';$projectRoot=Split-Path -Parent $PSScriptRoot
if(-not$Executable){$Executable=Join-Path $projectRoot 'target/release/ptools-capture.exe'}
$report=Join-Path $projectRoot ('artifacts/window-frames-'+(Get-Date -Format 'yyyyMMdd-HHmmss'));New-Item -ItemType Directory -Path $report -Force|Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=Get-Content (Join-Path $PSScriptRoot 'verify-quick-input.ps1') -Raw;$start=$source.IndexOf("Add-Type -TypeDefinition @'")+"Add-Type -TypeDefinition @'".Length;$end=$source.IndexOf("`n'@",$start);$adapter=$source.Substring($start,$end-$start).Replace('QuickInputWin','FrameVerifyWin')
$extra=@'
 [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int width,int height,uint flags);
 [DllImport("user32.dll",EntryPoint="SetWindowLongPtrW")]public static extern IntPtr SetWindowLongPtr(IntPtr h,int index,IntPtr value);
 [DllImport("dwmapi.dll")] public static extern int DwmFlush();
 [DllImport("dwmapi.dll")]static extern int DwmGetWindowAttribute(IntPtr h,int attr,out int value,int size);
 [DllImport("user32.dll")]static extern IntPtr WindowFromPoint(POINT p);
 [DllImport("user32.dll")]static extern IntPtr GetAncestor(IntPtr h,uint flags);
 [StructLayout(LayoutKind.Sequential)]struct POINT{public int X,Y;}
 public static IntPtr Visible(uint process){IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);if(p==process&&IsWindowVisible(h)){result=h;return false;}return true;},IntPtr.Zero);return result;}
 public static bool Composed(IntPtr h){DwmGetWindowAttribute(h,14,out int cloak,4);GetWindowRect(h,out RECT r);return cloak==0&&GetAncestor(WindowFromPoint(new POINT{X=(r.Left+r.Right)/2,Y=(r.Top+r.Bottom)/2}),2)==h;}
'@
$adapter=$adapter.Insert($adapter.LastIndexOf('}'),$extra);Add-Type -TypeDefinition $adapter
$dpi=[FrameVerifyWin]::SetThreadDpiAwarenessContext([IntPtr](-4));$previous=[FrameVerifyWin]::GetForegroundWindow();$owned=[Collections.Generic.List[Diagnostics.Process]]::new();$backgrounds=[Collections.Generic.List[Windows.Forms.Form]]::new();$result=[ordered]@{status='running';frames=@();limits=@('Composed native windows on the two actual monitors. Capture-excluded long-capture controls use their separate state/pixel acceptance.')}
$original=[Windows.Forms.Clipboard]::GetDataObject();$saved=[Windows.Forms.DataObject]::new();$disposable=[Collections.Generic.List[IDisposable]]::new()
if($original){foreach($format in $original.GetFormats($false)){$value=$original.GetData($format,$false);if($value-is[Drawing.Image]){$value=$value.Clone();$disposable.Add($value)}elseif($value-is[IO.Stream]){$copy=[IO.MemoryStream]::new();if($value.CanSeek){$value.Position=0};$value.CopyTo($copy);$copy.Position=0;$value=$copy;$disposable.Add($copy)}elseif($value-is[Array]){$value=$value.Clone()}elseif($null-ne$value-and$value-isnot[string]){throw 'Unsupported clipboard format; no test input sent'};if($null-ne$value){$saved.SetData($format,$false,$value)}}}
function Pump([int]$ms){$watch=[Diagnostics.Stopwatch]::StartNew();while($watch.ElapsedMilliseconds-lt$ms){[Windows.Forms.Application]::DoEvents();Start-Sleep -Milliseconds 25}}
function Wait([scriptblock]$condition){$watch=[Diagnostics.Stopwatch]::StartNew();while($watch.ElapsedMilliseconds-lt15000){if(&$condition){return};Pump 40};throw 'Native window did not become visible'}
try {
 $screens=[Windows.Forms.Screen]::AllScreens
 foreach($screen in $screens){$form=[Windows.Forms.Form]::new();$form.FormBorderStyle='None';$form.AutoScaleMode='None';$form.StartPosition='Manual';$form.Bounds=$screen.Bounds;$form.BackColor=[Drawing.Color]::White;[void][FrameVerifyWin]::SetWindowLongPtr($form.Handle,-20,[IntPtr]([FrameVerifyWin]::GetWindowLongPtr($form.Handle,-20).ToInt64()-bor0x08000080));$form.Show();[void][FrameVerifyWin]::SetWindowPos($form.Handle,[IntPtr](-1),$form.Left,$form.Top,$form.Width,$form.Height,0x50);[void][FrameVerifyWin]::SetWindowPos($form.Handle,[IntPtr](-1),0,0,0,0,0x53);$backgrounds.Add($form)}
 $fixture=[Drawing.Bitmap]::new(700,360);$graphics=[Drawing.Graphics]::FromImage($fixture);$graphics.Clear([Drawing.Color]::AliceBlue);$font=[Drawing.Font]::new('Segoe UI',25);$graphics.DrawString('Native window boundary',$font,[Drawing.Brushes]::Black,20,30);$font.Dispose();$graphics.Dispose()
 $programs=@(@{name='current';exe=[IO.Path]::GetFullPath($Executable)});if($BaselineExecutable){$programs=@(@{name='before';exe=[IO.Path]::GetFullPath($BaselineExecutable)})+$programs}
 foreach($program in $programs){foreach($scene in @('history','pin','settings')){for($i=0;$i-lt$screens.Count;$i++){
   $data=Join-Path $report ($program.name+'-'+$scene+'-'+$i);$images=Join-Path $data 'images';New-Item -ItemType Directory -Path $images -Force|Out-Null;$fixture.Save((Join-Path $images '1-1.png'));$fixture.Save((Join-Path $images '1-1-thumb.png'));@(@{id='1-1';created=[DateTimeOffset]::Now.ToUnixTimeSeconds();source='native frame fixture';width=700;height=360})|ConvertTo-Json -AsArray|Set-Content (Join-Path $images 'index.json')
   if($scene-eq'pin'){[Windows.Forms.Clipboard]::SetImage($fixture)}
   $process=Start-Process $program.exe -ArgumentList @('--action',$scene,'--data-dir',$data) -WindowStyle Hidden -PassThru;$owned.Add($process);Wait {$script:window=[FrameVerifyWin]::Visible($process.Id);$window-ne[IntPtr]0};$screen=$screens[$i]
   [void][FrameVerifyWin]::SetWindowPos($window,[IntPtr](-1),$screen.WorkingArea.Left+40,$screen.WorkingArea.Top+45,0,0,0x41);Pump 250;[void][FrameVerifyWin]::Focus($window,[IntPtr]0);Pump 180;[void][FrameVerifyWin]::DwmFlush()
   if(-not[FrameVerifyWin]::Composed($window)){throw "Refusing covered or cloaked $scene on monitor $i"};$bounds=[FrameVerifyWin+RECT]::new();[void][FrameVerifyWin]::GetWindowRect($window,[ref]$bounds);$bitmap=[Drawing.Bitmap]::new($bounds.Right-$bounds.Left+20,$bounds.Bottom-$bounds.Top+20);$graphics=[Drawing.Graphics]::FromImage($bitmap);$name=$program.name+'-'+$scene+'-monitor'+$i+'.png'
   try{$graphics.CopyFromScreen($bounds.Left-10,$bounds.Top-10,0,0,$bitmap.Size);$bitmap.Save((Join-Path $report $name))}finally{$graphics.Dispose();$bitmap.Dispose()}
   $result.frames+=@{name=$name;executable=$program.exe;sha256=(Get-FileHash $program.exe).Hash;version=[Diagnostics.FileVersionInfo]::GetVersionInfo($program.exe).ProductVersion;dpi=[FrameVerifyWin]::GetDpiForWindow($window);monitor=$screen.DeviceName;bounds=@($bounds.Left,$bounds.Top,$bounds.Right,$bounds.Bottom);scene=$scene;visible=$true;composed=$true}
   [void][FrameVerifyWin]::PostMessage($window,0x10,[IntPtr]0,[IntPtr]0);if(-not$process.WaitForExit(7000)){throw "Standalone $scene did not exit"};Write-Output "PASS: $($program.name) $scene monitor $i"
 }}}
 $fixture.Dispose();$result.status='passed'
}finally{
 foreach($process in $owned){if(-not$process.HasExited){$process.Kill($true);$process.WaitForExit()}};foreach($form in $backgrounds){$form.Close();$form.Dispose()};if($original){[Windows.Forms.Clipboard]::SetDataObject($saved,$true)}else{[Windows.Forms.Clipboard]::Clear()};foreach($value in $disposable){$value.Dispose()};if($previous-ne[IntPtr]0){[void][FrameVerifyWin]::Focus($previous,[IntPtr]0)};[void][FrameVerifyWin]::SetThreadDpiAwarenessContext($dpi);$result|ConvertTo-Json -Depth 6|Set-Content (Join-Path $report 'results.json');Write-Output "Evidence: $report"
}
