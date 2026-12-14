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
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new()
. "$PSScriptRoot/windows-ui.ps1"
if (!(Find-Control id front-proxy-host)) { Invoke-Control '设置'; Invoke-Control '网络连接' TabItem }
Wait-Ui { $null -ne (Find-Control id front-proxy-host) } 'front settings'
$beforeRead = Read-Value front-proxy-port
Invoke-Control '读取系统代理'
Wait-Ui { $read = Find-Control name '读取系统代理' Button; $read -and $read.Current.IsEnabled } 'system discovery completes'
if ((Read-Value front-proxy-port) -ne $beforeRead) { throw 'Discovery changed the draft without selecting an entry' }
'PASS native system discovery is read-only and leaves the draft unchanged'
Set-Value front-proxy-port '0'
Wait-Ui { !(Require-Control name '保存前置代理' Button).Current.IsEnabled } 'invalid port disables save'
'PASS UI rejects invalid port before saving'
Set-Value front-proxy-host '127.0.0.1'
Set-Value front-proxy-port ([string]$FrontPort)
$enabled = Require-Control name '在本机启用前置代理' CheckBox
$toggle = [System.Windows.Automation.TogglePattern]$enabled.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::Off) { $toggle.Toggle() }
Invoke-Control '测试前置代理'
Wait-Ui { (Has-Text '前置入口 IP 已验证') -or (Has-Text '入口有响应 · IP 查询受限') } 'front-hop test result'
if ($ExpectCheckerRejection) {
    if (!(Has-Text '入口有响应 · IP 查询受限') -or (Has-Text '前置入口 IP 已验证')) { throw 'Expected checker rejection was not displayed' }
    'PASS UI reports the observed IP-checker rejection without displaying a connected verdict'
} else {
    if (!(Has-Text '前置入口 IP 已验证')) { throw 'The front-hop connection test failed' }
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
Wait-Ui { $null -ne (Find-Control name 'Fury 启动时及之后每 6 小时检查更新' CheckBox) } 'update preference'
$auto = Require-Control name 'Fury 启动时及之后每 6 小时检查更新' CheckBox
$toggle = [System.Windows.Automation.TogglePattern]$auto.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) { $toggle.Toggle() }
Invoke-Control '网络连接' TabItem
Wait-Ui { $null -ne (Find-Control id front-proxy-host) } 'reopened settings'
if ((Read-Value front-proxy-host) -ne '127.0.0.1' -or (Read-Value front-proxy-port) -ne [string]$FrontPort) { throw 'Saved values did not reload' }
'PASS saved settings reload after switching tabs; official update checks disabled'

$original = Get-FuryWindowBounds
$client = [FuryUiWindow+Rect]::new()
if (![FuryUiWindow]::GetClientRect($process.MainWindowHandle, [ref]$client)) { throw 'Client size lookup failed' }
$scale = [FuryUiWindow]::GetDpiForWindow($process.MainWindowHandle) / 96.0
$minWidth = [int][Math]::Ceiling(900 * $scale + $original.Width - ($client.Right - $client.Left))
$minHeight = [int][Math]::Ceiling(560 * $scale + $original.Height - ($client.Bottom - $client.Top))
try {
    if (![FuryUiWindow]::SetWindowPos($process.MainWindowHandle, [IntPtr]::Zero, 0, 0, $minWidth, $minHeight, 6)) { throw 'Window resize failed' }
    Start-Sleep -Milliseconds 250
    $bounds = Get-FuryWindowBounds
    foreach ($id in @('front-proxy-kind', 'front-proxy-host', 'front-proxy-port')) {
        $item = Require-Control id $id
        $r = $item.Current.BoundingRectangle
        if (!$item.Current.Name -or $r.Left -lt $bounds.Left -or $r.Right -gt $bounds.Right) { throw "Unlabelled or overflowing form control: $id" }
    }
    $port = Require-Control id front-proxy-port
    $scroll = $null
    if ($port.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
        $scroll.ScrollIntoView()
    }
    $port.SetFocus()
    Wait-Ui { (Require-Control id front-proxy-port).Current.HasKeyboardFocus } 'native keyboard focus after resize'
    if ((Require-Control name '保存前置代理' Button).Current.IsOffscreen) { throw 'Save action is hidden at minimum height' }
    'PASS native 900x560 CSS viewport: labeled inputs, keyboard focus and reachable save action'
    Start-Sleep -Milliseconds 250
    $r = Get-FuryWindowBounds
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
} finally {
    $null = [FuryUiWindow]::SetWindowPos($process.MainWindowHandle, [IntPtr]::Zero, 0, 0, [int]$original.Width, [int]$original.Height, 6)
}
'FRONT_PROXY_UI: PASS (Windows native accessibility; no CDP operations)'
