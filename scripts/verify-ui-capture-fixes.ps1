#Requires -Version 7.0
param([string]$PackageRoot='', [switch]$Daily, [switch]$ObserveOnly)
$ErrorActionPreference='Stop'
$projectRoot=Split-Path -Parent $PSScriptRoot
if(-not $PackageRoot){$PackageRoot=Join-Path $projectRoot 'dist/ptools'}
$report=Join-Path $projectRoot ('artifacts/ui-capture-fixes-'+(Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $report | Out-Null
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
$source=Get-Content (Join-Path $PSScriptRoot 'verify-quick-input.ps1') -Raw
$start=$source.IndexOf("Add-Type -TypeDefinition @'")+"Add-Type -TypeDefinition @'".Length
$end=$source.IndexOf("`n'@",$start)
$adapter=$source.Substring($start,$end-$start).Replace('QuickInputWin','VisualFixWin')
$extra=@'
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder name,int max);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll",EntryPoint="SetWindowLongPtrW")] public static extern IntPtr SetWindowLongPtr(IntPtr h,int n,IntPtr value);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h,IntPtr after,int x,int y,int w,int height,uint flags);
  public static IntPtr FindClass(uint pid,string prefix) {IntPtr result=IntPtr.Zero;EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(256);GetClassName(h,s,256);if(p==pid&&s.ToString().StartsWith(prefix)){result=h;return false;}return true;},IntPtr.Zero);return result;}
