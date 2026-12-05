# SPDX-License-Identifier: AGPL-3.0-or-later
# Operate only the native save dialog belonging to the supplied fixture app.
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FurySaveDialogControls {
 [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
 [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window,out uint process);
 [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint from,uint to,bool attach);
 [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
 [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
 [DllImport("user32.dll")] public static extern IntPtr GetFocus();
 [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr window);
 public delegate bool EnumChild(IntPtr h,IntPtr data);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr window,EnumChild callback,IntPtr data);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr window,System.Text.StringBuilder name,int capacity);
 public static IntPtr NameEdit(IntPtr window) {IntPtr result=IntPtr.Zero;EnumChildWindows(window,(h,d)=>{if(GetDlgCtrlID(h)==1001){var name=new System.Text.StringBuilder(128);GetClassName(h,name,128);if(name.ToString()=="Edit")result=h;}return true;},IntPtr.Zero);return result;}
 [StructLayout(LayoutKind.Explicit,Size=40)] public struct Input {
  [FieldOffset(0)] public uint type;[FieldOffset(8)] public ushort vk;[FieldOffset(10)] public ushort scan;[FieldOffset(12)] public uint flags;
 }
 [DllImport("user32.dll")] public static extern uint SendInput(uint count,Input[] inputs,int size);
 public static void TypePath(IntPtr window,string text) {
  uint process;var thread=GetWindowThreadProcessId(window,out process);var current=GetCurrentThreadId();
  if(!AttachThreadInput(current,thread,true))throw new Exception("Fixture dialog input attachment denied");
  try {
   SetForegroundWindow(window);if(GetForegroundWindow()!=window)throw new Exception("Fixture native dialog did not obtain verified keyboard focus");
   var edit=NameEdit(window);if(edit==IntPtr.Zero)throw new Exception("Fixture filename editor missing");SetFocus(edit);
   if(GetFocus()!=edit)throw new Exception("Fixture filename editor did not obtain keyboard focus");
   var keys=new System.Collections.Generic.List<Input>();keys.Add(new Input{type=1,vk=0x11});keys.Add(new Input{type=1,vk=0x41});keys.Add(new Input{type=1,vk=0x41,flags=2});keys.Add(new Input{type=1,vk=0x11,flags=2});
   foreach(char c in text){keys.Add(new Input{type=1,scan=c,flags=4});keys.Add(new Input{type=1,scan=c,flags=6});}
   var inputs=keys.ToArray();if(SendInput((uint)inputs.Length,inputs,Marshal.SizeOf(typeof(Input)))!=inputs.Length)throw new Exception("Fixture native keyboard input incomplete");
   System.Threading.Thread.Sleep(500);if(GetForegroundWindow()!=window)throw new Exception("Fixture foreground changed before Save");

  }finally{var release=new Input[]{new Input{type=1,vk=0x11,flags=2},new Input{type=1,vk=0x12,flags=2}};SendInput(2,release,Marshal.SizeOf(typeof(Input)));AttachThreadInput(current,thread,false);}
 }
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window,int id);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr window);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] public static extern IntPtr SendMessageTimeout(IntPtr window,uint message,IntPtr wp,IntPtr lp,uint flags,uint milliseconds,out IntPtr result);
}
'@
$ownerId=[uint32]$env:FURY_NATIVE_OWNER_PID
if (!$ownerId) {throw 'Missing isolated native app identity'}
$dialog=$null;$deadline=[DateTime]::UtcNow.AddSeconds(18)
do {
    if (!(Get-Process -Id $ownerId -ErrorAction SilentlyContinue)){throw 'Fixture app exited'}
    $children=@(Get-CimInstance Win32_Process -Filter ('ParentProcessId='+$ownerId) | Where-Object {$_.Name -eq 'powershell.exe'})
    foreach($child in $children){
        $process=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty,[int]$child.ProcessId)
        $name=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,'Save cookies')
        $dialog=[Windows.Automation.AutomationElement]::RootElement.FindFirst([Windows.Automation.TreeScope]::Children,[Windows.Automation.AndCondition]::new($process,$name))
        if($dialog){break}
    }
    if(!$dialog){Start-Sleep -Milliseconds 150}
} while(!$dialog -and [DateTime]::UtcNow -lt $deadline)
if(!$dialog){throw 'The owned native Save cookies dialog did not appear'}
function Action([int]$id){
    $handle=[IntPtr]$dialog.Current.NativeWindowHandle
    $control=[FurySaveDialogControls]::GetDlgItem($handle,$id)
    if($control -eq [IntPtr]::Zero -or [FurySaveDialogControls]::GetDlgCtrlID($control) -ne $id){throw ('Owned native dialog direct-child control missing: '+$id)}
    $result=[IntPtr]::Zero
    if([FurySaveDialogControls]::SendMessageTimeout($control,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero,2,5000,[ref]$result) -eq [IntPtr]::Zero){throw 'Owned dialog action did not acknowledge within five seconds'}
}
if($env:FURY_NATIVE_SAVE_CANCEL -eq '1'){
    Action 2
    Start-Sleep -Milliseconds 500
    Write-Output ('SAVE_DIALOG_POST_CANCEL child='+[bool](Get-Process -Id $child.ProcessId -ErrorAction SilentlyContinue)+' windows='+[Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children,$process).Count)
    Write-Output 'NATIVE_SAVE_DIALOG: cancelled through actual OS control';exit 0
}
$destination=[IO.Path]::GetFullPath($env:FURY_NATIVE_SAVE_PATH)
$root=[IO.Path]::GetFullPath($env:FURY_COOKIE_EXPORT_HOME).TrimEnd('\')+'\'
if(!$destination.StartsWith($root,[StringComparison]::OrdinalIgnoreCase)){throw 'Save target escaped the fixture home'}
[FurySaveDialogControls]::TypePath([IntPtr]$dialog.Current.NativeWindowHandle,$destination)
Write-Output 'NATIVE_SAVE_DIALOG: verified foreground and filename focus; native typing sent'
Action 1
Write-Output 'NATIVE_SAVE_DIALOG: filename and save through actual OS controls'
