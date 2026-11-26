# SPDX-License-Identifier: AGPL-3.0-or-later
# Exercises the installed Chinese-language Windows UI through accessibility.
# Changes only the explicit front endpoint and the official-update preference.
param(
    [Parameter(Mandatory)][int]$FuryProcessId,
    [ValidateRange(1, 65535)][int]$FrontPort = 10808,
    # Use only after independently verifying a response without an IP (e.g. 429).
    [switch]$ExpectCheckerRejection,
    [string]$Screenshot = 'dist-win/front-proxy-settings.png'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class FuryUiWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int height, uint flags);
}
'@
$process = Get-Process -Id $FuryProcessId
$window = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
$scope = [System.Windows.Automation.TreeScope]::Descendants

function Find-Control([string]$Property, [string]$Value, [string]$Type = '') {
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
    $texts = $window.FindAll($scope, [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text))
    foreach ($item in $texts) { if ($item.Current.Name.StartsWith($Prefix)) { return $true } }
    return $false
}
if (!(Find-Control id front-proxy-host)) { Invoke-Control '设置' }
Wait-Ui { $null -ne (Find-Control id front-proxy-host) } 'front settings'
Set-Value front-proxy-port '0'
Wait-Ui { !(Require-Control name '保存前置代理' Button).Current.IsEnabled } 'invalid port disables save'
'PASS UI rejects invalid port before saving'
Set-Value front-proxy-host '127.0.0.1'
Set-Value front-proxy-port ([string]$FrontPort)
$enabled = Require-Control name '在本机启用前置代理' CheckBox
$toggle = [System.Windows.Automation.TogglePattern]$enabled.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::Off) { $toggle.Toggle() }
Invoke-Control '测试前置代理'
Wait-Ui { (Has-Text '前置连通：') -or (Has-Text 'The front proxy did not return a valid exit IP') } 'front-hop test result'
if ($ExpectCheckerRejection) {
    if (!(Has-Text 'The front proxy did not return a valid exit IP') -or (Has-Text '前置连通：')) { throw 'Expected checker rejection was not displayed' }
    'PASS UI reports the observed IP-checker rejection without displaying a connected verdict'
} else {
    if (!(Has-Text '前置连通：')) { throw 'The front-hop connection test failed' }
    'PASS UI front-hop test reaches the current local proxy client'
}
Invoke-Control '保存前置代理'
Wait-Ui { Has-Text '已保存，后续环境启动' } 'save confirmation'
@'
import os, runpy, sys
from pathlib import Path
m = runpy.run_path('tools/verify-front-proxy.py')
home = Path(os.environ.get('FURY_HOME') or str(Path(os.environ['APPDATA']) / 'Fury'))
a = m['Agent'](Path('.'), Path('.'), home)
c = a.call('network.front_proxy.get')
assert c['enabled'] and c['host'] == '127.0.0.1' and c['port'] == int(sys.argv[1])
assert 'password' not in c
print('PASS native UI save matches independently read agent settings; password stays redacted')
'@ | python - $FrontPort
if ($LASTEXITCODE -ne 0) { throw 'Independent IPC read failed' }

Invoke-Control '关于' TabItem
Wait-Ui { $null -ne (Find-Control name 'Fury 启动时检查新版本' CheckBox) } 'update preference'
$auto = Require-Control name 'Fury 启动时检查新版本' CheckBox
$toggle = [System.Windows.Automation.TogglePattern]$auto.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) { $toggle.Toggle() }
Invoke-Control '常规' TabItem
Wait-Ui { $null -ne (Find-Control id front-proxy-host) } 'reopened settings'
if ((Read-Value front-proxy-host) -ne '127.0.0.1' -or (Read-Value front-proxy-port) -ne [string]$FrontPort) { throw 'Saved values did not reload' }
'PASS saved settings reload after switching tabs; official update checks disabled'

$original = $window.Current.BoundingRectangle
$client = [FuryUiWindow+Rect]::new()
if (![FuryUiWindow]::GetClientRect($process.MainWindowHandle, [ref]$client)) { throw 'Client size lookup failed' }
$scale = [FuryUiWindow]::GetDpiForWindow($process.MainWindowHandle) / 96.0
$minWidth = [int][Math]::Ceiling(900 * $scale + $original.Width - ($client.Right - $client.Left))
try {
    if (![FuryUiWindow]::SetWindowPos($process.MainWindowHandle, [IntPtr]::Zero, 0, 0, $minWidth, [int]$original.Height, 6)) { throw 'Window resize failed' }
    Start-Sleep -Milliseconds 250
    $bounds = $window.Current.BoundingRectangle
    foreach ($id in @('front-proxy-kind', 'front-proxy-host', 'front-proxy-port', 'front-proxy-username', 'front-proxy-password')) {
        $item = Require-Control id $id
        $r = $item.Current.BoundingRectangle
        if (!$item.Current.Name -or $r.Left -lt $bounds.Left -or $r.Right -gt $bounds.Right) { throw "Unlabelled or overflowing form control: $id" }
    }
    $port = Require-Control id front-proxy-port
    $port.SetFocus()
    if (!$port.Current.HasKeyboardFocus) { throw 'Port input does not accept accessibility focus' }
    'PASS controls have accessible labels, accept accessibility focus and fit the minimum desktop width'
} finally {
    $null = [FuryUiWindow]::SetWindowPos($process.MainWindowHandle, [IntPtr]::Zero, 0, 0, [int]$original.Width, [int]$original.Height, 6)
}
Start-Sleep -Milliseconds 250
$r = $window.Current.BoundingRectangle
$bitmap = [System.Drawing.Bitmap]::new([int]$r.Width, [int]$r.Height)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
try {
    $dc = $graphics.GetHdc()
    try { $captured = [FuryUiWindow]::PrintWindow($process.MainWindowHandle, $dc, 2) } finally { $graphics.ReleaseHdc($dc) }
    if (!$captured) { throw 'Fury window capture failed' }
    $bitmap.Save([System.IO.Path]::GetFullPath($Screenshot))
} finally {
    $graphics.Dispose()
    $bitmap.Dispose()
}
'FRONT_PROXY_UI: PASS (Windows native accessibility; no debug port)'