'@
$adapter=$adapter.Insert($adapter.LastIndexOf('}'),$extra);Add-Type -TypeDefinition $adapter
$oldDpi=[VisualFixWin]::SetThreadDpiAwarenessContext([IntPtr](-4))
$previous=[VisualFixWin]::GetForegroundWindow()
$owned=[Collections.Generic.List[Diagnostics.Process]]::new()
$result=[ordered]@{status='running';daily=$Daily.IsPresent;checks=@();frames=@();limits=@('Real composed desktop pixels on current monitors; Unicode messages do not exercise Pinyin candidate composition','Existing daily history is not modified; history visual fixtures always use separate data')}
function Check([bool]$ok,[string]$name,$evidence=$null){$result.checks+=@{name=$name;passed=$ok;evidence=$evidence};if(-not $ok-and-not$ObserveOnly){throw "FAILED: $name"};Write-Output "CHECK: $name ($ok)"}
function Wait([scriptblock]$condition,[string]$name){$watch=[Diagnostics.Stopwatch]::StartNew();while($watch.ElapsedMilliseconds-lt10000){[Windows.Forms.Application]::DoEvents();if(&$condition){return};Start-Sleep -Milliseconds 50};throw "Timeout: $name"}
function Bounds([IntPtr]$window){$r=[VisualFixWin+RECT]::new();[void][VisualFixWin]::GetWindowRect($window,[ref]$r);return $r}
function Shot([IntPtr]$window,[string]$name){
    if(-not [VisualFixWin]::IsWindowVisible($window)){throw 'Refusing to capture a hidden window'}
    [Windows.Forms.Application]::DoEvents();Start-Sleep -Milliseconds 120
    $r=Bounds $window;$b=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top);$g=[Drawing.Graphics]::FromImage($b)
    try{$g.CopyFromScreen($r.Left,$r.Top,0,0,$b.Size);$b.Save((Join-Path $report $name));$result.frames+=$name}finally{$g.Dispose();$b.Dispose()}
}
function Ink([string]$file,[IntPtr]$window,[IntPtr]$edit){
    $r=Bounds $window;$e=Bounds $edit;$b=[Drawing.Bitmap]::new((Join-Path $report $file));$count=0
    try{for($y=[Math]::Max(0,$e.Top-$r.Top);$y-lt[Math]::Min($b.Height,$e.Bottom-$r.Top);$y++){for($x=[Math]::Max(0,$e.Left-$r.Left);$x-lt[Math]::Min($b.Width,$e.Right-$r.Left);$x++){$p=$b.GetPixel($x,$y);if($p.R-lt110-and$p.G-lt110-and$p.B-lt110){$count++}}}}finally{$b.Dispose()};return $count
}
$background=[Windows.Forms.Form]::new();$background.FormBorderStyle='None';$background.StartPosition='Manual';$background.Bounds=[Windows.Forms.Screen]::PrimaryScreen.Bounds;$background.BackColor=[Drawing.Color]::White;[void][VisualFixWin]::SetWindowLongPtr($background.Handle,-20,[IntPtr]([VisualFixWin]::GetWindowLongPtr($background.Handle,-20).ToInt64()-bor0x08000080));$background.Show();[Windows.Forms.Application]::DoEvents()
# This script may be launched with a hidden STARTUPINFO. Explicitly show the
# backdrop before putting the native target above it; do not trust Form.Visible.
[void][VisualFixWin]::SetWindowPos($background.Handle,[IntPtr](-1),0,0,0,0,0x53)
[Windows.Forms.Application]::DoEvents()
try{
    if($Daily){$exe=Join-Path $projectRoot 'run/ptools.exe';$running=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'"|Where-Object ExecutablePath -eq $exe);Check ($running.Count-eq1) 'Exactly one daily host';$processId=$running[0].ProcessId}
    else{$exe=Join-Path $PackageRoot 'ptools.exe';$data=Join-Path $report 'host-data';New-Item -ItemType Directory -Path $data|Out-Null;@{hotkey='Ctrl+Alt+Shift+Space';auto_update_check=$false;disabled_plugins=@('capture')}|ConvertTo-Json|Set-Content (Join-Path $data 'settings.json');$p=Start-Process $exe -ArgumentList @('--data-dir',$data,'--show') -WindowStyle Hidden -PassThru;$owned.Add($p);$processId=$p.Id}
    Wait {$script:hostWindow=[VisualFixWin]::FindHost($processId);$hostWindow-ne[IntPtr]0} 'native launcher'
    $edit=[VisualFixWin]::GetDlgItem($hostWindow,201)
    [void][VisualFixWin]::Send($hostWindow,0x8001);[void][VisualFixWin]::SetWindowPos($hostWindow,[IntPtr](-1),300,250,0,0,0x41)
    [VisualFixWin]::SetText($edit,'');Wait {[VisualFixWin]::IsWindowVisible($hostWindow)} 'visible launcher'
    Shot $hostWindow 'search-placeholder.png';$hint=Ink 'search-placeholder.png' $hostWindow $edit
    Check ($hint-gt50) 'Placeholder is visibly painted on white background' @{dark_pixels=$hint}
    foreach($text in @('ptools','设备管理器','ptools 0123456789 中文','设备管理器')){
        [VisualFixWin]::SetText($edit,'');foreach($character in $text.ToCharArray()){[void][VisualFixWin]::Send($edit,0x102,[int]$character)}
        $name='search-input-'+$result.frames.Count+'.png';Shot $hostWindow $name;$ink=Ink $name $hostWindow $edit
        Check ($ink-gt50-and[VisualFixWin]::Text($edit)-eq$text) 'Native typed text remains visibly painted' @{text=$text;dark_pixels=$ink}
    }
    if(-not$ObserveOnly){
        $title='ptools-verify-input-'+[guid]::NewGuid().ToString('N')
        [VisualFixWin]::SetText($hostWindow,$title);[VisualFixWin]::SetText($edit,'设备管理器')
        $recorder=Start-Process ffmpeg -ArgumentList @('-hide_banner','-loglevel','error','-y','-f','gdigrab','-framerate','60','-i',("title=$title"),'-t','3','-vf','pad=ceil(iw/2)*2:ceil(ih/2)*2','-c:v','libx264','-preset','ultrafast','-pix_fmt','yuv420p',(Join-Path $report 'input.mp4')) -WindowStyle Hidden -RedirectStandardError (Join-Path $report 'input-recorder.log') -PassThru
        $owned.Add($recorder);Start-Sleep -Milliseconds 350
        for($i=0;$i-lt35;$i++){[VisualFixWin]::SetText($edit,("设备管理器 $i"));Start-Sleep -Milliseconds 35}
        Check ($recorder.WaitForExit(6000)-and$recorder.ExitCode-eq0) 'Actual native input recording completes'
        $r=Bounds $hostWindow;$e=Bounds $edit
        $result.dynamic_input=@{recording='input.mp4';roi=@(($e.Left-$r.Left+3),($e.Top-$r.Top),([Math]::Min(130,$e.Right-$e.Left-3)),($e.Bottom-$e.Top));note='Fixed Chinese prefix during 35 native edit updates; inspect decoded frames separately'}
        [VisualFixWin]::SetText($hostWindow,'ptools')
    }
    $result.dpi=[VisualFixWin]::GetDpiForWindow($hostWindow)
    [void][VisualFixWin]::PostMessage($hostWindow,0x10,[IntPtr]0,[IntPtr]0)
    $capture=if($Daily){Join-Path $projectRoot 'run/data/plugins/capture/ptools-capture.exe'}else{Join-Path $PackageRoot 'plugins/capture/ptools-capture.exe'}
    $result.capture_executable=$capture;$result.capture_sha256=(Get-FileHash $capture).Hash
    $fixtures=Join-Path $report 'history-data/images';New-Item -ItemType Directory -Path $fixtures -Force|Out-Null
    $b=[Drawing.Bitmap]::new(800,400);$g=[Drawing.Graphics]::FromImage($b);$g.Clear([Drawing.Color]::White);$f=[Drawing.Font]::new('Segoe UI',30);$g.DrawString('PTOOLS 0.2.7 VERIFY',$f,[Drawing.Brushes]::Black,35,45);$b.Save((Join-Path $fixtures '1-1.png'));$b.Save((Join-Path $fixtures '1-1-thumb.png'));$g.Dispose();$f.Dispose();$b.Dispose()
    @(@{id='1-1';created=[DateTimeOffset]::Now.ToUnixTimeSeconds();source='isolated visual fixture';width=800;height=400})|ConvertTo-Json -AsArray|Set-Content (Join-Path $fixtures 'index.json')
    $p=Start-Process $capture -ArgumentList @('--action','history','--data-dir',(Split-Path $fixtures)) -WindowStyle Hidden -PassThru;$owned.Add($p)
    Wait {$script:history=[VisualFixWin]::FindClass($p.Id,'ptools.capture.view');$history-ne[IntPtr]0} 'native history'
    Wait {[VisualFixWin]::IsWindowVisible($history)} 'visible history'
    [void][VisualFixWin]::SetWindowPos($history,[IntPtr](-1),250,200,0,0,0x41)
    Shot $history 'history-white-background.png'
    $b=[Drawing.Bitmap]::new((Join-Path $report 'history-white-background.png'));try{$edge=$b.GetPixel([int]($b.Width/2),0);$interior=$b.GetPixel([int]($b.Width/2),4)}finally{$b.Dispose()}
    Check ($edge.R-lt210-and$edge.G-lt215-and$edge.B-lt220) 'History has a visible gray outer edge against white' @{edge=@($edge.R,$edge.G,$edge.B);inside=@($interior.R,$interior.G,$interior.B)}
    $filter=[VisualFixWin]::GetDlgItem($history,701);[VisualFixWin]::SetText($filter,'0.2.7');Shot $history 'history-filter.png'
    [VisualFixWin]::SetText($filter,'');[void][VisualFixWin]::Send([VisualFixWin]::GetDlgItem($history,709),0xf5);Check ($p.WaitForExit(5000)) 'History mouse close releases the process'
    $result.status=if($ObserveOnly){'baseline-observed'}else{'passed'};$result.executable=$exe;$result.version=[Diagnostics.FileVersionInfo]::GetVersionInfo($exe).ProductVersion;$result.sha256=(Get-FileHash $exe).Hash
}finally{
    if($hostWindow-ne[IntPtr]0-and[VisualFixWin]::IsWindow($hostWindow)){[VisualFixWin]::SetText($hostWindow,'ptools')}
    foreach($p in $owned){if(-not$p.HasExited){$p.Kill($true);$p.WaitForExit()}}
    $background.Close();$background.Dispose();if($previous-ne[IntPtr]0){[void][VisualFixWin]::Focus($previous,[IntPtr]0)}
    [void][VisualFixWin]::SetThreadDpiAwarenessContext($oldDpi)
    $result|ConvertTo-Json -Depth 8|Set-Content (Join-Path $report 'results.json');Write-Output "Evidence: $report"
}
