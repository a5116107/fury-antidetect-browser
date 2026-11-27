# SPDX-License-Identifier: AGPL-3.0-or-later
# Shared native accessibility/capture helpers for the two Windows UI verifiers.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FuryUiWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int height, uint flags);
}
'@
$process = Get-Process -Id $FuryProcessId
$deadline = [DateTime]::UtcNow.AddSeconds(20)
$handle = [IntPtr]::Zero
while ([DateTime]::UtcNow -lt $deadline) {
    $process.Refresh()
    if ($process.HasExited) { throw 'Fury exited before creating a window' }
    $handle = $process.MainWindowHandle
    # IntPtr.Zero is a value-type object and is truthy in PowerShell.
    # Boolean negation skipped the startup wait and lost the draft restore.
    if ($handle -ne [IntPtr]::Zero) { break }
    Start-Sleep -Milliseconds 200
}
if ($handle -eq [IntPtr]::Zero) { throw 'Fury window did not open' }
$window = [System.Windows.Automation.AutomationElement]::FromHandle($handle)
$scope = [System.Windows.Automation.TreeScope]::Descendants

function Get-FuryWindowBounds {
    $process.Refresh()
    $r=[FuryUiWindow+Rect]::new()
    if (![FuryUiWindow]::GetWindowRect($process.MainWindowHandle,[ref]$r) -or $r.Right -le $r.Left -or $r.Bottom -le $r.Top) { throw 'Native Fury window bounds are not ready' }
    # UIA can retain an empty/infinite rectangle after a WebView navigation or
    # theme transition. Read native geometry for resizing, not that stale node.
    [pscustomobject]@{Left=$r.Left;Top=$r.Top;Right=$r.Right;Bottom=$r.Bottom;Width=$r.Right-$r.Left;Height=$r.Bottom-$r.Top}
}

function Find-Control([string]$Property, [string]$Value, [string]$Type = '') {
    $script:window = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
    $key = if ($Property -eq 'id') { [System.Windows.Automation.AutomationElement]::AutomationIdProperty } else { [System.Windows.Automation.AutomationElement]::NameProperty }
    $matches = $window.FindAll($scope, [System.Windows.Automation.PropertyCondition]::new($key, $Value))
    foreach ($item in $matches) {
        if (!$Type -or $item.Current.ControlType.ProgrammaticName -eq "ControlType.$Type") { return $item }
    }
    return $null
}
function Require-Control([string]$Property, [string]$Value, [string]$Type = '') {
    $item = Find-Control $Property $Value $Type
    if (!$item) { throw "Missing UI control: $Value" }
    return $item
}
function Invoke-Control([string]$Name, [string]$Type = 'Button') {
    $item = Require-Control name $Name $Type
    if ($Type -eq 'TabItem') {
        ([System.Windows.Automation.SelectionItemPattern]$item.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)).Select()
    } else {
        ([System.Windows.Automation.InvokePattern]$item.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)).Invoke()
    }
}
function Set-Value([string]$Id, [string]$Value) {
    $item = Require-Control id $Id
    ([System.Windows.Automation.ValuePattern]$item.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)).SetValue($Value)
}
function Read-Value([string]$Id) {
    $item = Require-Control id $Id
    return ([System.Windows.Automation.ValuePattern]$item.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)).Current.Value
}
function Wait-Ui([scriptblock]$Ready, [string]$Description) {
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    while ([DateTime]::UtcNow -lt $deadline) {
        if (& $Ready) { return }
        Start-Sleep -Milliseconds 150
    }
    throw "UI did not become ready: $Description"
}
function Has-Text([string]$Prefix) {
    # Table cells expose a combined DataItem name in WebView2, not necessarily
    # a Text child. Read the accessibility tree rather than assuming DOM roles.
    $script:window = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
    $texts = $window.FindAll($scope, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $texts) {
        # WebView2 may remove a table text node between enumeration and read.
        $name = $item.Current.Name
        if ($name -and $name.Contains($Prefix)) { return $true }
    }
    return $false
}
