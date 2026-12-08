// SPDX-License-Identifier: AGPL-3.0-or-later
// Ordinary controls in the actual packaged WebView; files and browser readback
// are supplied by verify-extension-install.py's isolated profile.
import assert from 'node:assert/strict';
import {readFileSync, readdirSync} from 'node:fs';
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
  await page.waitForLoadState('domcontentloaded');
  const entry = readFileSync(new URL('../desktop/dist/index.html',import.meta.url),'utf8').match(/src="\/assets\/([^"]+\.js)"/)[1];
  assert.ok((await page.locator('script[type=module]').getAttribute('src')).endsWith('/assets/'+entry),'Actual current packaged frontend loaded');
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
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  console.log(`EXTENSION_NATIVE_${width}: PASS (current packaged entry; keyboard file picker; real import/readback; corrupt import preserves version; running protection and actionable message; close remains usable; normal and external start/stop update the open modal; theme/no overflow; page/console/network errors=0)`);
} catch(error) {
  await page.screenshot({path:resolve('dist-win/extension-update-native-failed.png')});
  throw error;
} finally {await browser.close()}
