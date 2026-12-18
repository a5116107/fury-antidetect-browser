// SPDX-License-Identifier: AGPL-3.0-or-later
// Ordinary controls in the actual packaged WebView; files and browser readback
// are supplied by verify-extension-install.py's isolated profile.
import assert from 'node:assert/strict';
import {verifyEntry} from './cookie-native.mjs';
import {cpSync, existsSync, mkdirSync, readFileSync, readdirSync, unlinkSync, writeFileSync} from 'node:fs';
import {homedir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium} = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width] = process.argv.slice(2), browser = await chromium.connectOverCDP(endpoint), page = browser.contexts()[0].pages()[0];
const home = process.env.FURY_COOKIE_EXPORT_HOME, errors = [], failed = [];
assert.ok(home, 'Exact owned fixture directory supplied by the native harness');
page.on('pageerror', e => errors.push(e.message));
page.on('console', m => {if(m.type() === 'error') errors.push(m.text())});
page.on('requestfailed', r => failed.push(r.failure()?.errorText));
const button = name => page.getByRole('button', {name,exact:true});
const wait = async (test, label) => {const end = Date.now()+15000; while(Date.now()<end){if(await test()) return; await page.waitForTimeout(80)} assert.fail(label)};
const roots = join(home,'profiles',id,'Fury Extensions');
const extension = readdirSync(roots).find(name => /^[a-p]{32}$/.test(name));
const manifest = join(roots,extension,'manifest.json');
const readVersion = () => JSON.parse(readFileSync(manifest,'utf8')).version;
try {
  if (existsSync(join(home,'embedded-index.html'))) process.env.FURY_WORKSPACE_INDEX = join(home,'embedded-index.html');
  await verifyEntry(page);
  await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
  await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
  await button(width === '900' ? '深色' : '浅色').click();
  await button('完成').click();
  await page.locator('#profile-search').fill('Extension update fixture');
  const row = page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:'Extension update fixture',exact:true})});
  await row.getByRole('button',{name:'扩展与磁盘',exact:true}).click();
  const dialog = page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'扩展与磁盘 — Extension update fixture',exact:true})});
  const add = dialog.getByRole('button',{name:'添加 .crx 或 .zip…',exact:true});
  await wait(() => add.isEnabled(),'Stopped environment permits normal package selection');
  const pick = async name => {
    const selected = page.waitForEvent('filechooser');
    await add.focus();
    await page.keyboard.press('Enter');
    await (await selected).setFiles(join(home,name));
  };
  await pick('extension-valid.zip');
  await wait(() => readVersion() === '4','Actual native import persisted version 4');
  await wait(() => dialog.locator('table.plain').innerText().then(text => text.includes('4')),'Actual installed list refreshed');
  await wait(() => add.isEnabled(),'Import completes and remains usable');
  const original = readFileSync(manifest);
  await pick('extension-invalid.zip');
  await dialog.locator('p.error').waitFor();
  await wait(() => add.isEnabled(),'Refused package leaves import usable');
  assert.deepEqual(readFileSync(manifest), original, 'Failed UI import preserves the installed manifest');
  assert.equal(readVersion(),'4');
  await dialog.getByRole('button',{name:'关闭',exact:true}).click();
  await row.getByRole('button',{name:'启动并切换',exact:true}).click();
  await row.getByRole('button',{name:'停止',exact:true}).waitFor({timeout:30000});
  await row.getByRole('button',{name:'扩展与磁盘',exact:true}).click();
  await wait(() => add.isDisabled(),'Actual running state disables package writes');
  assert.equal(await dialog.getByRole('button',{name:'添加文件夹…',exact:true}).isDisabled(),true);
  assert.equal(await dialog.getByRole('button',{name:'移除',exact:true}).isDisabled(),true);
  assert.equal(await dialog.getByRole('button',{name:'关闭',exact:true}).isEnabled(),true);
  await dialog.getByText('请先正常关闭此环境，再添加、更新或移除扩展；现有网页不会被自动关闭。',{exact:true}).waitFor();
  assert.deepEqual(readFileSync(manifest),original);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth),false);
  await page.screenshot({path:resolve(`dist-win/extension-update-native-${width}.png`)});
  await dialog.getByRole('button',{name:'关闭',exact:true}).focus();
  await page.keyboard.press('Enter');
  await row.getByRole('button',{name:'停止',exact:true}).click();
  await row.getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:30000});
  await row.getByRole('button',{name:'扩展与磁盘',exact:true}).click();
  await wait(() => add.isEnabled(),'Normal stop re-enables extension changes without reopening the manager');
  // A real out-of-band launch/stop can happen through automation while this
  // modal stays open. Its running state must follow the current profile list,
  // not the snapshot captured when the dialog first opened.
  const invoke = (command,args) => page.evaluate(([c,a]) => window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
  await invoke('launch',{profileId:id,force:false,origin:'local',diagnostics:false});
  await wait(() => add.isDisabled(),'Open extension modal follows an actual external launch without being reopened');
  await invoke('stop',{profileId:id,origin:'local'});
  await wait(() => add.isEnabled(),'Open extension modal follows an actual external stop without being reopened');
  await dialog.getByRole('button',{name:'关闭',exact:true}).click();
  if (existsSync(join(home,'extension-gecko.json'))) {
    const gecko = JSON.parse(readFileSync(join(home,'extension-gecko.json'),'utf8'));
    assert.match(gecko.id,/^[0-9a-f-]{36}$/);
    assert.equal(gecko.extension,extension);
    const assigned = join(home,'profiles',gecko.id,'Fury Extensions',extension);
    if (!existsSync(assigned)) cpSync(join(roots,extension),assigned,{recursive:true});
    const saved = readFileSync(join(assigned,'manifest.json'));
    const boundary = 'Chromium 扩展仅适用于 Chromium 环境；Firefox 环境如有旧分配，请先移除后再打开。';
    await page.locator('#profile-search').fill('Firefox extension fixture');
    const firefox = page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:'Firefox extension fixture',exact:true})});
    await firefox.getByRole('button',{name:'扩展与磁盘',exact:true}).click();
    const manager = page.getByRole('dialog');
    await manager.getByText(boundary,{exact:true}).waitFor();
    assert.equal(await manager.getByRole('button',{name:'添加 .crx 或 .zip…',exact:true}).isDisabled(),true);
    assert.equal(await manager.getByRole('button',{name:'添加文件夹…',exact:true}).isDisabled(),true);
    assert.equal(await manager.getByRole('button',{name:'移除',exact:true}).isEnabled(),true);
    assert.deepEqual(readFileSync(join(assigned,'manifest.json')),saved);
    await page.screenshot({path:resolve(`dist-win/gecko-extension-native-${width}.png`)});
    await manager.getByRole('button',{name:'关闭',exact:true}).focus();
    await page.keyboard.press('Enter');
    await firefox.getByRole('button',{name:'编辑',exact:true}).click();
    const editor = page.getByRole('dialog');
    await editor.getByRole('tab',{name:'扩展',exact:true}).click();
    await editor.getByText(boundary,{exact:true}).waitFor();
    for (const control of await editor.getByRole('combobox').all()) assert.equal(await control.isDisabled(),true);
    for (const control of await editor.getByRole('button',{name:/^(添加|添加 \.crx 或 \.zip…|添加文件夹…)$/}).all()) assert.equal(await control.isDisabled(),true);
    const remove = editor.getByRole('button',{name:'移除',exact:true});
    await wait(() => remove.isEnabled(),'Legacy Firefox assignment stays removable');
    await remove.focus();
    await page.keyboard.press('Enter');
    await wait(() => !existsSync(assigned),'Keyboard removal really reclaims the incompatible assignment');
    await editor.getByRole('button',{name:'取消',exact:true}).click();
    await firefox.getByRole('button',{name:'启动并切换',exact:true}).focus();
    await page.keyboard.press('Enter');
    await firefox.getByRole('button',{name:'停止',exact:true}).waitFor({timeout:30000});
    await firefox.getByRole('button',{name:'停止',exact:true}).click();
    await firefox.getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:30000});
    await button('扩展').click();
    await button('向环境添加 .crx、.zip 或文件夹…').click();
    assert.equal(await page.getByRole('checkbox',{name:'Firefox extension fixture',exact:true}).count(),0);
    assert.equal(await page.getByRole('checkbox',{name:'Extension update fixture',exact:true}).isChecked(),true);
    await page.getByText(boundary,{exact:true}).waitFor();
    await button('取消').click();
    await page.reload();
    await page.locator('#profile-search').waitFor();
    assert.equal(existsSync(assigned),false);
    console.log(`GECKO_EXTENSION_NATIVE_${width}: PASS (actual manager/editor/global picker; file/folder/store/copy disabled or excluded; old assignment keyboard removal; normal Firefox open/close; theme and current embedded UI)`);
  }
  if (existsSync(join(home,'extension-copy.json'))) {
    const copy = JSON.parse(readFileSync(join(home,'extension-copy.json'),'utf8'));
    const invoke = (command,args) => page.evaluate(([c,a]) => window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
    await invoke('install_extension',{profileId:copy.target,packageB64:copy.original_package});
    await button('扩展').click();
    const extensionRow = page.locator('tr').filter({has:page.getByText(copy.extension,{exact:true})});
    const targetManifest = join(home,'profiles',copy.target,'Fury Extensions',copy.extension,'manifest.json');
    const version = () => JSON.parse(readFileSync(targetManifest,'utf8')).version;
    const syncParent = join(home,'profiles',copy.target,'Default','Sync Extension Settings');
    mkdirSync(syncParent,{recursive:true});
    const invalidState = join(syncParent,copy.extension);
    const original = readFileSync(targetManifest);
    writeFileSync(invalidState,'NATIVE STATE PRESERVED');
    const choose = async () => {
      await extensionRow.getByRole('button',{name:'连同登录状态复制…',exact:true}).click();
      const picker = page.locator('.notice').filter({has:page.getByRole('combobox')});
      await picker.getByRole('combobox').selectOption(copy.source);
      await picker.getByRole('button',{name:'无',exact:true}).click();
      await picker.getByRole('checkbox',{name:'Extension copy target',exact:true}).check();
      const confirm = picker.getByRole('button',{name:/^将 Extension copy fixture 复制到 1 个环境$/});
      await confirm.focus();await page.keyboard.press('Enter');
    };
    try {
      await choose();
      await page.getByText(/Extension copy fixture：已连同登录状态复制到 0 个环境。/).waitFor();
      assert.deepEqual(readFileSync(targetManifest),original);
      assert.equal(readFileSync(invalidState,'utf8'),'NATIVE STATE PRESERVED');
    } finally {unlinkSync(invalidState)}
    await choose();
    await page.getByText(/Extension copy fixture：已连同登录状态复制到 1 个环境。/).waitFor();
    await wait(() => version()==='2','Normal native copy publishes the source version');
    assert.equal(readdirSync(join(home,'profiles',copy.target,'Fury Extensions')).some(name=>name.startsWith('.fury-install-')),false);
    await page.screenshot({path:resolve(`dist-win/extension-copy-native-${width}.png`)});
    await page.reload();await page.locator('#profile-search').waitFor();
    console.log(`EXTENSION_COPY_NATIVE_${width}: PASS (normal copy controls/source/one selected target; keyboard confirmation; failed batch preserves manifest/state; retry succeeds; no transaction residue)`);
  }
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  console.log(`EXTENSION_NATIVE_${width}: PASS (current packaged entry; keyboard file picker; real import/readback; corrupt import preserves version; running protection and actionable message; close remains usable; normal and external start/stop update the open modal; theme/no overflow; page/console/network errors=0)`);
} catch(error) {
  await page.screenshot({path:resolve('dist-win/extension-update-native-failed.png')});
  throw error;
} finally {await browser.close()}
