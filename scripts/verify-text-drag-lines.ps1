# Real pin + Windows OCR + text drag: dragging from the LEFT of line 1 to the LEFT of
# line 2 must copy ALL of line 1 plus the start of line 2 (regular text selection).
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$root = Join-Path (Split-Path -Parent $PSScriptRoot) ('artifacts\text-drag-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$data = Join-Path $root 'data'
New-Item -ItemType Directory -Force -Path $data | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @'
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public static class TD {
  public delegate bool EnumProc(IntPtr h,IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb,IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint pid);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,StringBuilder s,int max);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);[DllImport("user32.dll")] public static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool SetWindowTextW(IntPtr h,string s);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out RECT r);[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h,out RECT r);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW")] static extern IntPtr SendRaw(IntPtr h,uint msg,IntPtr w,IntPtr l,uint flags,uint timeout,out UIntPtr result);
  [DllImport("user32.dll")] public static extern bool RedrawWindow(IntPtr h,IntPtr r,IntPtr rg,uint flags);[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern uint GetClipboardSequenceNumber();
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left,Top,Right,Bottom; }
  public static IntPtr[] Views(uint pid){var r=new List<IntPtr>();EnumWindows((h,l)=>{GetWindowThreadProcessId(h,out uint p);var s=new StringBuilder(256);GetClassName(h,s,256);if(p==pid&&s.ToString()=="ptools.capture.view"&&IsWindowVisible(h))r.Add(h);return true;},IntPtr.Zero);return r.ToArray();}
  public static string Title(IntPtr h){var s=new StringBuilder(256);GetClassName(h,s,256);return s.ToString();}
  public static void Send(IntPtr h,uint msg,long w,long l){UIntPtr r;if(SendRaw(h,msg,new IntPtr(w),new IntPtr(l),2,3000,out r)==IntPtr.Zero)throw new Exception("message failed "+msg);}
  public static void Mouse(IntPtr h,uint msg,int x,int y){Send(h,msg,0,((x&0xffff)|((y&0xffff)<<16)));}
}
'@
$script:owned = $null
$script:pin = [IntPtr]::Zero
function Wait-For([scriptblock]$c,[string]$n,[int]$ms=20000){$w=[Diagnostics.Stopwatch]::StartNew();while($w.ElapsedMilliseconds-lt$ms){if(& $c){return};Start-Sleep -Milliseconds 50};throw "Timeout: $n"}
function Clip-Text { try { [Windows.Forms.Clipboard]::GetText().Replace("`r`n","`n") } catch { '' } }
function Snapshot([IntPtr]$w,[string]$name){$old=[TD]::SetThreadDpiAwarenessContext([IntPtr](-4));try{$r=[TD+RECT]::new();[void][TD]::GetWindowRect($w,[ref]$r);$b=[Drawing.Bitmap]::new($r.Right-$r.Left,$r.Bottom-$r.Top);$g=[Drawing.Graphics]::FromImage($b);[void][TD]::RedrawWindow($w,[IntPtr]::Zero,[IntPtr]::Zero,0x185);$dc=$g.GetHdc();try{[void][TD]::PrintWindow($w,$dc,2)}finally{$g.ReleaseHdc($dc)};$b.Save((Join-Path $root $name));$g.Dispose();$b.Dispose()}finally{[void][TD]::SetThreadDpiAwarenessContext($old)}}
$result=[ordered]@{executable=$Executable;status='running';checks=@()}
function Check([bool]$ok,[string]$name,$evidence=$null){$result.checks+=@{name=$name;passed=$ok;evidence=$evidence};if(-not$ok){throw "FAILED: $name"};Write-Output "PASS: $name"}
$original=[Windows.Forms.Clipboard]::GetDataObject()
try {
  # Two lines of mixed Chinese / Latin / digits, left-aligned, like a paragraph.
  $bmp=[Drawing.Bitmap]::new(1200,420);$bmp.SetResolution(96,96)
  $g=[Drawing.Graphics]::FromImage($bmp);$font=[Drawing.Font]::new('Microsoft YaHei',40,[Drawing.FontStyle]::Regular,[Drawing.GraphicsUnit]::Pixel)
  try{$g.Clear([Drawing.Color]::White);$g.TextRenderingHint=[Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $g.DrawString('第一行文字 ABCDEFG 1234567',$font,[Drawing.Brushes]::Black,40,60)
    $g.DrawString('第二行文字 HIJKLMN 7654321',$font,[Drawing.Brushes]::Black,40,170)
    $png=Join-Path $root 'fixture.png';$bmp.Save($png,[Drawing.Imaging.ImageFormat]::Png)
  }finally{$font.Dispose();$g.Dispose()}
  # Publish the fixture as a persisted clipboard bitmap and wait until the clipboard
  # sequence actually changes, so the pin action never reads the previous contents.
  $seq=[TD]::GetClipboardSequenceNumber()
  [Windows.Forms.Clipboard]::SetDataObject($bmp,$true,10,50);$bmp.Dispose()
  Wait-For { [TD]::GetClipboardSequenceNumber() -ne $seq } 'fixture bitmap published' 5000
  $script:owned=Start-Process -FilePath $Executable -ArgumentList @('--action','pin','--data-dir',('"'+$data+'"')) -PassThru
  Wait-For { $v=[TD]::Views($owned.Id); $v.Count -ge 1 } 'pinned fixture window'
  Start-Sleep -Milliseconds 600
  # The pin is the largest visible view (not a tooltip/toolbar).
  $script:pin = [TD]::Views($owned.Id) | Sort-Object { $r=[TD+RECT]::new();[void][TD]::GetClientRect($_,[ref]$r); ($r.Right*$r.Bottom) } -Descending | Select-Object -First 1
  $r=[TD+RECT]::new();[void][TD]::GetClientRect($pin,[ref]$r)
  Write-Output "pin client $($r.Right)x$($r.Bottom)"
  Check ([TD]::IsWindow($pin)) 'fixture pinned as a native image window'
  # OCR runs after a short debounce; give it time to finish for this image.
  Start-Sleep -Seconds 3
  Snapshot $pin 'before.png'
  $sx=($r.Right-4)/1200.0;$sy=($r.Bottom-4)/420.0
  function Pt([double]$x,[double]$y){ ,@([int](2+$x*$sx),[int](2+$y*$sy)) }
  $sentinel='td-'+[guid]::NewGuid().ToString('N');[Windows.Forms.Clipboard]::SetText($sentinel)
  # Line 1 text spans roughly y 60..115; line 2 y 170..225. Drag from x=45 (left edge of
  # line 1) down to x=45 on line 2: the rectangle only covers the leftmost characters.
  $a=Pt 48 88;$b=Pt 48 198
  [TD]::Mouse($pin,0x0201,$a[0],$a[1]);[TD]::Mouse($pin,0x0200,$b[0],$b[1]);[TD]::Mouse($pin,0x0202,$b[0],$b[1])
  Wait-For { (Clip-Text) -ne $sentinel } 'drag copied text' 8000
  $text=Clip-Text
  Write-Output "copied text: [$text]"
  Check ($text -match '1234567') 'drag from left of line 1 to left of line 2 keeps the END of line 1' $text
  Check ($text -match '\n') 'drag across two lines copies both lines' $text
  # The drag ends inside the first character of line 2, so exactly that character is selected.
  Check ($text -match '(?m)^第$') 'drag selects the start of line 2 up to the drag column' $text
  Check (($text -split "`n")[0] -match '1234567$') 'line 1 is copied whole up to its end' $text
  Snapshot $pin 'after.png'
  $result.copied=$text;$result.status='passed'
} catch {
  $result.status='failed';$result.error=$_.Exception.Message;throw
} finally {
  if($script:owned -and -not $script:owned.HasExited){ try{$script:owned.Kill();$script:owned.WaitForExit()}catch{} }
  if($original){ try{[Windows.Forms.Clipboard]::SetDataObject($original,$true,10,50)}catch{} }
  $result | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $root 'result.json') -Encoding utf8NoBOM
  Write-Output "Evidence: $root"
}
