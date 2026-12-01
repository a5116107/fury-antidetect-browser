# SPDX-License-Identifier: AGPL-3.0-or-later
# Only used by verify-proxy-import.py in its isolated FURY_HOME and local proxies.
param([Parameter(Mandatory)][int]$FuryProcessId,
      [Parameter(Mandatory)][string]$Fixture,
      [Parameter(Mandatory)][string]$Checker,
      [switch]$ResumeCloseTest)
. "$PSScriptRoot/windows-ui.ps1"
trap {
    [Console]::Error.WriteLine($_.ScriptStackTrace)
    if ($env:FURY_FIXTURE_CDP) { & node tools/verify-proxy-batch.mjs --cdp $env:FURY_FIXTURE_CDP --diagnose-ui }
    throw $_.Exception
}
if (!$env:FURY_HOME -or !(Split-Path -Leaf $env:FURY_HOME).StartsWith('fury-proxy-import-')) { throw 'Expected task-owned fixture data directory' }
Wait-Ui { $null -ne (Find-Control name '代理' Button) } 'application sidebar'
Invoke-Control '代理'
Wait-Ui { $null -ne (Find-Control name '批量导入与检测代理' Button) } 'batch import entry'
Invoke-Control '批量导入与检测代理'
Wait-Ui { $null -ne (Find-Control id pp-text) } 'batch import dialog'
if ($ResumeCloseTest) {
    Wait-Ui { Has-Text '已恢复上次未导入的内容' } 'native-window draft restore'
    if ((Read-Value pp-text) -ne 'unfinished-draft:PORT:USER:PASS') { throw 'Native close lost the latest input' }
    if ((Read-Value pp-prefix) -ne '窗口关闭恢复') { throw 'Native close lost draft settings' }
    'PASS native application close/restart restores the latest unsaved draft and settings'
    Invoke-Control '丢弃草稿'
    Wait-Ui { $null -ne (Find-Control id ask-confirm) } 'final draft discard'
    $confirm=Require-Control id ask-confirm
    ([System.Windows.Automation.InvokePattern]$confirm.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)).Invoke()
    Wait-Ui { $null -eq (Find-Control id pp-text) } 'final draft cleared'
    if (!$process.CloseMainWindow()) { throw 'Final fixture window close failed' }
    exit 0
}

Wait-Ui { (Require-Control id bi-checker).Current.IsEnabled } 'encrypted draft load before editing'
& node tools/verify-proxy-batch.mjs --cdp $env:FURY_FIXTURE_CDP --choose-checker bi-checker
if ($LASTEXITCODE -ne 0) { throw 'Scoped import checker selection failed' }
Wait-Ui { $null -ne (Find-Control id bi-checker-url) } 'custom checker field'
Set-Value bi-checker-url $Checker
Set-Value pp-text ([System.IO.File]::ReadAllText($Fixture))
Wait-Ui { Has-Text '已选 2 · 有效 2 · 格式错误 1' } 'automatic mixed-format preview'
'PASS native mixed-format paste automatically previews valid, duplicate and malformed rows'
$second=Require-Control name '选择第 2 行' CheckBox
([System.Windows.Automation.TogglePattern]$second.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)).Toggle()
Wait-Ui { Has-Text '已选 1 · 有效 2 · 格式错误 1' } 'one selected row'
Set-Value bi-checker-url ($Checker.Replace('/json','/limited'))
Wait-Ui { Has-Text '已选 1 · 有效 2 · 格式错误 1' } 'checker switch preserves selection'
Invoke-Control '保留草稿并关闭'
Wait-Ui { $null -eq (Find-Control id pp-text) } 'encrypted keep-and-close'
Invoke-Control '批量导入与检测代理'
Wait-Ui { Has-Text '已恢复上次未导入的内容' } 'encrypted draft restoration'
Wait-Ui { Has-Text '已选 1 · 有效 2 · 格式错误 1' } 'restored row selection'
if ((Read-Value pp-text).Replace("`r`n","`n") -ne [System.IO.File]::ReadAllText($Fixture).Replace("`r`n","`n")) { throw 'Draft text changed on reopen' }
$second=Require-Control name '选择第 2 行' CheckBox
([System.Windows.Automation.TogglePattern]$second.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)).Toggle()
Set-Value bi-checker-url $Checker
Wait-Ui { Has-Text '已选 2 · 有效 2 · 格式错误 1' } 'restore both selected rows'
'PASS native checker changes preserve selection; encrypted close/reopen restores exact text and selection'

