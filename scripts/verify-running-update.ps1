param([string]$ExpectedVersion, [switch]$ApplyUpdate)
$ErrorActionPreference='Stop'
if(-not $ExpectedVersion -or $ExpectedVersion -notmatch '^\d+\.\d+\.\d+$') { throw 'ExpectedVersion must be x.y.z' }
if(-not $ApplyUpdate) { throw 'Pass -ApplyUpdate to explicitly exercise the running daily GUI updater' }
$projectRoot=Split-Path -Parent $PSScriptRoot
$dailyExe='D:\Program Files\ptools\ptools.exe'
$dailyData=Join-Path $env:APPDATA 'ptools'
$reportRoot=Join-Path $projectRoot "artifacts/acceptance-v$ExpectedVersion"
New-Item -ItemType Directory -Path $reportRoot -Force | Out-Null
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class DailyUpdateWin {
  public delegate bool EnumProc(IntPtr h,IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb,IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder value,int max);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode)] static extern IntPtr SendQuery(IntPtr h,uint msg,IntPtr w,string l,uint flags,uint timeout,out UIntPtr result);
  public static bool SetWindowText(IntPtr h,string text) { return SendQuery(h,0x000C,IntPtr.Zero,text,2,2000,out UIntPtr result)!=IntPtr.Zero; }
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,StringBuilder text,int max);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h,int id);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendRaw(IntPtr h,uint msg,IntPtr w,IntPtr l,uint flags,uint timeout,out UIntPtr result);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode)] static extern IntPtr SendText(IntPtr h,uint msg,IntPtr w,StringBuilder l,uint flags,uint timeout,out UIntPtr result);
  public static IntPtr[] Windows(uint process,string prefix) {
    var results=new List<IntPtr>();
    EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint pid);var name=new StringBuilder(256);GetClassName(h,name,256);
      if(pid==process && name.ToString().StartsWith(prefix,StringComparison.Ordinal)) results.Add(h);return true;},IntPtr.Zero);
    return results.ToArray();
  }
  public static long Send(IntPtr h,uint msg,long w=0) {
    if(h==IntPtr.Zero || SendRaw(h,msg,new IntPtr(w),IntPtr.Zero,2,2000,out UIntPtr result)==IntPtr.Zero)
      throw new Exception("Daily launcher message failed: "+msg);
    return unchecked((long)result.ToUInt64());
  }
  public static string[] Rows(IntPtr list) {
    int count=(int)Send(list,0x18B);var rows=new List<string>();
    if(count<0 || count>10000) throw new Exception("Invalid launcher list count");
    for(int i=0;i<count;i++) {
      var value=new StringBuilder(4096);
      if(SendText(list,0x189,new IntPtr(i),value,2,2000,out UIntPtr result)==IntPtr.Zero) throw new Exception("Cannot read launcher row");
      rows.Add(value.ToString());
    }
    return rows.ToArray();
  }
  public static string Text(IntPtr h) {var value=new StringBuilder(4096);GetWindowText(h,value,4096);return value.ToString();}
}
'@
function Wait-For([scriptblock]$Condition,[string]$Name,[int]$TimeoutMs=30000) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    while($timer.ElapsedMilliseconds -lt $TimeoutMs) { if(& $Condition) { return }; Start-Sleep -Milliseconds 100 }
    throw "Timeout: $Name"
}
$running=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'" | Where-Object ExecutablePath -eq $dailyExe)
if($running.Count -ne 1 -or !(Test-Path -LiteralPath "$dailyData/settings.json")) { throw 'Expected one installed daily instance and its settings' }
$originalPid=[uint32]$running[0].ProcessId
$hosts=@([DailyUpdateWin]::Windows($originalPid,'ptools.window.'))
if($hosts.Count -ne 1) {throw 'Cannot uniquely identify the running launcher window'}
$hostWindow=$hosts[0]
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
function Find-LauncherElement([System.Windows.Automation.AutomationProperty]$Property,[object]$Value,[System.Windows.Automation.ControlType]$ControlType) {
    # Refresh the root and descendants each time: WebView2 replaces result nodes.
    $root=[System.Windows.Automation.AutomationElement]::FromHandle($hostWindow)
    $condition=[System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new($Property,$Value),
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,$ControlType))
    return $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$condition)
}
function Find-UpdateButton([string]$Name) {
    return Find-LauncherElement ([System.Windows.Automation.AutomationElement]::NameProperty) $Name ([System.Windows.Automation.ControlType]::Button)
}
function Invoke-LauncherButton([System.Windows.Automation.AutomationElement]$Element) {
    if($null -eq $Element -or -not $Element.Current.IsEnabled -or $Element.Current.IsOffscreen) { throw 'Expected visible, enabled launcher button' }
    $pattern=$null
    if(-not $Element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) {
        throw 'WebView2 button does not expose InvokePattern; stop without sending blind input'
    }
    ([System.Windows.Automation.InvokePattern]$pattern).Invoke()
}
[void][DailyUpdateWin]::Send($hostWindow,0x8001)
Wait-For {
    $script:search=Find-LauncherElement ([System.Windows.Automation.AutomationElement]::AutomationIdProperty) 'search-input' ([System.Windows.Automation.ControlType]::Edit)
    $null -ne $search -and $search.Current.IsEnabled -and -not $search.Current.IsOffscreen
} 'WebView2 launcher search input'
$valuePattern=$null
if(-not $search.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern,[ref]$valuePattern)) {
    throw 'WebView2 search input does not expose ValuePattern'
}
([System.Windows.Automation.ValuePattern]$valuePattern).SetValue('更新')
Wait-For {
    $script:updateButton=Find-UpdateButton "更新到 $ExpectedVersion"
    $script:checkButton=Find-UpdateButton '检查更新'
    $null -ne $updateButton -or $null -ne $checkButton
} 'update search result'
if($null -eq $updateButton) {
    Invoke-LauncherButton $checkButton
    Wait-For { $script:updateButton=Find-UpdateButton "更新到 $ExpectedVersion"; $null -ne $updateButton } 'published version discovered by running GUI' 60000
}
# Re-query before invocation so a replaced search result cannot be reused.
Invoke-LauncherButton (Find-UpdateButton "更新到 $ExpectedVersion")
Wait-For { $script:dialogs=@([DailyUpdateWin]::Windows($originalPid,'#32770')); $dialogs.Count -eq 1 } 'update confirmation'
$dialog=$dialogs[0]
$text=[DailyUpdateWin]::Text([DailyUpdateWin]::GetDlgItem($dialog,65535))
if($text -notlike "*更新到 $ExpectedVersion*" -or $text -notmatch '下载并校验(完整软件包|主程序)') {throw 'Unexpected dialog; no confirmation was submitted'}
[void][DailyUpdateWin]::PostMessage($dialog,0x111,[IntPtr](6),[IntPtr]::Zero)
Wait-For {
    $script:after=@(Get-CimInstance Win32_Process -Filter "Name='ptools.exe'" | Where-Object { $_.ExecutablePath -eq $dailyExe -and $_.ProcessId -ne $originalPid })
    $after.Count -eq 1 -and -not (Get-Process -Id $originalPid -ErrorAction SilentlyContinue)
} 'complete download, verification, replacement and restart' 90000
# Windows PE version resources may be absent; --help exits before resolving data or starting a GUI.
$helpText=(& $dailyExe --help | Out-String)
if($LASTEXITCODE -ne 0 -or $helpText -notmatch '(?m)^ptools\s+(\d+\.\d+\.\d+)(?:\s|$)') { throw 'Cannot read restarted executable version from --help' }
$actualVersion=$Matches[1]
if($actualVersion -ne $ExpectedVersion) { throw "Restarted executable version is $actualVersion, expected $ExpectedVersion" }
$result=@{status='passed';expectedVersion=$ExpectedVersion;actualVersion=$actualVersion;originalPid=$originalPid;newPid=$after[0].ProcessId;path=$dailyExe;method='running WebView2 GUI uses UIAutomation ValuePattern and InvokePattern to search and check the published release, confirms the native download/checksum dialog, then restarts itself; version checked through --help';log=(Get-Content -LiteralPath (Join-Path $dailyData 'last-update.txt') -Raw).Trim()}
$result | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $reportRoot 'gui-update.json')
$result | ConvertTo-Json
