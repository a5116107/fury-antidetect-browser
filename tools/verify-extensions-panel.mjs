// SPDX-License-Identifier: AGPL-3.0-or-later
// Ordinary controls in the actual packaged WebView; files and browser readback
// are supplied by verify-extension-install.py's isolated profile.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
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
const wait = async (test, label, timeout=15000) => {const end = Date.now()+timeout; while(Date.now()<end){if(await test()) return; await page.waitForTimeout(80)} assert.fail(label)};
async function prepare() {
  if (existsSync(join(home,'embedded-index.html'))) process.env.FURY_WORKSPACE_INDEX = join(home,'embedded-index.html');
  await verifyEntry(page);
  await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
  await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
  await button(width === '900' ? '深色' : '浅色').click();
  await button('完成').click();
  if (!await page.locator('#profile-search').count()) await button('环境').click();
}
if (existsSync(join(home,'gecko-extension-product.json'))) {
  try {
    await prepare();
    const fixture = JSON.parse(readFileSync(join(home,'gecko-extension-product.json'),'utf8'));
    assert.equal(fixture.id,id);
    const root = join(home,'profiles',id), nativePath = join(root,'extensions',`${fixture.extension}.xpi`);
    const record = () => JSON.parse(readFileSync(join(root,'extensions.json'),'utf8')).addons.find(x=>x.id===fixture.extension);
    const installed = () => record()?.active === true && existsSync(nativePath)
      && createHash('sha256').update(readFileSync(nativePath)).digest('hex') === fixture.sha256;
    await page.locator('#profile-search').fill('Signed XPI fixture 0');
    const row = page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:'Signed XPI fixture 0',exact:true})});
    await row.getByRole('button',{name:'扩展与磁盘',exact:true}).click();
    let panel = page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'扩展与磁盘 — Signed XPI fixture 0',exact:true})});
    await panel.getByText(fixture.name,{exact:true}).waitFor();
    await panel.getByRole('button',{name:'移除',exact:true}).click();
    await wait(()=>!record()&&!existsSync(nativePath),'Native UI uninstall really removes the permanent addon',45000);
    await wait(()=>panel.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isEnabled(),'Uninstall returns control',45000);
    const choose = async (file=fixture.package) => {
      const chooser = page.waitForEvent('filechooser');
      await panel.getByRole('button',{name:'添加签名 .xpi…',exact:true}).focus();
      await page.keyboard.press('Enter');
      await (await chooser).setFiles(file);
      const review = page.locator('.askScrim');
      await review.getByText('确认 Firefox 扩展',{exact:true}).waitFor();
      const digest = createHash('sha256').update(readFileSync(file)).digest('hex');
      await review.getByText(new RegExp(digest)).waitFor();
      const detail = await review.locator('.askDetail').innerText();
      for (const text of [fixture.extension,file===fixture.package?fixture.version:'99.0','本地原始 XPI 文件','必需权限与主机','可选权限与主机','内容脚本网站','必需数据收集','可选数据收集','原包未声明']) assert.ok(detail.includes(text),text);
      if(file!==fixture.package) for(const value of ['storage','https://required.invalid/*','https://optional.invalid/*','https://script.invalid/*','websiteContent','locationInfo']) assert.ok(detail.includes(value),value);
      assert.equal(await panel.locator('input[accept=".xpi"]').count(),1);
      assert.equal(await panel.getByRole('button',{name:'添加文件夹…',exact:true}).count(),0);
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
      const box = await review.locator('.palette').boundingBox();
      assert.ok(box.y>=0 && box.y+box.height<=await page.evaluate(()=>innerHeight),'Full native consent stays inside narrow viewport');
      await page.screenshot({path:resolve(`dist-win/gecko-xpi-managed-review-${width}.png`)});
      return review;
    };
    await choose();
    await page.keyboard.press('Escape');
    assert.equal(record(),undefined,'Cancelled native review does not install');
    await wait(()=>panel.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isEnabled(),'Cancel releases package control');
    let review = await choose();
    await review.locator('#ask-confirm').focus();
    await page.keyboard.press('Enter');
    await wait(installed,'Native UI publishes the exact signed package',45000);
    await wait(()=>panel.getByRole('button',{name:'移除',exact:true}).isEnabled(),'Native install returns the stopped environment',45000);
    await panel.getByText(fixture.name,{exact:true}).waitFor();
    review = await choose(join(home,'scratch','tampered.xpi'));
    await review.locator('#ask-confirm').focus();await page.keyboard.press('Enter');
    await panel.getByText('Firefox 拒绝了永久安装。请核对原始签名包与兼容版本；原扩展已保留。',{exact:true}).waitFor({timeout:45000});
    assert.equal(installed(),true,'Rejected native UI update keeps exact original signed package');
    await wait(()=>panel.getByRole('button',{name:'移除',exact:true}).isEnabled(),'Rejected UI update returns controls',45000);
    await page.screenshot({path:resolve(`dist-win/gecko-xpi-managed-native-${width}.png`)});
    await panel.getByRole('button',{name:'关闭',exact:true}).click();
    await row.getByRole('button',{name:'编辑',exact:true}).click();
    panel = page.getByRole('dialog').filter({has:page.getByRole('tab',{name:'扩展',exact:true})});
    await panel.getByRole('tab',{name:'扩展',exact:true}).click();
    await panel.getByText(fixture.name,{exact:true}).waitFor();
    for (const control of await panel.getByRole('combobox').all()) assert.equal(await control.isDisabled(),true,'Chromium store/copy stays fenced');
    await panel.getByRole('button',{name:'移除',exact:true}).click();
    await wait(()=>!record()&&!existsSync(nativePath),'Profile editor uses native uninstall',45000);
    await wait(()=>panel.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isEnabled(),'Editor uninstall returns control',45000);
    review = await choose();
    await review.locator('#ask-confirm').focus();
    await page.keyboard.press('Enter');
    await wait(installed,'Profile editor uses the same reviewed native installation',45000);
    await wait(()=>panel.getByRole('button',{name:'移除',exact:true}).isEnabled(),'Editor installation finishes',45000);
    await panel.getByRole('button',{name:'取消',exact:true}).click();
    await button('扩展').click();
    const entry = page.locator('tr').filter({has:page.getByText(fixture.extension,{exact:true})});
    await entry.waitFor();
    assert.equal(await entry.getByRole('button',{name:'连同登录状态复制…',exact:true}).isDisabled(),true,'Native IDs never enter Chromium state copying');
    if (fixture.amo) {
      const amo = fixture.amo, remotePath = join(root,'extensions',`${amo.id}.xpi`);
      const remoteRecord = () => JSON.parse(readFileSync(join(root,'extensions.json'),'utf8')).addons.find(x=>x.id===amo.id);
      const remoteInstalled = () => remoteRecord()?.active === true && existsSync(remotePath)
        && createHash('sha256').update(readFileSync(remotePath)).digest('hex')===amo.sha256;
      await button('环境').click();
      await page.locator('#profile-search').fill('Signed XPI fixture 0');
      await row.getByRole('button',{name:'编辑',exact:true}).click();
      panel = page.getByRole('dialog').filter({has:page.getByRole('tab',{name:'扩展',exact:true})});
      const draft = `Unsaved AMO draft ${width}`;
      await panel.locator('#p-name').fill(draft);
      await panel.getByRole('tab',{name:'扩展',exact:true}).click();
      const field = panel.locator('.field').filter({has:page.getByText('Mozilla Add-ons 链接、slug 或原生 ID',{exact:true})});
      const input = field.locator('input');
      await input.fill('https://127.0.0.1/firefox/addon/fixture/');
      await field.getByRole('button',{name:'添加',exact:true}).click();
      await panel.getByText('请输入 Firefox 官方扩展链接、slug 或原生 ID；商店须返回公开 Firefox 扩展及有效文件信息。',{exact:true}).waitFor();
      assert.equal(await input.inputValue(),'https://127.0.0.1/firefox/addon/fixture/','Failure keeps editable store input');
      const fromStore = async () => {
        await input.fill(amo.source);
        await field.getByRole('button',{name:'添加',exact:true}).click();
        const review = page.locator('.askScrim');
        await review.getByText('确认 Firefox 扩展',{exact:true}).waitFor({timeout:45000});
        const detail = await review.locator('.askDetail').innerText();
        for(const text of [amo.id,amo.version,amo.sha256,amo.source,'Mozilla Add-ons','必需权限与主机','可选权限与主机','必需数据收集','可选数据收集']) assert.ok(detail.includes(text),text);
        assert.equal(await review.locator('.palette').evaluate(node=>node.scrollTop),0,'Long review starts at the source and package identity');
        const bounds = await review.locator('.palette').boundingBox();
        assert.ok(bounds.y>=0 && bounds.y+bounds.height<=await page.evaluate(()=>innerHeight),'Long store review stays inside the viewport');
        assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
        await page.screenshot({path:resolve(`dist-win/gecko-amo-review-${width}.png`)});
        return review;
      };
      await fromStore(); await page.keyboard.press('Escape');
      assert.equal(remoteRecord(),undefined,'Cancelled official store review does not install');
      await wait(()=>input.isEnabled(),'Store cancellation releases the original input');
      assert.equal(await input.inputValue(),amo.source,'Cancellation keeps the original store link');
      const review = await fromStore();
      await review.locator('#ask-confirm').focus(); await page.keyboard.press('Enter');
      await wait(remoteInstalled,'Store UI installs the exact native signed package',45000);
      await panel.getByText(amo.name,{exact:true}).waitFor();
      assert.equal(remoteRecord().signedState>=2,true);
      assert.equal(installed(),true,'Store management preserves the independent local extension');
      await page.screenshot({path:resolve(`dist-win/gecko-amo-native-${width}.png`)});
      const remoteRow = panel.locator('tr').filter({has:page.getByText(amo.id,{exact:true})});
      await remoteRow.getByRole('button',{name:'移除',exact:true}).click();
      await wait(()=>!remoteRecord()&&!existsSync(remotePath),'Store addon native uninstall',45000);
      await wait(()=>input.isEnabled(),'Store uninstall returns controls');
      await panel.getByRole('tab',{name:'常规',exact:true}).click();
      assert.equal(await panel.locator('#p-name').inputValue(),draft,'Runtime refresh preserves unsaved editor fields');
      await panel.getByRole('button',{name:'取消',exact:true}).click();
      console.log(`GECKO_AMO_NATIVE_${width}: PASS (real official network through target route; original editor; invalid source recovery; permissions/source/hash review; Escape cancels; keyboard permanent native install/remove; independent addon retained; theme/narrow viewport)`);
    }
    assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
    console.log(`GECKO_XPI_MANAGED_NATIVE_${width}: PASS (real manager/editor file and required/optional permissions/data/site/hash review; Escape cancels; keyboard permanent install/uninstall; tampered update recovery keeps exact signed bytes; global inventory/copy fence; theme/narrow viewport; errors=0)`);
  } catch(error) {
    await page.screenshot({path:resolve('dist-win/gecko-xpi-managed-native-failed.png')});
    throw error;
  } finally {await browser.close()}
} else {
const roots = join(home,'profiles',id,'Fury Extensions');
const extension = readdirSync(roots).find(name => /^[a-p]{32}$/.test(name));
const manifest = join(roots,extension,'manifest.json');
const readVersion = () => JSON.parse(readFileSync(manifest,'utf8')).version;
try {
  await prepare();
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
    assert.equal(await manager.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isDisabled(),true);
    assert.equal(await manager.getByRole('button',{name:'添加文件夹…',exact:true}).count(),0);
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
    assert.equal(await editor.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isDisabled(),true);
    await wait(() => remove.isEnabled(),'Legacy Firefox assignment stays removable');
    await remove.focus();
    await page.keyboard.press('Enter');
    await wait(() => !existsSync(assigned),'Keyboard removal really reclaims the incompatible assignment');
    assert.equal(await editor.getByRole('button',{name:'添加签名 .xpi…',exact:true}).isEnabled(),true);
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
    await page.getByText('Firefox 支持向已停止的本地或团队环境安装签名 XPI；确认后会临时打开目标环境并正常关闭。编辑器支持 Mozilla Add-ons 官方链接；团队修改需有编辑环境权限。跨环境复制暂未开放。',{exact:true}).waitFor();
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
}
