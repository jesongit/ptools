#Requires -Version 7.0
<#
.SYNOPSIS
Verify EasyLink icon rendering before/after real Ctrl+R on an interactive desktop.
.EXAMPLE
pwsh -NoProfile -File scripts/verify-icon-refresh.ps1
.EXAMPLE
pwsh -NoProfile -File scripts/verify-icon-refresh.ps1 -Daily
.NOTES
Default uses dist/ptools/ptools.exe with isolated artifacts data and stops only its owned PID.
-Daily attaches only to the existing run/ptools.exe and hides it in finally; never edits its settings.
Keep the desktop unlocked and avoid keyboard/mouse input during verification.
Screenshots are real CopyFromScreen pixels for visual icon inspection, not an automated icon fidelity assertion.
#>
[CmdletBinding()]
param([switch]$Daily, [ValidateRange(5000,120000)][int]$TimeoutMs=60000)
$ErrorActionPreference='Stop'
if (-not $IsWindows) { throw 'Requires an interactive Windows desktop' }
$projectRoot=Split-Path -Parent $PSScriptRoot
$Executable=Join-Path $projectRoot $(if ($Daily) { 'run/ptools.exe' } else { 'dist/ptools/ptools.exe' })
$Executable=(Resolve-Path -LiteralPath $Executable).Path
$report=Join-Path $projectRoot ('artifacts/icon-refresh-'+(Get-Date -Format 'yyyyMMdd-HHmmss')+'-'+[Guid]::NewGuid().ToString('N').Substring(0,8))
$dataRoot=if ($Daily) { Join-Path $projectRoot 'run/data' } else { Join-Path $report 'data' }
New-Item -ItemType Directory -Path $report -Force | Out-Null
$indexPath=Join-Path $dataRoot 'index.json'
$result=[ordered]@{
    status='running'; timestamp=(Get-Date).ToString('o'); daily=[bool]$Daily; executable=$Executable
    sha256=(Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash
    version=[Diagnostics.FileVersionInfo]::GetVersionInfo($Executable).ProductVersion
    data_dir=$dataRoot; checks=@(); screenshots=@(); cleanup=@()
    method='UIA ValuePattern search EasyLink; visible button and full unobscured window; real SendInput Ctrl+R with WebView focus; index.json LastWriteTimeUtc; CopyFromScreen'
    limitations=@('Screenshots require visual inspection to assess icon fidelity; no claim of pixel-perfect icon comparison.')
}
Add-Type -AssemblyName System.Drawing,UIAutomationClient,UIAutomationTypes
# Native adapter copied from verify-launcher-position.ps1, with Chord added.
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public static class IconRefreshWin {
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    public delegate bool MonitorProc(IntPtr h, IntPtr dc, ref RECT r, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct MONITORINFO { public int Size; public RECT Monitor, Work; public uint Flags; }
    [StructLayout(LayoutKind.Sequential)] public struct KEY { public ushort Vk, Scan; public uint Flags, Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Sequential)] public struct MOUSE { public int X,Y; public uint Data,Flags,Time; public UIntPtr Extra; }
    [StructLayout(LayoutKind.Explicit)] public struct UNION { [FieldOffset(0)] public KEY Key; [FieldOffset(0)] public MOUSE Mouse; }
    [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint Type; public UNION Data; }
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumDisplayMonitors(IntPtr dc, IntPtr clip, MonitorProc p, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int height, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr h);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint from, uint to, bool attach);
    [DllImport("user32.dll")] static extern IntPtr GetFocus();
    [DllImport("user32.dll")] static extern IntPtr SetFocus(IntPtr h);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, EnumProc callback, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", SetLastError=true)] static extern IntPtr SendRaw(IntPtr h, uint msg, IntPtr w, IntPtr l, uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool PostThreadMessage(uint thread, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr MonitorFromPoint(POINT point, uint flags);
    [DllImport("user32.dll")] public static extern bool GetMonitorInfo(IntPtr monitor, ref MONITORINFO info);
    [DllImport("dwmapi.dll")] public static extern int DwmFlush();
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int attribute, out int value, int size);
    public static IntPtr FindHost(uint pid) {
        IntPtr found=IntPtr.Zero;
        EnumWindows((h,l)=>{ uint actual; GetWindowThreadProcessId(h,out actual); var s=new StringBuilder(256); GetClassName(h,s,256);
            if(actual==pid && s.ToString().StartsWith("ptools.window.",StringComparison.Ordinal)) { found=h; return false; } return true;
        },IntPtr.Zero);
        return found;
    }
    public static void Send(IntPtr h, uint msg, long w=0, long l=0) {
        UIntPtr result;
        if(SendRaw(h,msg,new IntPtr(w),new IntPtr(l),2,2000,out result)==IntPtr.Zero)
            throw new Exception("Native message failed or timed out: 0x"+msg.ToString("X"));
    }
    public static MONITORINFO Monitor(int x, int y) {
        var info=new MONITORINFO { Size=Marshal.SizeOf<MONITORINFO>() };
        if(!GetMonitorInfo(MonitorFromPoint(new POINT { X=x,Y=y },2),ref info)) throw new Exception("GetMonitorInfo failed");
        return info;
    }
    public static MONITORINFO[] Monitors() {
        var all=new List<MONITORINFO>();
        EnumDisplayMonitors(IntPtr.Zero,IntPtr.Zero,(IntPtr h,IntPtr dc,ref RECT r,IntPtr l)=>{
            var info=new MONITORINFO { Size=Marshal.SizeOf<MONITORINFO>() };
            if(!GetMonitorInfo(h,ref info)) throw new Exception("GetMonitorInfo failed"); all.Add(info); return true;
        },IntPtr.Zero);
        return all.ToArray();
    }
    public static bool Composed(IntPtr h) {
        int cloaked; if(DwmGetWindowAttribute(h,14,out cloaked,4)!=0 || cloaked!=0 || !IsWindowVisible(h)) return false;
        RECT r; if(!GetWindowRect(h,out r)) return false;
        // Verify several interior points so an occluded WebView cannot pass as a screenshot.
        foreach(var p in new [] {
            new POINT {X=r.Left+20,Y=r.Top+20}, new POINT {X=(r.Left+r.Right)/2,Y=(r.Top+r.Bottom)/2},
            new POINT {X=r.Right-20,Y=r.Bottom-20}}) {
            if(GetAncestor(WindowFromPoint(p),2)!=h) return false;
        }
        return true;
    }
    public static bool FocusWebView(IntPtr window) {
        if(!IsWindow(window) || !IsWindowVisible(window)) return false;
        uint current=GetCurrentThreadId();
        uint foreground=GetWindowThreadProcessId(GetForegroundWindow(),out uint ignored);
        uint destination=GetWindowThreadProcessId(window,out ignored);
        bool a=current!=foreground && foreground!=0 && AttachThreadInput(current,foreground,true);
        bool b=current!=destination && destination!=foreground && AttachThreadInput(current,destination,true);
        uint rendererThread=0; bool c=false;
        try {
            BringWindowToTop(window); SetForegroundWindow(window);
            // Chromium's renderer child, rather than the Win32 owner, must receive
            // keyboard focus for real DOM Tab/Escape handlers to see SendInput.
            IntPtr renderer=IntPtr.Zero;
            EnumChildWindows(window,(h,l)=>{
                var cls=new StringBuilder(256); GetClassName(h,cls,cls.Capacity);
                if(IsWindowVisible(h) && cls.ToString()=="Chrome_RenderWidgetHostHWND") { renderer=h; return false; }
                return true;
            },IntPtr.Zero);
            if(renderer==IntPtr.Zero) return false;
            rendererThread=GetWindowThreadProcessId(renderer,out ignored);
            c=rendererThread!=current && rendererThread!=foreground && rendererThread!=destination && AttachThreadInput(current,rendererThread,true);
            IntPtr focused=GetFocus();
            // The native owner may retain a non-renderer child focus after UIA.
            // Explicitly focus the renderer so keyboard events reach the DOM.
            SetFocus(renderer);
            focused=GetFocus();
            return GetAncestor(GetForegroundWindow(),2)==window && focused!=IntPtr.Zero && focused!=window && GetAncestor(focused,2)==window;
        } finally {
            if(c) AttachThreadInput(current,rendererThread,false);
            if(b) AttachThreadInput(current,destination,false);
            if(a) AttachThreadInput(current,foreground,false);
        }
    }
    public static void FocusedKey(IntPtr window,ushort key) {
        if(GetAncestor(GetForegroundWindow(),2)!=window) throw new Exception("Target is not foreground; no key injected");
        Key(key);
    }
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
    public static void Click(int x,int y) {
        if(!SetCursorPos(x,y)) throw new Exception("Cannot position pointer");
        var input=new [] {
            new INPUT {Type=0,Data=new UNION {Mouse=new MOUSE {Flags=2}}},
            new INPUT {Type=0,Data=new UNION {Mouse=new MOUSE {Flags=4}}}
        };
        if(SendInput(2,input,Marshal.SizeOf<INPUT>())!=2) throw new Exception("Mouse input failed");
    }
    public static void Chord(IntPtr window, ushort modifier, ushort key) {
        foreach(int vk in new [] {0x10,0x11,0x12,0x5B,0x5C})
            if(GetAsyncKeyState(vk)<0) throw new Exception("Release physical modifiers before Ctrl+R");
        if(GetAncestor(GetForegroundWindow(),2)!=window) throw new Exception("Target is not foreground; no input sent");
        var inputs=new [] {
            new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=modifier}}},
            new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key}}},
            new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key,Flags=2}}},
            new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=modifier,Flags=2}}}
        };
        try {
            if(SendInput(4,inputs,Marshal.SizeOf<INPUT>())!=4) throw new Exception("Chord injection incomplete");
        } finally {
            var release=new [] {
                new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key,Flags=2}}},
                new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=modifier,Flags=2}}}
            };
            if(SendInput(2,release,Marshal.SizeOf<INPUT>())!=2) throw new Exception("Modifier release failed");
        }
    }
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern uint PrivateExtractIconsW(string file,int index,int cx,int cy,IntPtr[] icons,uint[] ids,uint count,uint flags);
    [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr icon);
    public static IntPtr ExtractExpectedIcon(string file) {
        var icons=new IntPtr[1]; var ids=new uint[1];
        uint count=PrivateExtractIconsW(file,0,64,64,icons,ids,1,0);
        if(count!=1 || icons[0]==IntPtr.Zero) throw new Exception("Cannot extract EasyLink icon");
        return icons[0];
    }
    public static void Key(ushort key) {
        foreach(int modifier in new [] {0x10,0x11,0x12,0x5B,0x5C})
            if(GetAsyncKeyState(modifier)<0) throw new Exception("Release keyboard modifiers before verification");
        var input=new [] {new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key}}},new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key,Flags=2}}}};
        if(SendInput(2,input,Marshal.SizeOf<INPUT>())!=2) throw new Exception("Keyboard input injection failed");
    }
}
'@
$gui=$null; $owned=$false; $hostWindow=[IntPtr]::Zero
$originalForeground=[IconRefreshWin]::GetForegroundWindow()
$previousDpi=[IconRefreshWin]::SetThreadDpiAwarenessContext([IntPtr](-4))
function Check([bool]$Ok,[string]$Name,[object]$Evidence=$null) {
    $result.checks+=@{name=$Name; passed=$Ok; evidence=$Evidence}
    if (-not $Ok) { throw "FAILED: $Name" }
    Write-Host "PASS: $Name"
}
function Wait-For([scriptblock]$Condition,[string]$Name) {
    $watch=[Diagnostics.Stopwatch]::StartNew()
    while ($watch.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($gui -and $gui.HasExited) { throw "Target exited while waiting for $Name" }
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 100
    }
    throw "Timeout: $Name"
}
function Bounds {
    $r=[IconRefreshWin+RECT]::new()
    if (-not [IconRefreshWin]::GetWindowRect($hostWindow,[ref]$r)) { throw 'GetWindowRect failed' }
    [pscustomobject]@{x=$r.Left; y=$r.Top; width=($r.Right-$r.Left); height=($r.Bottom-$r.Top)}
}
function Find-Search {
    $root=[System.Windows.Automation.AutomationElement]::FromHandle($hostWindow)
    $condition=[System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'search-input'),
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit))
    $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$condition)
}
function Search-EasyLink {
    Wait-For {
        $script:search=Find-Search
        $null -ne $search -and $search.Current.IsEnabled -and -not $search.Current.IsOffscreen
    } 'visible WebView search-input'
    $pattern=$null
    if (-not $search.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$pattern)) { throw 'Search has no ValuePattern' }
    ([System.Windows.Automation.ValuePattern]$pattern).SetValue('EasyLink')
    $search.SetFocus()
    $searchRect=$search.Current.BoundingRectangle
    [IconRefreshWin]::Click([int]($searchRect.X+$searchRect.Width/2),[int]($searchRect.Y+$searchRect.Height/2))
    Start-Sleep -Milliseconds 200
    Wait-For { @(Find-EasyLinkButtons).Count -gt 0 } 'visible EasyLink result button'
}
function Find-EasyLinkButtons {
    # Always refresh the UIA tree; asynchronous refresh replaces the result nodes.
    $root=[System.Windows.Automation.AutomationElement]::FromHandle($hostWindow)
    $condition=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button)
    foreach ($button in $root.FindAll([System.Windows.Automation.TreeScope]::Descendants,$condition)) {
        $c=$button.Current
        if ($c.Name -like '*EasyLink*' -and $c.IsEnabled -and -not $c.IsOffscreen -and $c.BoundingRectangle.Width -gt 0 -and $c.BoundingRectangle.Height -gt 0) { $button }
    }
}
function Capture-Launcher([string]$Name) {
    [void][IconRefreshWin]::BringWindowToTop($hostWindow)
    [void][IconRefreshWin]::SetForegroundWindow($hostWindow)
    Start-Sleep -Milliseconds 400
    [void][IconRefreshWin]::DwmFlush()
    Check ([IconRefreshWin]::Composed($hostWindow)) "$Name window visible and unobscured"
    $r=Bounds
    $work=[IconRefreshWin]::Monitor($r.x,$r.y).Work
    Check ($r.width -gt 0 -and $r.height -gt 0 -and $r.x -ge $work.Left -and $r.y -ge $work.Top -and $r.x+$r.width -le $work.Right -and $r.y+$r.height -le $work.Bottom) "$Name full window inside display work area" $r
    $buttons=@(Find-EasyLinkButtons)
    Check ($buttons.Count -gt 0) "$Name visible EasyLink button exists"
    $buttonEvidence=@(foreach ($button in $buttons) {
        $c=$button.Current; $b=$c.BoundingRectangle
        Check ($b.Left -ge $r.x -and $b.Top -ge $r.y -and $b.Right -le $r.x+$r.width -and $b.Bottom -le $r.y+$r.height) "$Name EasyLink button fully inside window"
        @{name=$c.Name; x=$b.X; y=$b.Y; width=$b.Width; height=$b.Height}
    })
    $bitmap=[Drawing.Bitmap]::new($r.width,$r.height)
    $graphics=[Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($r.x,$r.y,0,0,$bitmap.Size)
        $bitmap.Save((Join-Path $report $Name),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
    $result.screenshots+=@{file=$Name; bounds=$r; buttons=$buttonEvidence; visible=$true; composed=$true; dpi=[IconRefreshWin]::GetDpiForWindow($hostWindow)}
}
function Stable-Index {
    Wait-For { Test-Path -LiteralPath $indexPath -PathType Leaf } 'index.json exists'
    $state=[pscustomobject]@{last=(Get-Item -LiteralPath $indexPath).LastWriteTimeUtc; quiet=[Diagnostics.Stopwatch]::StartNew()}
    Wait-For {
        $now=(Get-Item -LiteralPath $indexPath).LastWriteTimeUtc
        if ($now -ne $state.last) { $state.last=$now; $state.quiet.Restart() }
        $state.quiet.ElapsedMilliseconds -ge 2000
    } 'index.json write settles'
    (Get-Item -LiteralPath $indexPath).LastWriteTimeUtc
}
try {
    Check ($previousDpi -ne [IntPtr]::Zero) 'Physical pixel DPI awareness enabled'
    $expectedSource='D:\Program Files\easylink\easylink.exe'
    $iconHandle=[IconRefreshWin]::ExtractExpectedIcon($expectedSource)
    $icon=$null; $iconBitmap=$null
    try {
        $icon=[Drawing.Icon]::FromHandle($iconHandle)
        $iconBitmap=$icon.ToBitmap()
        $iconBitmap.Save((Join-Path $report 'expected-icon.png'),[Drawing.Imaging.ImageFormat]::Png)
    } finally {
        if ($iconBitmap) { $iconBitmap.Dispose() }
        if ($icon) { $icon.Dispose() }
        [void][IconRefreshWin]::DestroyIcon($iconHandle)
    }
    $result.expected_icon=@{file='expected-icon.png'; source=$expectedSource; size='64x64'; method='PrivateExtractIconsW'}
    $result.visual_review='Pending main agent read_image comparison of expected-icon.png and before/after screenshots. Automation verifies Ctrl+R refresh chain and visible result only.'
    if ($Daily) {
        $running=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'" | Where-Object { $_.ExecutablePath -eq $Executable })
        Check ($running.Count -eq 1) 'Exactly one daily instance at run/ptools.exe'
        $gui=Get-Process -Id $running[0].ProcessId
    } else {
        New-Item -ItemType Directory -Path $dataRoot -Force | Out-Null
        @{hotkey=''; command_hotkey=''; auto_update_check=$false; disabled_plugins=@('capture','uninstaller'); plugin_hotkeys=@{}; usage=@{}} |
            ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $dataRoot 'settings.json') -Encoding utf8NoBOM
        $gui=Start-Process -FilePath $Executable -WorkingDirectory (Split-Path -Parent $Executable) -ArgumentList @('--hidden','--data-dir',('"'+$dataRoot+'"')) -WindowStyle Hidden -PassThru
        $owned=$true
    }
    $result.pid=$gui.Id
    Wait-For { $script:hostWindow=[IconRefreshWin]::FindHost([uint32]$gui.Id); $hostWindow -ne [IntPtr]::Zero } 'target launcher host'
    [uint32]$actualPid=0
    [void][IconRefreshWin]::GetWindowThreadProcessId($hostWindow,[ref]$actualPid)
    Check ($actualPid -eq $gui.Id) 'Host belongs to target PID' $actualPid
    [IconRefreshWin]::Send($hostWindow,0x8001)
    Wait-For { [IconRefreshWin]::IsWindowVisible($hostWindow) } 'launcher shown'
    $null=Stable-Index
    Search-EasyLink
    $searchBounds=Bounds
    # UIA SetFocus plus the real search-box click above establish WebView focus.
    # Avoid overriding the WebView controller focus with raw native SetFocus here.
    [IconRefreshWin]::FocusedKey($hostWindow,9)
    Wait-For { (Bounds).height -ne $searchBounds.height } 'real Tab reaches DOM and opens preferences'
    Check $true 'Real SendInput Tab reaches WebView DOM'
    [IconRefreshWin]::FocusedKey($hostWindow,27)
    Wait-For { (Bounds).height -eq $searchBounds.height } 'real Escape returns to search'
    Search-EasyLink
    Capture-Launcher '01-before-refresh.png'
    $before=Stable-Index
    $result.index_before_utc=$before.ToString('o')
    Search-EasyLink
    [IconRefreshWin]::Chord($hostWindow,0x11,0x52)
    $result.input_sent_utc=[DateTime]::UtcNow.ToString('o')
    Wait-For { (Get-Item -LiteralPath $indexPath).LastWriteTimeUtc -gt $before } 'real Ctrl+R advances index.json LastWriteTimeUtc'
    $after=Stable-Index
    $result.index_after_utc=$after.ToString('o')
    Check ($after -gt $before) 'Index timestamp advanced after real Ctrl+R' @{before=$before.ToString('o'); after=$after.ToString('o')}
    Search-EasyLink
    Capture-Launcher '02-after-refresh.png'
    $result.status='passed'
} catch {
    $result.status='failed'; $result.failure=$_.Exception.Message
    try {
        if ($hostWindow -ne [IntPtr]::Zero -and [IconRefreshWin]::Composed($hostWindow)) {
            $r=Bounds; $result.failure_bounds=$r
            $bitmap=[Drawing.Bitmap]::new($r.width,$r.height); $graphics=[Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.CopyFromScreen($r.x,$r.y,0,0,$bitmap.Size)
                $bitmap.Save((Join-Path $report 'failure.png'),[Drawing.Imaging.ImageFormat]::Png)
            } finally { $graphics.Dispose(); $bitmap.Dispose() }
        }
    } catch { $result.failure_capture=$_.Exception.Message }
    throw
} finally {
    if ($Daily -and $hostWindow -ne [IntPtr]::Zero -and [IconRefreshWin]::IsWindow($hostWindow)) {
        try {
            [IconRefreshWin]::Send($hostWindow,0x0010)
            Wait-For { -not [IconRefreshWin]::IsWindowVisible($hostWindow) } 'daily launcher hidden after verification'
            $result.cleanup+=@{pid=$gui.Id; hidden=$true; stopped=$false}
        } catch { $result.status='failed'; $result.cleanup+=@{error=$_.Exception.Message}; Write-Warning $_ }
    }
    if ($owned -and $gui) {
        try {
            if (-not $gui.HasExited) { $gui.Kill($true); if (-not $gui.WaitForExit(5000)) { throw 'Owned PID cleanup timed out' } }
            $result.cleanup+=@{pid=$gui.Id; exited=$gui.HasExited; method='owned PID only'}
        } catch { $result.status='failed'; $result.cleanup+=@{error=$_.Exception.Message}; Write-Warning $_ }
    }
    if ($originalForeground -ne [IntPtr]::Zero -and [IconRefreshWin]::IsWindow($originalForeground)) { [void][IconRefreshWin]::SetForegroundWindow($originalForeground) }
    if ($previousDpi -ne [IntPtr]::Zero) { [void][IconRefreshWin]::SetThreadDpiAwarenessContext($previousDpi) }
    $result | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $report 'results.json') -Encoding utf8NoBOM
    Write-Host "Evidence: $report"
}
if ($result.status -eq 'failed') { throw 'Icon refresh verification failed; inspect results.json' }
