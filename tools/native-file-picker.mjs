// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
/** Uses only the owned app's real native dialog; no Tauri/DOM replacement. */
export async function chooseWindowsPath(path, appId, mode='file') {
  const script=`$Path=$env:FURY_TEST_PICKER_PATH; $AppId=[int]$env:FURY_TEST_APP_ID
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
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
 $edit=$dialog.FindFirst($scope,$editCondition)
 if(!$edit){throw 'Native filename field not found'}
 $edit.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($Path)
}
$buttonId=if($env:FURY_TEST_PICKER_MODE -eq 'cancel'){'2'}else{'1'}
$condition=[System.Windows.Automation.AndCondition]::new([System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,$buttonId),[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty,[System.Windows.Automation.ControlType]::Button))
$button=$null;$actionsUntil=[DateTime]::UtcNow.AddSeconds(8)
while([DateTime]::UtcNow -lt $actionsUntil){
 $button=$dialog.FindFirst($scope,$condition)
 if($button -and $button.Current.IsEnabled){break};Start-Sleep -Milliseconds 100
}
if(!$button){$ids=@($dialog.FindAll($scope,[System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object {$_.Current.AutomationId+':'+$_.Current.ControlType.ProgrammaticName}) -join ',';throw ('Owned chooser action missing; controls='+$ids)}
$button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
Write-Output 'NATIVE_FILE_PICKER: PASS'
if($env:FURY_TEST_PICKER_MODE -ne 'cancel'){Write-Output $Path}
`;
  const {stdout}=await promisify(execFile)('pwsh',['-NoProfile','-OutputFormat','Text','-EncodedCommand',Buffer.from(script,'utf16le').toString('base64')],
    {windowsHide:true,timeout:35000,env:{...process.env,FURY_TEST_PICKER_PATH:path||'',FURY_TEST_APP_ID:String(appId),FURY_TEST_PICKER_MODE:mode}})
      .catch(problem=>{throw new Error('Native '+mode+' chooser: '+String(problem.stderr||problem.message).slice(-1800))});
  assert.match(stdout,/NATIVE_FILE_PICKER: PASS/);
  return mode==='cancel'?null:stdout.trim().split(/\r?\n/).at(-1);
}
