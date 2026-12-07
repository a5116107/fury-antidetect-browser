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
 public delegate bool EnumChild(IntPtr h,IntPtr data);
 [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr window,EnumChild callback,IntPtr data);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr window,System.Text.StringBuilder name,int capacity);
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window,int id);
 [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr window);
 [DllImport("user32.dll",CharSet=CharSet.Unicode,SetLastError=true)] public static extern IntPtr SendMessageTimeout(IntPtr window,uint message,IntPtr wp,IntPtr lp,uint flags,uint milliseconds,out IntPtr result);
 public static IntPtr NameEdit(IntPtr window,int control) {IntPtr result=IntPtr.Zero;EnumChildWindows(window,(h,d)=>{if(GetDlgCtrlID(h)==control){var name=new System.Text.StringBuilder(128);GetClassName(h,name,128);if(name.ToString()=="Edit")result=h;}return true;},IntPtr.Zero);return result;}
 public static void FillName(IntPtr window,string text) {
  var edit=NameEdit(window,1001);if(edit==IntPtr.Zero)edit=NameEdit(window,1148);if(edit==IntPtr.Zero)throw new Exception("Owned filename input missing");
  IntPtr result;var data=Marshal.StringToHGlobalUni(text);var read=Marshal.AllocHGlobal(65536);
  try {
   if(SendMessageTimeout(edit,0x000C,IntPtr.Zero,data,2,5000,out result)==IntPtr.Zero||result==IntPtr.Zero)throw new Exception("Owned native filename input failed");
   if(SendMessageTimeout(edit,0x000D,(IntPtr)32768,read,2,5000,out result)==IntPtr.Zero||Marshal.PtrToStringUni(read)!=text)throw new Exception("Owned filename independent native readback failed");
  }finally{Marshal.FreeHGlobal(data);Marshal.FreeHGlobal(read);}
 }
}
'@
$ownerId=[uint32]$env:FURY_NATIVE_OWNER_PID
if (!$ownerId) {throw 'Missing isolated native app identity'}
$title=if($env:FURY_NATIVE_DIALOG_TITLE){$env:FURY_NATIVE_DIALOG_TITLE}else{'Save cookies'}
$dialog=$null;$deadline=[DateTime]::UtcNow.AddSeconds(18)
do {
    if (!(Get-Process -Id $ownerId -ErrorAction SilentlyContinue)){throw 'Fixture app exited'}
    $children=@(Get-CimInstance Win32_Process -Filter ('ParentProcessId='+$ownerId) | Where-Object {$_.Name -eq 'powershell.exe'})
    foreach($child in $children){
        $process=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty,[int]$child.ProcessId)
        $name=[Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty,$title)
        $dialog=[Windows.Automation.AutomationElement]::RootElement.FindFirst([Windows.Automation.TreeScope]::Children,[Windows.Automation.AndCondition]::new($process,$name))
        if($dialog){break}
    }
    if(!$dialog){Start-Sleep -Milliseconds 150}
} while(!$dialog -and [DateTime]::UtcNow -lt $deadline)
if(!$dialog){throw ('The owned native file dialog did not appear: '+$title)}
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
$privateRoot=if($env:FURY_NATIVE_FILE_HOME){$env:FURY_NATIVE_FILE_HOME}else{$env:FURY_COOKIE_EXPORT_HOME}
$root=[IO.Path]::GetFullPath($privateRoot).TrimEnd('\')+'\'
if(!$destination.StartsWith($root,[StringComparison]::OrdinalIgnoreCase)){throw 'Save target escaped the fixture home'}
[FurySaveDialogControls]::FillName([IntPtr]$dialog.Current.NativeWindowHandle,$destination)
Write-Output 'NATIVE_FILE_DIALOG: OS filename control input and independent WM_GETTEXT readback'

Action 1
Write-Output 'NATIVE_SAVE_DIALOG: filename and save through actual OS controls'