Invoke-Control '检测选中（2）'
Wait-Ui { (Has-Text '203.0.113.42') -and (Has-Text 'Fixture City') -and (Has-Text 'Asia/Singapore') } 'two-hop check result'
Wait-Ui { (Require-Control name '导入选中（2）' Button).Current.IsEnabled } 'check queue completion'
if (!(Has-Text 'http') -or !(Has-Text 'socks5')) { throw 'Detected protocols are missing from the preview' }
'PASS native batch check shows automatic HTTP/SOCKS5 protocols and the final IP/location/timezone'
Set-Value bi-checker-url ($Checker.Replace('/json','/limited'))
Wait-Ui { $b=Find-Control name '检测选中（2）' Button; $b -and $b.Current.IsEnabled } 'checker error fixture preview'
Invoke-Control '检测选中（2）'
Wait-Ui { Has-Text '代理已连通 · IP 查询渠道限流（HTTP 429）' } 'compact checker-quota status'
Wait-Ui { (Require-Control name '导入选中（2）' Button).Current.IsEnabled } 'quota check completion'
'PASS native checker quota failure remains proxy-connected and uses a compact localized status'
Set-Value bi-checker-url $Checker
Wait-Ui { $b=Find-Control name '检测选中（2）' Button; $b -and $b.Current.IsEnabled } 'original checker restored'
Invoke-Control '检测选中（2）'
Wait-Ui { (Has-Text '203.0.113.42') -and (Has-Text 'Fixture City') -and (Has-Text 'Asia/Singapore') } 'restored successful checker'
Wait-Ui { (Require-Control name '导入选中（2）' Button).Current.IsEnabled } 'restored check completion'
Invoke-Control '导入选中（2）'
Wait-Ui { Has-Text '已导入 2 · 重复跳过 0 · 失败 0' } 'selected import result'
@'
import os,runpy
from pathlib import Path
m=runpy.run_path('tools/verify-front-proxy.py')
a=m['Agent'](Path('.'),Path('.'),Path(os.environ['FURY_HOME']))
rows=[p for p in a.call('proxies.list') if p.get('username')=='ui-user']
assert len(rows)==2 and {p['kind'] for p in rows}=={'http','socks5'}
assert all(p['checker_url']=='http://check.invalid/json' for p in rows)
print('PASS native import independently reads two correctly typed proxies from the isolated agent')
'@ | python -
if ($LASTEXITCODE -ne 0) { throw 'Independent import read failed' }
$original=Get-FuryWindowBounds
$client=[FuryUiWindow+Rect]::new()
if (![FuryUiWindow]::GetClientRect($process.MainWindowHandle,[ref]$client)) { throw 'Client rectangle lookup failed' }
$scale=[FuryUiWindow]::GetDpiForWindow($process.MainWindowHandle)/96.0
$width=[int][Math]::Ceiling(900*$scale+$original.Width-($client.Right-$client.Left))
try {
    if (![FuryUiWindow]::SetWindowPos($process.MainWindowHandle,[IntPtr]::Zero,0,0,$width,[int]$original.Height,6)) { throw 'Minimum-width resize failed' }
    foreach($id in @('pp-text','bi-protocol','bi-checker','bi-checker-url','pp-prefix')) {
        Wait-Ui {
            $item=Find-Control id $id
            if (!$item -or !$item.Current.Name) { return $false }
            $bounds=Get-FuryWindowBounds
            $r=$item.Current.BoundingRectangle
            $r.Width -gt 0 -and $r.Left -ge $bounds.Left -and $r.Right -le $bounds.Right
        } "labelled in-viewport batch control after native resize: $id"
    }
    $field=Require-Control id pp-prefix
    $field.SetFocus()
    Wait-Ui { (Require-Control id pp-prefix).Current.HasKeyboardFocus } 'batch form accessibility focus'
    'PASS native import controls have accessible labels/focus and fit the 900-CSS-pixel minimum width'
} finally {
    $null=[FuryUiWindow]::SetWindowPos($process.MainWindowHandle,[IntPtr]::Zero,0,0,[int]$original.Width,[int]$original.Height,6)
}
Start-Sleep -Milliseconds 200
$r = $window.Current.BoundingRectangle
$bitmap = [System.Drawing.Bitmap]::new([int]$r.Width,[int]$r.Height)
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
try {
    $dc=$graphics.GetHdc()
    try { $ok=[FuryUiWindow]::PrintWindow($process.MainWindowHandle,$dc,2) } finally { $graphics.ReleaseHdc($dc) }
    if (!$ok) { throw 'UI capture failed' }
    $bitmap.Save([System.IO.Path]::GetFullPath('dist-win/proxy-import-ui.png'))
} finally { $graphics.Dispose(); $bitmap.Dispose() }
Invoke-Control '保留草稿并关闭'
Wait-Ui { $null -eq (Find-Control id pp-text) } 'return to the sole proxy inventory'

# Explicit discard is distinct from ordinary close, and never deletes saved records.
Invoke-Control '批量导入与检测代理'
Wait-Ui { Has-Text '已恢复上次未导入的内容' } 'remaining-row draft restoration'
Wait-Ui { Has-Text '已存在于代理列表' } 'existing normalized proxy preview'
Invoke-Control '丢弃草稿'
Wait-Ui { $null -ne (Find-Control id ask-confirm) } 'discard confirmation'
$confirm=Require-Control id ask-confirm
([System.Windows.Automation.InvokePattern]$confirm.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)).Invoke()
Wait-Ui { $null -eq (Find-Control id pp-text) } 'discard completes'
Invoke-Control '批量导入与检测代理'
Wait-Ui { $t=Find-Control id pp-text; $t -and $t.Current.IsEnabled } 'empty new draft'
if ((Read-Value pp-text).Length -ne 0) { throw 'Discarded draft was resurrected' }
Invoke-Control '取消'
'PASS native discard clears only draft and does not resurrect handled imports'

