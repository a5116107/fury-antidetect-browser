# SPDX-License-Identifier: AGPL-3.0-or-later
# Only used by verify-proxy-import.py in its isolated FURY_HOME and local proxies.
param([Parameter(Mandatory)][int]$FuryProcessId,
      [Parameter(Mandatory)][string]$Fixture,
      [Parameter(Mandatory)][string]$Checker)
. "$PSScriptRoot/windows-ui.ps1"
trap {
    [Console]::Error.WriteLine($_.ScriptStackTrace)
    throw $_.Exception
}
if (!$env:FURY_HOME -or !(Split-Path -Leaf $env:FURY_HOME).StartsWith('fury-proxy-import-')) { throw 'Expected task-owned fixture data directory' }
Wait-Ui { $null -ne (Find-Control name '代理' Button) } 'application sidebar'
Invoke-Control '代理'
Wait-Ui { $null -ne (Find-Control name '批量导入与检测代理' Button) } 'batch import entry'
Invoke-Control '批量导入与检测代理'
Wait-Ui { $null -ne (Find-Control id pp-text) } 'batch import dialog'
$combo = Require-Control id bi-checker
([System.Windows.Automation.ExpandCollapsePattern]$combo.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern)).Expand()
Wait-Ui { $null -ne (Find-Control name '自定义 HTTP(S) 渠道' ListItem) } 'custom checker option'
$option = Require-Control name '自定义 HTTP(S) 渠道' ListItem
([System.Windows.Automation.SelectionItemPattern]$option.GetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern)).Select()
Wait-Ui { $null -ne (Find-Control id bi-custom) } 'custom checker field'
Set-Value bi-custom $Checker
Set-Value pp-text ([System.IO.File]::ReadAllText($Fixture))
Wait-Ui { Has-Text '已选 2 · 有效 2 · 格式错误 1' } 'automatic mixed-format preview'
'PASS native mixed-format paste automatically previews valid, duplicate and malformed rows'
Invoke-Control '检测选中（2）'
Wait-Ui { Has-Text '203.0.113.42 · SG · Fixture City · Asia/Singapore' } 'two-hop check result'
Wait-Ui { (Require-Control name '导入选中（2）' Button).Current.IsEnabled } 'check queue completion'
if (!(Has-Text 'http') -or !(Has-Text 'socks5')) { throw 'Detected protocols are missing from the preview' }
'PASS native batch check shows automatic HTTP/SOCKS5 protocols and the final IP/location/timezone'
Set-Value bi-custom ($Checker.Replace('/json','/limited'))
Wait-Ui { $b=Find-Control name '检测选中（2）' Button; $b -and $b.Current.IsEnabled } 'checker error fixture preview'
Invoke-Control '检测选中（2）'
Wait-Ui { Has-Text '代理已连通 · IP 查询渠道限流（HTTP 429）' } 'compact checker-quota status'
Wait-Ui { (Require-Control name '导入选中（2）' Button).Current.IsEnabled } 'quota check completion'
'PASS native checker quota failure remains proxy-connected and uses a compact localized status'
Set-Value bi-custom $Checker
Wait-Ui { $b=Find-Control name '检测选中（2）' Button; $b -and $b.Current.IsEnabled } 'original checker restored'
Invoke-Control '检测选中（2）'
Wait-Ui { Has-Text '203.0.113.42 · SG · Fixture City · Asia/Singapore' } 'restored successful checker'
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
$original=$window.Current.BoundingRectangle
$client=[FuryUiWindow+Rect]::new()
if (![FuryUiWindow]::GetClientRect($process.MainWindowHandle,[ref]$client)) { throw 'Client rectangle lookup failed' }
$scale=[FuryUiWindow]::GetDpiForWindow($process.MainWindowHandle)/96.0
$width=[int][Math]::Ceiling(900*$scale+$original.Width-($client.Right-$client.Left))
try {
    if (![FuryUiWindow]::SetWindowPos($process.MainWindowHandle,[IntPtr]::Zero,0,0,$width,[int]$original.Height,6)) { throw 'Minimum-width resize failed' }
    Start-Sleep -Milliseconds 250
    $bounds=$window.Current.BoundingRectangle
    foreach($id in @('pp-text','bi-protocol','bi-checker','bi-custom','pp-prefix')) {
        $item=Require-Control id $id
        $r=$item.Current.BoundingRectangle
        if (!$item.Current.Name -or $r.Left -lt $bounds.Left -or $r.Right -gt $bounds.Right) { throw "Unlabelled or overflowing batch control: $id" }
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
Invoke-Control '完成'
Wait-Ui { $null -eq (Find-Control id pp-text) } 'return to the sole proxy inventory'
'PROXY_IMPORT_UI: PASS (native Windows controls, isolated fixtures)'
