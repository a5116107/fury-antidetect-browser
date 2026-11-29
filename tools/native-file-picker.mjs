// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
/** Uses only the owned app's real native dialog; no Tauri/DOM replacement. */
export async function chooseWindowsPath(path, appId, mode='file') {
  const script=`$Path=$env:FURY_TEST_PICKER_PATH; $AppId=[int]$env:FURY_TEST_APP_ID
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class FuryPickerControl {
 [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr parent,int id);
 [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr window,StringBuilder name,int size);
 [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessageTimeout(IntPtr window,uint message,IntPtr w,IntPtr l,uint flags,uint timeout,out IntPtr result);
}
'@
$end=[DateTime]::UtcNow.AddSeconds(25);$dialog=$null
while([DateTime]::UtcNow -lt $end){
 $children=@(Get-CimInstance Win32_Process | Where-Object {$_.ParentProcessId -eq $AppId -and $_.Name -eq 'powershell.exe'} | Select-Object -ExpandProperty ProcessId)
 $windows=[System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children,[System.Windows.Automation.Condition]::TrueCondition)
 foreach($window in $windows){if($children -contains $window.Current.ProcessId -and $window.Current.ClassName -eq '#32770'){$dialog=$window;break}}
 if($dialog){break};Start-Sleep -Milliseconds 100
}
if(!$dialog){throw 'Owned native file picker did not open'}
$scope=[System.Windows.Automation.TreeScope]::Descendants
if($env:FURY_TEST_PICKER_MODE -eq 'file'){
 $editCondition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'1148'),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit))
 $edit=$null;$filenameUntil=[DateTime]::UtcNow.AddSeconds(10)
 while([DateTime]::UtcNow -lt $filenameUntil){
  $edit=$dialog.FindFirst($scope,$editCondition)
  if($edit){break};Start-Sleep -Milliseconds 100
 }
 if(!$edit){
  $comboCondition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,'1148'),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::ComboBox))
  $combo=$dialog.FindFirst($scope,$comboCondition)
  if($combo){$edit=$combo.FindFirst($scope,[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Edit))}
 }
 if(!$edit){
  $native=[FuryPickerControl]::GetDlgItem([IntPtr]$dialog.Current.NativeWindowHandle,1148)
  $class=[Text.StringBuilder]::new(256)
  if($native -ne [IntPtr]::Zero -and [FuryPickerControl]::IsWindowEnabled($native) -and [FuryPickerControl]::GetClassName($native,$class,256) -gt 0 -and $class.ToString() -in @('Edit','ComboBox','ComboBoxEx32')){
   $pointer=[Runtime.InteropServices.Marshal]::StringToHGlobalUni($Path)
   try{$setResult=[IntPtr]::Zero;if([FuryPickerControl]::SendMessageTimeout($native,0x000C,[IntPtr]::Zero,$pointer,2,3000,[ref]$setResult) -eq [IntPtr]::Zero){throw 'Owned native filename control did not respond'}}finally{[Runtime.InteropServices.Marshal]::FreeHGlobal($pointer)}
  }else{
  $all=$dialog.FindAll($scope,[System.Windows.Automation.Condition]::TrueCondition)
  $ids=@(foreach($item in $all){if($item.Current.ControlType -in @([System.Windows.Automation.ControlType]::Edit,[System.Windows.Automation.ControlType]::ComboBox)){"$($item.Current.ControlType.ProgrammaticName)/$($item.Current.AutomationId)/$($item.Current.ClassName)"}})
  throw ('Native filename field not found; owned dialog fields: '+($ids -join ','))
  }
 }else{
  $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Path)
 }
}
$buttonId=if($env:FURY_TEST_PICKER_MODE -eq 'cancel'){'2'}else{'1'}
$condition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,$buttonId),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button))
$button=$null;$actionsUntil=[DateTime]::UtcNow.AddSeconds(8)
while([DateTime]::UtcNow -lt $actionsUntil){
 $button=$dialog.FindFirst($scope,$condition)
 if($button -and $button.Current.IsEnabled){break};Start-Sleep -Milliseconds 100
}
if($button -and $button.Current.IsEnabled){$button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()}
else {
 # Some native shell providers expose standard buttons as UIA Pane. Check
 # the real owned dialog's exact control ID and Win32 class before clicking.
 $control=[FuryPickerControl]::GetDlgItem([IntPtr]$dialog.Current.NativeWindowHandle,[int]$buttonId)
 $class=[Text.StringBuilder]::new(256)
 if($control -eq [IntPtr]::Zero -or ![FuryPickerControl]::IsWindowEnabled($control) -or [FuryPickerControl]::GetClassName($control,$class,256) -eq 0 -or $class.ToString() -ne 'Button'){throw 'Owned native chooser button is missing or disabled'}
 $result=[IntPtr]::Zero
 if([FuryPickerControl]::SendMessageTimeout($control,0x00F5,[IntPtr]::Zero,[IntPtr]::Zero,2,3000,[ref]$result) -eq [IntPtr]::Zero){throw 'Owned native chooser button did not respond'}
}
Write-Output 'NATIVE_FILE_PICKER: PASS'
if($env:FURY_TEST_PICKER_MODE -ne 'cancel'){Write-Output $Path}
`;
  const {stdout}=await promisify(execFile)('pwsh',['-NoProfile','-OutputFormat','Text','-EncodedCommand',Buffer.from(script,'utf16le').toString('base64')],
    {windowsHide:true,timeout:35000,env:{...process.env,FURY_TEST_PICKER_PATH:path||'',FURY_TEST_APP_ID:String(appId),FURY_TEST_PICKER_MODE:mode}})
      .catch(problem=>{throw new Error('Native '+mode+' chooser: '+String(problem.stderr||problem.message).slice(-1800))});
  assert.match(stdout,/NATIVE_FILE_PICKER: PASS/);
  return mode==='cancel'?null:stdout.trim().split(/\r?\n/).at(-1);
}