Set-Value proxy-search 'does-not-exist.invalid'
Wait-Ui { Has-Text '没有符合筛选条件的代理' } 'filtered empty state'
Invoke-Control '清除筛选'
Wait-Ui { Has-Text '当前显示 6 / 共 6 条' } 'full inventory after reset'
Set-Value proxy-search 'socks.exit.invalid'
Wait-Ui { Has-Text '当前显示 2 / 共 6 条' } 'gateway filter'
$select=Require-Control name '选择当前可见代理' CheckBox
([System.Windows.Automation.TogglePattern]$select.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)).Toggle()
Wait-Ui { Has-Text '已选 2 条' } 'visible selection'
& node tools/verify-proxy-batch.mjs --cdp $env:FURY_FIXTURE_CDP --choose-checker proxy-checker
if ($LASTEXITCODE -ne 0) { throw 'Scoped inventory checker selection failed' }
Wait-Ui { $null -ne (Find-Control id proxy-checker-url) } 'inventory custom URL'
Set-Value proxy-checker-url $Checker
Invoke-Control '检测选中（2）'
Wait-Ui { Has-Text '已完成 2 / 2' } 'scoped batch completion'
Wait-Ui { Has-Text '检测时间：' } 'persisted check timestamp'
Set-Value proxy-search 'http.exit.invalid'
Wait-Ui { Has-Text '当前显示 3 / 共 6 条 · 已选 0 条' } 'filter change clears selection'
'PASS native inventory filters/selection stay scoped; bulk results expose completion and check time'
Set-Value proxy-search ''

Invoke-Control '新建代理'
Wait-Ui { $null -ne (Find-Control id f-host) } 'single proxy form'
Set-Value f-host 'fixture.invalid'
Set-Value f-port '65536'
if ((Require-Control id proxy-form-save).Current.IsEnabled) { throw 'Out-of-range port was accepted' }
Invoke-Control '取消'
Wait-Ui { $null -ne (Find-Control id ask-confirm) } 'unsaved form confirmation'
$confirm=Require-Control id ask-confirm
([System.Windows.Automation.InvokePattern]$confirm.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)).Invoke()
Wait-Ui { $null -eq (Find-Control id f-host) } 'discard form changes'
'PASS native single-proxy form validates port bounds and confirms unsaved close'

# Native WebView DOM/keyboard/overflow and runtime-error evidence through its own CDP.
if ($env:FURY_FIXTURE_CDP) {
    $cdp=[int]$env:FURY_FIXTURE_CDP
    & node tools/verify-proxy-batch.mjs --cdp $cdp
    if ($LASTEXITCODE -ne 0) { throw 'Native WebView DOM/keyboard verification failed' }
    $original=Get-FuryWindowBounds
    $client=[FuryUiWindow+Rect]::new()
    if (![FuryUiWindow]::GetClientRect($process.MainWindowHandle,[ref]$client)) { throw 'Visual client rectangle lookup failed' }
    $scale=[FuryUiWindow]::GetDpiForWindow($process.MainWindowHandle)/96.0
    $borderWidth=$original.Width-($client.Right-$client.Left)
    $borderHeight=$original.Height-($client.Bottom-$client.Top)
    try {
        foreach($size in @(@(1280,800,'desktop'),@(900,560,'minimum'))) {
            $process.Refresh()
            if ($process.HasExited) { throw "Native fixture exited before $($size[2]) resize, exit $($process.ExitCode)" }
            $width=[int][Math]::Ceiling($size[0]*$scale+$borderWidth)
            $height=[int][Math]::Ceiling($size[1]*$scale+$borderHeight)
            if (![FuryUiWindow]::SetWindowPos($process.MainWindowHandle,[IntPtr]::Zero,0,0,$width,$height,6)) { throw 'Native visual resize failed' }
            & node tools/verify-proxy-batch.mjs --cdp $cdp --layout-only $size[2]
            if ($LASTEXITCODE -ne 0) { throw 'Native responsive design verification failed' }
        }
    } finally { $process.Refresh();if (!$process.HasExited) { $null=[FuryUiWindow]::SetWindowPos($process.MainWindowHandle,[IntPtr]::Zero,0,0,[int]$original.Width,[int]$original.Height,6) } }
}
Invoke-Control '批量导入与检测代理'
Wait-Ui { $b=Find-Control id pp-text; $b -and $b.Current.IsEnabled } 'native-close draft input'
Set-Value pp-prefix '窗口关闭恢复'
Set-Value pp-text 'unfinished-draft:PORT:USER:PASS'
if (!$process.CloseMainWindow()) { throw 'Native window close request failed' }
'PROXY_IMPORT_UI: PASS (native Windows controls, isolated fixtures)'
