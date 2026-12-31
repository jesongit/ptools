#Requires -Version 7
# Scope all window checks to this test's process. No global hotkey injection.
param(
  [string]$Exe='target/release/ptools.exe',
  [switch]$MissingCapture,
  [Parameter(Mandatory)][string]$OfflinePlugins,
  [Parameter(Mandatory)][string]$Catalog
)
$ErrorActionPreference='Stop'
$dir=Join-Path (Split-Path -Parent $PSScriptRoot) ('artifacts/center-'+(Get-Date -Format 'yyyyMMdd-HHmmssfff'))
$data=Join-Path $dir data
New-Item -ItemType Directory -Path $data | Out-Null
$hostExe=Join-Path $dir 'ptools.exe'
Copy-Item -LiteralPath $Exe -Destination $hostExe
if($MissingCapture){
    New-Item -ItemType Directory -Path "$dir/plugins" | Out-Null
    Copy-Item -LiteralPath "$OfflinePlugins/applications" -Recurse -Destination "$dir/plugins/applications"
    Set-Content -LiteralPath "$data/removed-bundled-capture" -Value '1'
}else{
    Copy-Item -LiteralPath $OfflinePlugins -Recurse -Destination (Join-Path $dir plugins)
}
$packages=[ordered]@{}
foreach($item in (Get-Content -LiteralPath $Catalog -Raw | ConvertFrom-Json).plugins){$packages[$item.id]=$item}
@{packages=$packages;incompatible=@()} | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath "$data/plugin-catalog-v1.json" -Encoding utf8NoBOM
@{hotkey='Ctrl+Alt+Shift+F10';auto_update_check=$false;disabled_plugins=@('capture');launcher_position=@{x=120;y=130}} | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath "$data/settings.json" -Encoding utf8NoBOM
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public class CenterProbe {
 public delegate bool Find(IntPtr h,IntPtr l);
 [DllImport("user32.dll")]static extern bool EnumWindows(Find f, IntPtr p);
 [DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out int p);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,System.Text.StringBuilder name,int n);
 [DllImport("user32.dll")]public static extern bool SetWindowPos(IntPtr h,IntPtr order,int x,int y,int w,int height,uint flags);
 public static IntPtr Host(int pid){
   IntPtr found=IntPtr.Zero;
   EnumWindows((h,l)=>{int p;GetWindowThreadProcessId(h,out p);if(p!=pid)return true;
     var name=new System.Text.StringBuilder(256); GetClassName(h,name,256);
     if(!name.ToString().StartsWith("ptools.window."))return true; found=h;return false;},IntPtr.Zero);
   return found;
 }
 [StructLayout(LayoutKind.Sequential)] public struct Rect{public int l,t,r,b;}
 [DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h, out Rect rc);
 [DllImport("user32.dll")]public static extern bool IsWindowVisible(IntPtr h);
 [DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
 [DllImport("user32.dll")]public static extern uint GetDpiForWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr ctx);
 [DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);
 [DllImport("user32.dll")]public static extern IntPtr WindowFromPoint(long xy);
 [DllImport("user32.dll")]public static extern IntPtr GetAncestor(IntPtr hwnd,uint flags);
 [DllImport("user32.dll")]public static extern bool ScreenToClient(IntPtr h,ref long xy);
 [DllImport("user32.dll")]public static extern bool PostMessage(IntPtr h,int msg,int w,int l);
 public static void ArrowDown(IntPtr h) {
    Rect rc; GetWindowRect(h,out rc);
    var child=WindowFromPoint(((long)(rc.t+25)<<32)|(uint)(rc.l+300));
    if(GetAncestor(child,2)!=h) throw new Exception("Input is occluded");
    PostMessage(child,256,40,0x01500001);
    PostMessage(child,257,40,unchecked((int)0xc1500001));
 }
 public static void Click(IntPtr h,int x,int y) {
    Rect rc; GetWindowRect(h,out rc);
    var xy=((long)(rc.t+y)<<32)|(uint)(rc.l+x);
    var child=WindowFromPoint(xy);
    if(GetAncestor(child,2)!=h) throw new Exception("Plugin center is occluded");
    ScreenToClient(child,ref xy);
    int l=(int)((xy>>32)<<16)|((int)xy&65535);
    PostMessage(child,512,0,l);PostMessage(child,513,1,l);PostMessage(child,514,0,l);
 }
}
'@
function Save-CenterFrame([string]$Name) {
    if(![CenterProbe]::IsWindowVisible($window)){
        [void][CenterProbe]::SetWindowPos($window,[intptr](-1),0,0,0,0,0x53)
        Start-Sleep -Milliseconds 160
    }
    if(![CenterProbe]::IsWindowVisible($window)){throw 'Test window not visible'}
    $r=[CenterProbe+Rect]::new()
    [void][CenterProbe]::GetWindowRect($window,[ref]$r)
    $w=$r.r-$r.l;$h=$r.b-$r.t
    if($w -lt 770 -or $h -lt 500){throw "Unexpected client bounds $w x $h"}
    $bitmap=[Drawing.Bitmap]::new($w,$h)
    $graphics=[Drawing.Graphics]::FromImage($bitmap)
    try {
        $paintDeadline=[datetime]::UtcNow.AddMilliseconds(1200)
        do{
            $dc=$graphics.GetHdc()
            try{$ok=[CenterProbe]::PrintWindow($window,$dc,2)}finally{$graphics.ReleaseHdc($dc)}
            if(!$ok){throw 'Window capture failed'}
            $ink=0
            for($y=10;$y -lt $h;$y+=8){
                for($x=10;$x -lt $w;$x+=8){
                    $color=$bitmap.GetPixel($x,$y)
                    if($color.B -gt $color.R+50){$ink++}
                }
            }
            if($ink -gt 25){break}
            Start-Sleep -Milliseconds 125
        }while([datetime]::UtcNow -lt $paintDeadline)
        if($ink -le 25){throw 'WebView has not painted the plugin center'}
        $bitmap.Save((Join-Path $dir "$Name.png"),[Drawing.Imaging.ImageFormat]::Png)
    }finally{$graphics.Dispose();$bitmap.Dispose()}
}
$ctx=[CenterProbe]::SetThreadDpiAwarenessContext([intptr](-4))
$proc=Start-Process -FilePath $hostExe -ArgumentList @('--plugin-center','--smoke-ui','--data-dir',('"'+$data+'"')) -PassThru -WindowStyle Hidden
Write-Output $dir
try{
    $limit=[datetime]::UtcNow.AddSeconds(12)
    do{Start-Sleep -Milliseconds 120;$proc.Refresh();$window=[CenterProbe]::Host($proc.Id)}while($window -eq [IntPtr]::Zero -and !$proc.HasExited -and [datetime]::UtcNow -lt $limit)
    if($window -eq [IntPtr]::Zero){throw 'No visible isolated plugin center'}
    [void][CenterProbe]::SetForegroundWindow($window)
    Start-Sleep -Milliseconds 1550
    Save-CenterFrame 'installed'
    $scale=[CenterProbe]::GetDpiForWindow($window)/96.0
    [CenterProbe]::Click($window,[int](331*$scale),[int](94*$scale))
    Start-Sleep -Milliseconds 500
    Save-CenterFrame 'discover'
    if((Get-FileHash "$dir/installed.png").Hash -eq (Get-FileHash "$dir/discover.png").Hash){throw 'Discovery view did not change'}
    if($MissingCapture){
        [CenterProbe]::ArrowDown($window)
        Start-Sleep -Milliseconds 320
        Save-CenterFrame 'keyboard'
        [CenterProbe]::Click($window,[int](623*$scale),[int](94*$scale))
        Start-Sleep -Milliseconds 400
        Save-CenterFrame 'filtered'
        if((Get-FileHash "$dir/keyboard.png").Hash -eq (Get-FileHash "$dir/filtered.png").Hash){throw 'Missing filter did not change the list'}
        if(Test-Path -LiteralPath "$data/plugins/capture"){throw 'Uninstalled capture was restored'}
        return
    }
    [CenterProbe]::Click($window,[int](718*$scale),[int](157*$scale))
    Start-Sleep -Milliseconds 360
    [CenterProbe]::Click($window,[int](228*$scale),[int](255*$scale))
    Start-Sleep -Milliseconds 420
    Save-CenterFrame 'interaction'
    if('applications' -notin (Get-Content -LiteralPath "$data/settings.json" -Raw | ConvertFrom-Json).manual_plugin_updates){throw 'Automatic update preference was not saved'}
    [CenterProbe]::Click($window,[int](636*$scale),[int](403*$scale))
    Start-Sleep -Milliseconds 400
    Save-CenterFrame 'hotkeys'
}finally{
    if(!$proc.WaitForExit(7500) -and $proc.Path -eq $hostExe){$proc.Kill();$proc.WaitForExit()}
    [void][CenterProbe]::SetThreadDpiAwarenessContext($ctx)
}
