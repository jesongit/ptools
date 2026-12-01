#Requires -Version 7.0
<#
.SYNOPSIS
Verify launcher position persistence against a final Windows package on a real desktop.
.EXAMPLE
pwsh -NoProfile -File .\scripts\verify-launcher-position.ps1
.EXAMPLE
pwsh -NoProfile -File .\scripts\verify-launcher-position.ps1 -Executable D:\packages\ptools\ptools.exe
.NOTES
Does not build, install, update, or use run/data. Run in an unlocked interactive
Windows desktop, with no keys held; avoid keyboard/mouse input during verification.
Evidence and isolated data are retained under artifacts/launcher-position-*.
Movement uses SetWindowPos followed by WM_EXITSIZEMOVE, not a simulated mouse drag.
#>
[CmdletBinding()]
param(
    [string]$Executable = '',
    [ValidateRange(3000,60000)][int]$TimeoutMs = 15000
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (-not $IsWindows) { throw 'This verification requires an interactive Windows desktop.' }
if (-not $Executable) { $Executable = Join-Path $projectRoot 'dist/ptools/ptools.exe' }
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$dailyRoot = [IO.Path]::GetFullPath((Join-Path $projectRoot 'run')).TrimEnd('\')
if ($Executable.StartsWith($dailyRoot + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Use the final package in dist/ptools (or another package directory), not run/.'
}
if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) { throw 'Executable must be a regular file.' }
$report = Join-Path $projectRoot ('artifacts/launcher-position-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0,8))
$dataRoot = Join-Path $report 'data'
New-Item -ItemType Directory -Path $dataRoot -Force | Out-Null
$settingsPath = Join-Path $dataRoot 'settings.json'
$result = [ordered]@{
    status='running'; timestamp=(Get-Date).ToString('o'); executable=$Executable
    sha256=(Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash
    version=[Diagnostics.FileVersionInfo]::GetVersionInfo($Executable).ProductVersion
    data_dir=$dataRoot; checks=@(); screenshots=@(); processes=@(); cleanup=@(); skipped=@()
    method='Physical desktop pixels; SetWindowPos + WM_EXITSIZEMOVE; WM_SHOW/WM_CLOSE; real WebView Tab/Escape; CopyFromScreen'
    limitations=@('Does not exercise the physical mouse drag gesture itself.', 'Monitor disconnect and live DPI changes require separate manual verification.')
}
Add-Type -AssemblyName System.Drawing
# Self-contained adapter: current WebView hosts do not expose legacy edit control 201.
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public static class LauncherPositionWin {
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
            // Preserve an existing focused WebView descendant and its DOM focus.
            // Setting focus on the owner alone would steal focus from WebView2.
            if(focused==IntPtr.Zero || focused==window || GetAncestor(focused,2)!=window) SetFocus(renderer);
            focused=GetFocus();
            return GetAncestor(GetForegroundWindow(),2)==window && focused!=IntPtr.Zero && focused!=window && GetAncestor(focused,2)==window;
        } finally {
            if(c) AttachThreadInput(current,rendererThread,false);
            if(b) AttachThreadInput(current,destination,false);
            if(a) AttachThreadInput(current,foreground,false);
        }
    }
    public static void FocusedKey(IntPtr window,ushort key) {
        if(!FocusWebView(window)) throw new Exception("Owned WebView lost keyboard focus; no key injected");
        Key(key);
    }
    public static void Key(ushort key) {
        foreach(int modifier in new [] {0x10,0x11,0x12,0x5B,0x5C})
            if(GetAsyncKeyState(modifier)<0) throw new Exception("Release keyboard modifiers before verification");
        var input=new [] {new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key}}},new INPUT {Type=1,Data=new UNION {Key=new KEY {Vk=key,Flags=2}}}};
        if(SendInput(2,input,Marshal.SizeOf<INPUT>())!=2) throw new Exception("Keyboard input injection failed");
    }
}
'@
$owned = [Collections.Generic.List[Diagnostics.Process]]::new()
$gui = $null; $hostWindow = [IntPtr]::Zero
$originalForeground = [LauncherPositionWin]::GetForegroundWindow()
$previousDpi = [LauncherPositionWin]::SetThreadDpiAwarenessContext([IntPtr](-4))
function Check([bool]$Ok, [string]$Name, [object]$Evidence=$null) {
    $result.checks += [ordered]@{name=$Name; passed=$Ok; evidence=$Evidence}
    if (-not $Ok) { throw "FAILED: $Name" }
    Write-Host "PASS: $Name"
}
function Wait-For([scriptblock]$Condition, [string]$Name) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.ElapsedMilliseconds -lt $TimeoutMs) {
        if ($gui -and $gui.HasExited) { throw "Test instance exited while waiting for $Name (exit $($gui.ExitCode))" }
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 70
    }
    throw "Timeout after $TimeoutMs ms: $Name"
}
function Bounds {
    $r = [LauncherPositionWin+RECT]::new()
    if (-not [LauncherPositionWin]::GetWindowRect($hostWindow,[ref]$r)) { throw 'GetWindowRect failed' }
    [pscustomobject]@{x=$r.Left; y=$r.Top; width=($r.Right-$r.Left); height=($r.Bottom-$r.Top)}
}
function Saved-Position {
    (Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json).launcher_position
}
function Same-Position($First, $Second) {
    $null -ne $First -and $null -ne $Second -and $First.x -eq $Second.x -and $First.y -eq $Second.y
}
function Assert-Saved($Expected, [string]$Name) {
    $actual = Saved-Position
    Check (Same-Position $actual $Expected) $Name @{expected=$Expected; actual=$actual}
}
function Write-Settings($Position=$null) {
    if ($gui -and -not $gui.HasExited) { throw 'Refusing to edit settings while the test instance is running' }
    $settings = [ordered]@{
        hotkey='Ctrl+Alt+Shift+F24'; command_hotkey=''; auto_update_check=$false
        disabled_plugins=@('capture','uninstaller'); plugin_hotkeys=@{}; usage=@{}
    }
    if ($null -ne $Position) { $settings.launcher_position=@{x=[int]$Position.x; y=[int]$Position.y} }
    $settings | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $settingsPath -Encoding utf8NoBOM
}
function Start-TestInstance {
    $script:gui = Start-Process -FilePath $Executable -WorkingDirectory (Split-Path -Parent $Executable) -ArgumentList @('--hidden','--data-dir',('"'+$dataRoot+'"')) -WindowStyle Hidden -PassThru
    $owned.Add($gui)
    $result.processes += @{pid=$gui.Id; started=(Get-Date).ToString('o')}
    Wait-For { $script:hostWindow=[LauncherPositionWin]::FindHost([uint32]$gui.Id); $hostWindow -ne [IntPtr]::Zero } 'owned WebView launcher host'
    Check (-not [LauncherPositionWin]::IsWindowVisible($hostWindow)) 'Isolated instance starts hidden'
}
function Stop-TestInstance {
    if ($gui -and -not $gui.HasExited) {
        [uint32]$actualPid = 0
        $thread = [LauncherPositionWin]::GetWindowThreadProcessId($hostWindow,[ref]$actualPid)
        if ($actualPid -ne $gui.Id -or -not $thread) { throw 'Refusing to stop an unowned window thread' }
        # WM_CLOSE only hides the launcher. WM_QUIT exits its message loop normally.
        if (-not [LauncherPositionWin]::PostThreadMessage($thread,0x0012,[IntPtr]::Zero,[IntPtr]::Zero)) { throw 'Cannot request owned launcher exit' }
        if (-not $gui.WaitForExit(5000)) { throw 'Test instance did not exit after WM_QUIT' }
        $result.cleanup += @{pid=$gui.Id; exited=$true; method='WM_QUIT'}
    }
    $script:hostWindow = [IntPtr]::Zero
}
function Show-Launcher {
    [LauncherPositionWin]::Send($hostWindow,0x8001)
    Wait-For { [LauncherPositionWin]::IsWindowVisible($hostWindow) } 'WM_SHOW makes launcher visible'
    # Allow WebView render/layout and asynchronous native sizing to settle.
    Start-Sleep -Milliseconds 650
}
function Hide-Launcher {
    [LauncherPositionWin]::Send($hostWindow,0x0010)
    Wait-For { -not [LauncherPositionWin]::IsWindowVisible($hostWindow) } 'WM_CLOSE hides launcher'
}
function Move-And-Save([int]$X,[int]$Y) {
    [LauncherPositionWin]::Send($hostWindow,0x0231)
    # NO_SIZE | NO_ZORDER | NO_ACTIVATE; all coordinates are physical pixels.
    if (-not [LauncherPositionWin]::SetWindowPos($hostWindow,[IntPtr]::Zero,$X,$Y,0,0,0x0015)) { throw 'SetWindowPos failed' }
    [LauncherPositionWin]::Send($hostWindow,0x0232)
    $actual = Bounds
    Check ($actual.x -eq $X -and $actual.y -eq $Y) 'Native move reaches requested physical coordinates' $actual
    Wait-For { try { Same-Position (Saved-Position) $actual } catch { $false } } 'WM_EXITSIZEMOVE saves launcher_position'
    Assert-Saved $actual 'Drag-end settings match GetWindowRect in physical pixels'
    return $actual
}
function Capture-Launcher([string]$Name) {
    if (-not [LauncherPositionWin]::IsWindowVisible($hostWindow)) { throw 'Refusing a screenshot of a hidden launcher' }
    [void][LauncherPositionWin]::BringWindowToTop($hostWindow)
    [void][LauncherPositionWin]::SetForegroundWindow($hostWindow)
    Start-Sleep -Milliseconds 250
    [void][LauncherPositionWin]::DwmFlush()
    if (-not [LauncherPositionWin]::Composed($hostWindow)) { throw 'Launcher is cloaked or covered; screenshot would not be valid evidence' }
    $r = Bounds
    $bitmap = [Drawing.Bitmap]::new($r.width,$r.height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($r.x,$r.y,0,0,$bitmap.Size)
        $bitmap.Save((Join-Path $report $Name),[Drawing.Imaging.ImageFormat]::Png)
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
    $result.screenshots += @{file=$Name; bounds=$r; dpi=[LauncherPositionWin]::GetDpiForWindow($hostWindow); visible=$true; composed=$true}
}
function Send-WebViewKey([ushort]$Code) {
    Wait-For { [LauncherPositionWin]::FocusWebView($hostWindow) } 'owned WebView renderer has keyboard focus'
    [LauncherPositionWin]::FocusedKey($hostWindow,$Code)
}
function Verify-Seed($Position,[string]$Name,[bool]$OnScreen=$false) {
    Write-Settings $Position
    $nearest = [LauncherPositionWin]::Monitor([int]$Position.x,[int]$Position.y)
    Start-TestInstance
    Show-Launcher
    $actual = Bounds; $work = $nearest.Work
    if ($OnScreen) {
        Check (Same-Position $actual $Position) "$Name restores exact signed physical coordinates" @{seed=$Position; actual=$actual}
    } else {
        Check ($actual.x -ge $work.Left -and $actual.y -ge $work.Top -and ($actual.x+$actual.width) -le $work.Right -and ($actual.y+$actual.height) -le $work.Bottom) "$Name clamps fully into nearest monitor work area" @{seed=$Position; actual=$actual; nearest_work=$work}
        # An arbitrary re-centering implementation would also be inside the monitor.
        # At a far corner, clamping must reach its corresponding work-area edge.
        $edgeX = if ($Position.x -lt $work.Left) { $work.Left } else { $work.Right-$actual.width }
        Check ($actual.x -eq $edgeX) "$Name clamps horizontally to nearest edge" @{expected_x=$edgeX; actual=$actual}
    }
    Assert-Saved $Position "$Name show does not overwrite remembered coordinates"
    Capture-Launcher ($Name+'.png')
    Hide-Launcher; Show-Launcher
    Check (Same-Position (Bounds) $actual) "$Name repeats the same recovery on next show" (Bounds)
    Assert-Saved $Position "$Name second show preserves settings"
    Stop-TestInstance
}
try {
    if ($previousDpi -eq [IntPtr]::Zero) { throw 'Cannot enable per-monitor physical coordinate awareness' }
    $monitors = @([LauncherPositionWin]::Monitors())
    Check ($monitors.Count -gt 0) 'Interactive display work areas are available' $monitors
    $result.monitors = $monitors
    Write-Settings
    Start-TestInstance; Show-Launcher
    Capture-Launcher '01-initial.png'
    $initial = Bounds
    $monitor = [LauncherPositionWin]::Monitor($initial.x,$initial.y)
    $work = $monitor.Work
    # Anchor a collapsed search bar near the bottom, forcing expanded UI upward.
    $anchorX = [Math]::Min($work.Left+32,$work.Right-$initial.width)
    $anchor = Move-And-Save $anchorX ($work.Bottom-$initial.height-24)
    Capture-Launcher '02-moved.png'
    Hide-Launcher; Show-Launcher
    Check (Same-Position (Bounds) $anchor) 'Hide/show restores user-dragged origin' @{expected=$anchor; actual=(Bounds)}
    Assert-Saved $anchor 'Hide/show keeps saved physical coordinates'
    Capture-Launcher '03-reshown.png'

    Send-WebViewKey 9
    Wait-For { (Bounds).height -gt $anchor.height } 'Tab expands WebView preferences'
    Start-Sleep -Milliseconds 500
    $expanded = Bounds
    Check ($expanded.y -lt $anchor.y) 'Expanded layout temporarily moves upward at work-area bottom' @{collapsed=$anchor; expanded=$expanded}
    Assert-Saved $anchor 'Temporary expanded-layout boundary adjustment does not overwrite saved position'
    Capture-Launcher '04-expanded-boundary.png'
    # Enter/exit the native move loop without moving. The temporary expanded
    # origin must not become the remembered position just because dragging began.
    [LauncherPositionWin]::Send($hostWindow,0x0231)
    [LauncherPositionWin]::Send($hostWindow,0x0232)
    Assert-Saved $anchor 'Expanded layout enter/exit without movement does not overwrite saved position'
    Check (Same-Position (Bounds) $expanded) 'No-op drag preserves temporary expanded origin' @{expected=$expanded; actual=(Bounds)}
    Send-WebViewKey 27
    Wait-For { (Bounds).height -eq $anchor.height } 'Escape collapses back to search'
    Check (Same-Position (Bounds) $anchor) 'Escape immediately restores original anchor after temporary layout adjustment' @{expected=$anchor; actual=(Bounds)}
    Assert-Saved $anchor 'Collapsing the layout keeps original drag origin'
    Hide-Launcher; Show-Launcher
    Check (Same-Position (Bounds) $anchor) 'Next show restores anchor after temporary layout adjustment' @{expected=$anchor; actual=(Bounds)}
    Capture-Launcher '05-after-expansion.png'
    Stop-TestInstance
    Assert-Saved $anchor 'Position remains persisted after process exit'
    Start-TestInstance; Show-Launcher
    Check (Same-Position (Bounds) $anchor) 'Restart restores the persisted drag origin' @{expected=$anchor; actual=(Bounds)}
    Capture-Launcher '06-restarted.png'
    Stop-TestInstance

    $minX = ($monitors | ForEach-Object { $_.Monitor.Left } | Measure-Object -Minimum).Minimum
    $minY = ($monitors | ForEach-Object { $_.Monitor.Top } | Measure-Object -Minimum).Minimum
    $maxX = ($monitors | ForEach-Object { $_.Monitor.Right } | Measure-Object -Maximum).Maximum
    $maxY = ($monitors | ForEach-Object { $_.Monitor.Bottom } | Measure-Object -Maximum).Maximum
    Verify-Seed @{x=[int]([Math]::Min(0,$minX)-100000); y=[int]([Math]::Min(0,$minY)-100000)} '07-negative-offscreen'
    Verify-Seed @{x=[int]($maxX+100000); y=[int]($maxY+100000)} '08-far-positive'
    $negativeMonitor = $monitors | Where-Object { $_.Work.Right -le 0 -or $_.Work.Bottom -le 0 } | Select-Object -First 1
    if ($negativeMonitor) {
        Verify-Seed @{x=($negativeMonitor.Work.Left+8); y=($negativeMonitor.Work.Top+32)} '09-valid-negative-monitor' $true
    } else {
        $result.skipped += @{name='Valid negative monitor origin'; reason='No monitor work area wholly left of or above the primary origin; negative offscreen recovery was verified.'}
    }
    $result.status = if ($result.skipped.Count) { 'passed_with_skips' } else { 'passed' }
} catch {
    $result.status='failed'; $result.failure=$_.Exception.Message
    if ($hostWindow -ne [IntPtr]::Zero -and [LauncherPositionWin]::IsWindowVisible($hostWindow)) {
        try { Capture-Launcher 'failure.png' } catch { $result.failure_capture=$_.Exception.Message }
    }
    throw
} finally {
    # Only processes started above are owned. Never enumerate/kill all ptools instances.
    foreach ($process in $owned) {
        try {
            if (-not $process.HasExited) { $process.Kill($true); if (-not $process.WaitForExit(5000)) { throw 'Timed out stopping isolated process tree' } }
            $result.cleanup += @{pid=$process.Id; exited=$process.HasExited; method='final owned-process cleanup'}
        } catch {
            $result.status='failed'; $result.cleanup += @{pid=$process.Id; exited=$false; error=$_.Exception.Message}
            Write-Warning "Failed to clean up isolated PID $($process.Id): $($_.Exception.Message)"
        }
    }
    if ($originalForeground -ne [IntPtr]::Zero -and [LauncherPositionWin]::IsWindow($originalForeground)) { [void][LauncherPositionWin]::SetForegroundWindow($originalForeground) }
    if ($previousDpi -ne [IntPtr]::Zero) { [void][LauncherPositionWin]::SetThreadDpiAwarenessContext($previousDpi) }
    $result | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $report 'results.json') -Encoding utf8NoBOM
    Write-Host "Evidence: $report"
}
if ($result.status -eq 'failed') { throw 'Launcher position verification failed; inspect results.json.' }
