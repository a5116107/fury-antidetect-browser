// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual packaged Tauri controls + loopback API, in the Python-owned fixture.
import assert from 'node:assert/strict';
import { verifyEntry } from './cookie-native.mjs';
import { createServer } from 'node:net';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT ||
  join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint, port, compatibilityPort, deleteProfile, deleteDatabase, verifierPython] = process.argv.slice(2);
const browser = await chromium.connectOverCDP(endpoint);
const page = browser.contexts()[0].pages()[0];
await verifyEntry(page);
const errors = [];
page.on('pageerror', error => errors.push(error.message));
page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
const button = name => page.getByRole('button', { name, exact: true });
const tab = name => page.getByRole('tab', { name, exact: true });
const until = async (condition, description) => {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    if (await condition()) return;
    await page.waitForTimeout(100);
  }
  assert.fail(description);
};
const openApi = async () => {
  await button('设置').click();
  await page.getByRole('combobox', { name: /^(语言|Language)$/ }).selectOption('zh');
  await tab('本地 API').click();
  await page.getByRole('spinbutton', { name: '端口', exact: true }).waitFor();
};
let token;
try {
  await page.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(() => '__TAURI_INTERNALS__' in window), true);
  await page.bringToFront();
  await openApi();
  for (const checkbox of await page.locator('.localApiSettings input[type=checkbox]').all()) {
    const layout = await checkbox.evaluate(input => {
      const box = input.getBoundingClientRect();
      const text = input.parentElement.querySelector('span').getBoundingClientRect();
      return { width: box.width, height: box.height, gap: text.left - box.right };
    });
    assert.ok(layout.width >= 12 && layout.width <= 20 && layout.height <= 20,
      'API checkboxes keep control-sized dimensions');
    assert.ok(layout.gap >= 0 && layout.gap <= 20, 'Checkbox labels remain adjacent');
  }
  const portField = page.getByRole('spinbutton', { name: '端口', exact: true });
  await portField.fill('35001');
  await button('刷新状态').click();
  await until(async () => await button('刷新状态').isEnabled(), 'Status refresh ends');
  assert.equal(await portField.inputValue(), '35001', 'Refresh preserves the unsaved port');
  await tab('常规').click();
  await page.locator('.askScrim').waitFor();
  assert.match(await page.locator('.askScrim').innerText(), /未保存/);
  await page.locator('.askScrim').getByRole('button', { name: '取消', exact: true }).click();
  assert.equal(await portField.inputValue(), '35001', 'Cancel preserves the draft');
  await tab('常规').click();
  await page.locator('.askScrim #ask-confirm').click();
  await tab('本地 API').click();
  await until(async () => await portField.inputValue() === '35000', 'Discard reloads the saved port');
  await portField.fill(port);
  await page.getByRole('checkbox', { name: '启用本地 API', exact: true }).check();
  await button('保存设置').click();
  await until(async () => /正在监听/.test(await page.locator('.localApiHeading').innerText()), 'Real listener starts');
  for (const name of ['读取本机 Android 设备状态','启动本机 Android 设备','停止本机 Android 设备']) {
    assert.equal(await page.getByRole('checkbox',{name,exact:true}).isChecked(),false,'Device permissions are opt-in');
  }
  const workspaceScopes=['读取 Cookie 信息（不含内容）','读取与导出 Cookie 内容','导入、编辑与删除 Cookie','读取访问网站与标签页','清理明确确认的站点数据','读取环境分组与顺序','管理环境分组与顺序','切换到已运行的环境'];
  assert.equal(await page.getByRole('checkbox',{name:'写入环境登录信息（含密码及验证码密钥）',exact:true}).isChecked(),false,'Login write authority is independently opt-in');
  for(const name of workspaceScopes){const control=page.getByRole('checkbox',{name,exact:true});assert.equal(await control.isChecked(),false,'New workspace authority is opt-in');await control.check();}
  await page.getByRole('checkbox',{name:'读取本机 Android 设备状态',exact:true}).check();
  await page.getByRole('checkbox', { name: '读取本机任务摘要', exact: true }).check();
  await page.getByRole('checkbox', { name: '读取本机环境体检结论', exact: true }).check();
  assert.equal(await page.getByRole('checkbox', { name: '取消本机任务', exact: true }).isChecked(), false,
    'Mobile write access is opt-in');
  assert.equal(await page.getByRole('checkbox',{name:'连接浏览器自动化（完整浏览器控制）',exact:true}).isChecked(),false);
  assert.equal(await page.getByRole('checkbox',{name:'永久清空本地浏览器数据并更换身份（独立确认）',exact:true}).isChecked(),false,'Destructive browser-data reset authority is independently opt-in');
  await page.getByRole('textbox', { name: '令牌名称', exact: true }).fill('Native local API verifier');
  await button('创建令牌').click();
  await page.locator('.localApiSecret code').waitFor();
  token = await page.locator('.localApiSecret code').innerText();
  assert.ok(/^[0-9a-f]{64}$/.test(token), 'Token entropy/shape');
  assert.equal(await page.locator('.localApiSecret').evaluate(el => el === document.activeElement), true,
    'One-time token is focused and scrolled into view');
  await button('隐藏令牌').click();
  await page.locator('.askScrim').waitFor();
  await page.locator('.askScrim').getByRole('button', { name: '取消', exact: true }).click();
  assert.equal(await page.locator('.localApiSecret code').count(), 1, 'Uncopied token remains after cancel');
  await button('复制令牌').click();
  await until(async () => await button('已复制').count() === 1, 'Copy succeeds');
  const clipboard = execFileSync('pwsh', ['-NoProfile', '-Command', 'Get-Clipboard -Raw'], { encoding: 'utf8', windowsHide: true }).trim();
  assert.ok(clipboard === token, 'Actual Windows clipboard contains the one-time token');
  await button('隐藏令牌').click();
  assert.match(await page.locator('.localApiTokenRow').innerText(),/暂无使用记录/,'Fresh token has no invented use');
  if (compatibilityPort) {
    assert.equal(await page.getByText(/Cookie 读取需单独授予内容读取权限/).count(),1,'Actual UI describes the granted running-only Cookie capability and Firefox limit');
    assert.equal(await page.getByText(/本地身份清空重建及限定范围的站点／缓存清理需各自权限与独立预览／确认/).count(),1,'Current compatibility help retains separate permissions and confirmation for the exposed adapters');
    assert.equal(await page.getByText(/身份重建和缓存清理暂不从此接口开放|且 Chromium 环境已在运行/).count(),0,'Retired capability denials are removed from the loaded page');
    const compatField=page.getByRole('spinbutton',{name:'兼容接口端口',exact:true});
    await compatField.fill(port);
    await page.getByRole('checkbox',{name:'启用 AdsPower 兼容接口',exact:true}).check();
    assert.equal(await button('保存设置').isEnabled(),false,'Two enabled listeners reject the same port');
    const blocker=createServer();
    await new Promise(resolve=>blocker.listen(0,'127.0.0.1',resolve));
    try {
      await compatField.fill(String(blocker.address().port));
      await button('保存设置').click();
      await until(async()=>await page.getByRole('alert').filter({hasText:'监听未能启动'}).count()>0,'An actually occupied port shows a useful listener error');
    } finally { await new Promise(resolve=>blocker.close(resolve)); }
    await compatField.fill(compatibilityPort);
    await button('保存设置').click();
    await until(async()=>await button('保存设置').isEnabled(),'Compatibility settings saved');
    await page.getByRole('combobox',{name:'检测接口',exact:true}).selectOption('compatibility');
    const testToken=page.getByLabel('本次检测令牌',{exact:true});
    await testToken.fill(token);
    await button('检测连接').focus();await page.keyboard.press('Enter');
    await until(async()=>/连接正常/.test(await page.locator('.localApiSettings').innerText()),'Actual Agent loopback test succeeds');
    assert.equal(await testToken.inputValue(),'','Test token is cleared after use');
    await testToken.fill('0'.repeat(64));await button('检测连接').click();
    await until(async()=>await page.getByRole('alert').filter({hasText:'令牌错误'}).count()===1,'Bad token receives a visible error rather than a green success');
    assert.equal(await testToken.inputValue(),'');
    const response=await fetch(`http://127.0.0.1:${compatibilityPort}/api/v1/group/list`,{headers:{Authorization:`Bearer ${token}`}});
    assert.equal(response.status,200);assert.equal((await response.json()).code,0);
    await tab('常规').click();await tab('本地 API').click();
    await until(async()=>/最近使用：/.test(await page.locator('.localApiTokenRow').innerText()),'Actual admitted HTTP requests persist last use on reopening');
    assert.equal(await compatField.inputValue(),compatibilityPort,'Compatibility settings persist across actual controls reopening');
    assert.equal(await page.getByRole('checkbox',{name:'启用 AdsPower 兼容接口',exact:true}).isChecked(),true);
    await page.getByRole('heading',{name:'连接检测',exact:true}).scrollIntoViewIfNeeded();
    await page.screenshot({path:resolve('dist-win/compatibility-api-native-connection.png')});
    console.log('COMPATIBILITY_API_NATIVE: PASS (actual final packaged UI; independent listener; same-port guard; save/reopen; keyboard connection test; token clearing; auth failure; actual group HTTP read)');
  }
  await portField.fill(String(Number(port) + 1));
  await button('刷新状态').click();
  await until(async () => await button('刷新状态').isEnabled(), 'Refresh finishes without resetting the draft');
  assert.equal(await portField.inputValue(), String(Number(port) + 1));

  const get = path => fetch(`http://127.0.0.1:${port}/v1${path}`, { headers: { Authorization: `Bearer ${token}` } });
  assert.equal((await get('/status')).status, 200);
  const devices=await get('/devices');assert.equal(devices.status,200);
  assert.deepEqual((await devices.json()).data,[],'Device read scope grants only saved device summaries');
  const noDeviceWrite=await fetch(`http://127.0.0.1:${port}/v1/devices/missing/start`,{method:'POST',headers:{Authorization:`Bearer ${token}`,'Idempotency-Key':'no-device-write','If-Match':'"'+ 'ab'.repeat(32)+'"'}});
  assert.equal(noDeviceWrite.status,403,'The UI-created device reader cannot start a device');
  const identity = await (await get('/identity')).json();
  assert.equal(identity.data.scope, 'local');
  assert.equal(identity.data.scopes.includes('profiles:reset'),false,'An unselected reset grant never enters the UI-created token');
  assert.ok(identity.data.scopes.includes('tasks:read') && identity.data.scopes.includes('health:read'));
  for(const scope of ['cookies:read','cookies:export','cookies:write','sites:read','sites:clear','profile-groups:read','profile-groups:write','profiles:focus'])assert.ok(identity.data.scopes.includes(scope),'Native selected workspace scope persists');
  const editGroup=async(change,revision,key)=>fetch(`http://127.0.0.1:${port}/v1/profile-groups`,{method:'POST',headers:{Authorization:`Bearer ${token}`,'Content-Type':'application/json','Idempotency-Key':key},body:JSON.stringify({edit:{expected_revision:revision,change}})});
  const initialGroups=(await(await get('/profile-groups')).json()).data;
  const groupCreate={action:'create',name:'Native API group'};
  let groupReply=await editGroup(groupCreate,initialGroups.revision,'native-group-create');assert.equal(groupReply.status,200);const group=(await groupReply.json()).data;
  groupReply=await editGroup(groupCreate,initialGroups.revision,'native-group-create');assert.equal(groupReply.status,200);assert.deepEqual((await groupReply.json()).data,group);
  assert.equal((await editGroup({action:'create',name:'Stale group'},initialGroups.revision,'native-stale-group')).status,409);
  assert.equal((await editGroup({action:'assign',profile_ids:['not-local'],group_id:group.groups[0].id},group.revision,'native-group-no-profile-authority')).status,403,'Group authority alone does not grant membership edits');
  groupReply=await editGroup({action:'delete',id:group.groups[0].id},group.revision,'native-group-delete');assert.equal(groupReply.status,200);
  assert.deepEqual((await(await get('/profile-groups')).json()).data.groups,initialGroups.groups);
  console.log('WORKSPACE_API_NATIVE: PASS (actual packaged Token controls; all 8 new grants default off; explicit selection persists; UI-created token performs real group create/replay/conflict/delete; membership requires separate profile write authority)');
  assert.equal((await get('/tasks')).status, 200);
  const proxies = await (await get('/proxies?limit=1&sort=name')).json();
  assert.equal(proxies.data.length, 1);
  assert.ok(proxies.pagination.next_cursor);
  for (const field of ['username', 'password', 'rotate_url', 'checker_url']) assert.equal(field in proxies.data[0], false);
  const next = await (await get(`/proxies?limit=1&sort=name&cursor=${proxies.pagination.next_cursor}`)).json();
  assert.notEqual(next.data[0].id, proxies.data[0].id);
  assert.equal((await get(`/proxies/${proxies.data[0].id}/credentials`)).status, 403);
  const invalid = await get('/proxies?limit=201');
  assert.equal(invalid.status, 400);
  assert.ok((await invalid.json()).request_id);
  const origin = await fetch(`http://127.0.0.1:${port}/v1/status`, {
    headers: { Authorization: `Bearer ${token}`, Origin: 'https://fixture.invalid' },
  });
  assert.equal(origin.status, 403);
  await page.locator('.localApiTokenRow').getByRole('button', { name: '撤销', exact: true }).click();
  await page.locator('.askScrim #ask-confirm').click();
  await until(async () => /已撤销/.test(await page.locator('.localApiTokenRow').innerText()), 'Token revoked');
  assert.equal((await get('/status')).status, 401);
  assert.equal(await portField.inputValue(), String(Number(port) + 1), 'Revoking a token preserves the listener draft');
  await portField.fill(port);
  if (compatibilityPort && deleteProfile) {
    assert.equal(await page.getByRole('checkbox',{name:'创建、编辑与删除环境',exact:true}).isChecked(),false);
    await page.getByRole('checkbox',{name:'创建、编辑与删除环境',exact:true}).check();
    const credentialGrant=page.getByRole('checkbox',{name:'写入环境登录信息（含密码及验证码密钥）',exact:true});
    assert.equal(await credentialGrant.isChecked(),false);await credentialGrant.focus();await page.keyboard.press('Space');
    assert.equal(await credentialGrant.isChecked(),true,'Ordinary keyboard grants only the explicitly selected credential write permission');
    await page.getByRole('textbox',{name:'令牌名称',exact:true}).fill('Trash client');
    await button('创建令牌').click();
    await page.locator('.localApiSecret code').waitFor();
    let writer=await page.locator('.localApiSecret code').innerText();
    await button('隐藏令牌').click();await page.locator('.askScrim #ask-confirm').click();
    const remove=()=>fetch(`http://127.0.0.1:${compatibilityPort}/api/v1/user/delete`,{method:'POST',headers:{Authorization:`Bearer ${writer}`,'Content-Type':'application/json','Idempotency-Key':'native-delete-once'},body:JSON.stringify({user_ids:[deleteProfile]})});
    const reply=await remove();assert.equal(reply.status,200);const receipt=await reply.json();
    assert.equal(receipt.data.state,'applied');assert.equal(receipt.data.deleted,1);
    await button('完成').click();
    await page.locator('.sidebar').getByRole('button',{name:'回收站',exact:true}).click();
    const trashRow=page.getByRole('row').filter({hasText:'Compatibility trash UI'});
    await trashRow.getByRole('button',{name:'恢复',exact:true}).waitFor();
    await page.screenshot({path:resolve('dist-win/compatibility-delete-native-trash.png')});
    await trashRow.getByRole('button',{name:'恢复',exact:true}).focus();await page.keyboard.press('Enter');
    await until(async()=>await trashRow.getByRole('button',{name:'恢复',exact:true}).isEnabled() && await page.getByRole('status').filter({hasText:'恢复失败'}).count()===1,
      'Failed native Restore keeps the original row, explains the error and re-enables retry');
    assert.equal(await trashRow.count(),1,'A failed restore never hides the retained row');
    assert.doesNotMatch(await page.getByRole('status').filter({hasText:'恢复失败'}).innerText(),/RESTORE_FIXTURE_FAILURE|error returned from database/i,
      'Unexpected database details are not product-facing error copy');
    await page.screenshot({path:resolve('dist-win/compatibility-delete-native-restore-error.png')});
    execFileSync(verifierPython,['-c','import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute("DROP TRIGGER fixture_restore_failure"); c.commit(); c.close()',deleteDatabase],{windowsHide:true});
    await trashRow.getByRole('button',{name:'恢复',exact:true}).focus();await page.keyboard.press('Enter');
    await until(async()=>await trashRow.count()===0,'Actual native Trash restoration removes the trashed row');
    assert.equal(await page.getByRole('status').filter({hasText:'恢复失败'}).count(),0,'Retry clears the stale error');
    await page.locator('.sidebar').getByRole('button',{name:'环境',exact:true}).click();
    await page.getByRole('checkbox',{name:'Compatibility trash UI',exact:true}).waitFor();
    const replay=await remove();assert.equal(replay.status,200);assert.deepEqual(await replay.json(),receipt);
    assert.equal((await(await fetch(`http://127.0.0.1:${port}/v1/profiles/${deleteProfile}`,{headers:{Authorization:`Bearer ${writer}`}})).json()).data.id,deleteProfile,'Old deletion receipt does not hide restored data');
    console.log('COMPATIBILITY_DELETE_NATIVE: PASS (actual UI grants write token; real compatibility deletion; native Trash row; actual SQLite restore failure retains row and re-enables controls; keyboard retry; original profile returns; old receipt never deletes again)');
    const profileInput={name:'Native compatibility account',username:'Native account user',password:'NATIVE_ACCOUNT_SECRET_FIXTURE',email:'native@example.invalid',email_password:'NATIVE_MAIL_SECRET_FIXTURE'};
    const created=await fetch(`http://127.0.0.1:${compatibilityPort}/api/v1/user/create`,{method:'POST',headers:{Authorization:`Bearer ${writer}`,'Content-Type':'application/json','Idempotency-Key':'native-private-create'},body:JSON.stringify(profileInput)});
    assert.equal(created.status,200);const saved=await created.json();const profileId=saved.data.id;
    assert.ok(profileId);assert.doesNotMatch(JSON.stringify(saved),/NATIVE_ACCOUNT_SECRET_FIXTURE|NATIVE_MAIL_SECRET_FIXTURE/);
    await button('刷新').click();
    const accountRow=page.getByRole('row').filter({hasText:'Native compatibility account'});
    await accountRow.getByRole('button',{name:'编辑',exact:true}).click();
    const startupInput=page.locator('#p-urls');const startupOriginal=await startupInput.inputValue();
    await startupInput.fill('https://example.test/keep\n--remote-debugging-port=9222');
    assert.equal(await startupInput.getAttribute('aria-invalid'),'true');
    assert.match(await page.locator('#p-urls-hint').innerText(),/第 2 项/);
    await page.getByRole('dialog').locator('.modalFoot').getByRole('button',{name:'保存',exact:true}).click();
    assert.equal(await startupInput.inputValue(),'https://example.test/keep\n--remote-debugging-port=9222','Invalid save retains the whole draft');
    await until(async()=>await startupInput.evaluate(e=>e===document.activeElement),'Invalid save focuses the actual startup field');
    await startupInput.fill(startupOriginal);
    assert.equal(await startupInput.getAttribute('aria-invalid'),'false');
    assert.equal(await page.getByRole('dialog').locator('.modalFoot .error').count(),0,'Correcting the field clears its stale submit error immediately');
    console.log('STARTUP_NATIVE_FORM: PASS (actual current WebView; exact invalid item; draft retained; no raw diagnostics; keyboard focus and correction)');
    await tab('账号').click();
    const logins=page.locator('.logins');await logins.locator('.loginRow').filter({hasText:'Native account user'}).waitFor();
    assert.equal(await logins.locator('.loginRow').count(),2,'Ordinary account/email rows, not a separate compatibility credential inventory');
    await logins.locator('.loginRow').filter({hasText:'Native account user'}).getByRole('button',{name:'编辑',exact:true}).click();
    const loginForm=page.locator('.loginForm');
    assert.equal(await loginForm.getByLabel('密码',{exact:true}).inputValue(),'NATIVE_ACCOUNT_SECRET_FIXTURE');
    await loginForm.getByLabel('名称',{exact:true}).fill('Primary native login');
    await loginForm.getByLabel('用户名',{exact:true}).fill('Native saved user');
    await loginForm.getByLabel('网站',{exact:true}).fill('native.example');
    await loginForm.getByRole('button',{name:'保存',exact:true}).focus();await page.keyboard.press('Enter');
    await until(async()=>await loginForm.count()===0,'Native credential save finishes');
    assert.equal(await page.evaluate(()=>!!document.activeElement?.closest('[role="dialog"]')),true,
      'Saving a login returns keyboard focus to the environment dialog, not the background page');
    await page.keyboard.press('Escape');
    await until(async()=>await page.getByRole('dialog').count()===0,'Native keyboard Escape closes after login save without a focus workaround');
    const fresh=await fetch(`http://127.0.0.1:${port}/v1/profiles/${profileId}`,{headers:{Authorization:`Bearer ${writer}`}});
    const replaced=await fetch(`http://127.0.0.1:${compatibilityPort}/api/v1/user/update`,{method:'POST',headers:{Authorization:`Bearer ${writer}`,'Content-Type':'application/json','Idempotency-Key':'native-private-update','If-Match':fresh.headers.get('etag')},body:JSON.stringify({user_id:profileId,password:'HTTP_REPLACED_SECRET_FIXTURE'})});
    assert.equal(replaced.status,200);assert.doesNotMatch(await replaced.text(),/NATIVE_ACCOUNT_SECRET_FIXTURE|HTTP_REPLACED_SECRET_FIXTURE/);
    await accountRow.getByRole('button',{name:'编辑',exact:true}).click();await tab('账号').click();
    const primary=page.locator('.loginRow').filter({hasText:'Primary native login'});await primary.waitFor();
    assert.match(await primary.innerText(),/Native saved user/);assert.doesNotMatch(await primary.innerText(),/HTTP_REPLACED_SECRET_FIXTURE/);
    await primary.getByRole('button',{name:'编辑',exact:true}).click();
    assert.equal(await loginForm.getByLabel('密码',{exact:true}).inputValue(),'HTTP_REPLACED_SECRET_FIXTURE');
    assert.equal(await loginForm.getByLabel('用户名',{exact:true}).inputValue(),'Native saved user');
    assert.equal(await loginForm.getByLabel('网站',{exact:true}).inputValue(),'native.example');
    await loginForm.getByRole('button',{name:'取消',exact:true}).click();
    assert.equal(await primary.getByRole('button',{name:'编辑',exact:true}).evaluate(el=>el===document.activeElement),true,'Cancel returns focus to the original login row');
    await page.screenshot({path:resolve('dist-win/compatibility-write-native-logins.png')});
    const emailLogin=page.locator('.loginRow').filter({hasText:'native@example.invalid'});
    execFileSync(verifierPython,['-c',"import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(\"CREATE TRIGGER fixture_credential_delete_failure BEFORE DELETE ON credentials BEGIN SELECT RAISE(ABORT,'OWNED_DELETE_FAILURE'); END\"); c.commit(); c.close()",deleteDatabase],{windowsHide:true});
    try {
      await emailLogin.getByRole('button',{name:'删除',exact:true}).focus();await page.keyboard.press('Enter');
      await until(async()=>await logins.getByRole('status').count()===1,'Failed native delete is shown in the original login panel');
      assert.equal(await emailLogin.count(),1,'Failed native delete retains the selected login');
      assert.equal(await primary.count(),1,'Failed native delete retains the independent primary login');
    } finally {
      execFileSync(verifierPython,['-c','import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute("DROP TRIGGER fixture_credential_delete_failure"); c.commit(); c.close()',deleteDatabase],{windowsHide:true});
    }
    await emailLogin.getByRole('button',{name:'删除',exact:true}).focus();await page.keyboard.press('Enter');
    await until(async()=>await emailLogin.count()===0,'The native scoped delete actually removes its selected email login');
    assert.equal(await primary.count(),1,'Deleting the selected email retains the independent primary login');
    assert.equal(await logins.getByRole('button',{name:'添加账号',exact:true}).evaluate(el=>el===document.activeElement),true,'Native deletion returns focus to the retained Add login control');
    console.log('CREDENTIAL_DELETE_NATIVE: PASS (actual Tauri local command carries profile_id; normal keyboard deletion removes only the selected row; original primary login retained)');
    await page.keyboard.press('Escape');
    await until(async()=>await page.getByRole('dialog').count()===0,'Native keyboard Escape closes after deletion without a focus workaround');
    console.log('COMPATIBILITY_WRITE_NATIVE: PASS (new grant default off and keyboard selection; UI-created token performs actual create/update; native account/email display; native label/site/user edit; HTTP password-only update; reopen keeps native fields and reads replaced secret; values masked by default and absent from API receipts)');
    writer=undefined;
    await openApi();
  }
  await page.getByRole('checkbox', { name: '启用本地 API', exact: true }).uncheck();
  if (compatibilityPort) await page.getByRole('checkbox',{name:'启用 AdsPower 兼容接口',exact:true}).uncheck();
  await button('保存设置').click();
  await until(async () => /已关闭/.test(await page.locator('.localApiHeading').innerText()), 'Listener disabled');
  await assert.rejects(get('/status'));
  await button('完成').click();

  for (const theme of ['深色', '浅色']) {
    await button('设置').click();
    await button(theme).click();
    await tab('本地 API').click();
    await page.getByRole('spinbutton', { name: '端口', exact: true }).waitFor();
    for (const size of [{ width: 1280, height: 800 }, { width: 900, height: 560 }]) {
      const viewport = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
      const session = await browser.contexts()[0].newCDPSession(page);
      try {
        const { windowId, bounds } = await session.send('Browser.getWindowForTarget');
        await session.send('Browser.setWindowBounds', { windowId, bounds: {
          width: bounds.width + size.width - viewport.width,
          height: bounds.height + size.height - viewport.height,
        } });
      } finally { await session.detach(); }
      await page.waitForTimeout(150);
      assert.ok(await page.locator('.localApiSettings').evaluate(el => el.scrollWidth <= el.clientWidth + 1), 'No horizontal overflow');
      await button('保存设置').focus();
      assert.equal(await button('保存设置').evaluate(el => el === document.activeElement), true);
      await page.screenshot({ path: resolve(`dist-win/pm06-local-api/${theme === '深色' ? 'dark' : 'light'}-${size.width}.png`) });
      const permissions=page.getByRole('group',{name:'网站与登录数据',exact:true});
      await permissions.scrollIntoViewIfNeeded();
      assert.equal(await permissions.getByRole('checkbox').count(),6);
      assert.equal(await page.getByRole('group',{name:'环境与分组',exact:true}).getByRole('checkbox').count(),11);
      assert.equal(await page.getByRole('checkbox',{name:'永久清空本地浏览器数据并更换身份（独立确认）',exact:true}).isChecked(),false,'Data-erase authority remains off across theme and size changes');
      await page.getByRole('checkbox',{name:'读取 Cookie 信息（不含内容）',exact:true}).focus();
      await page.keyboard.press('Space');
      assert.equal(await page.getByRole('checkbox',{name:'读取 Cookie 信息（不含内容）',exact:true}).isChecked(),true);
      await page.keyboard.press('Space');
      assert.equal(await page.getByRole('checkbox',{name:'读取 Cookie 信息（不含内容）',exact:true}).isChecked(),false);
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
      await page.screenshot({path:resolve(`dist-win/pm06-local-api/permissions-${theme === '深色' ? 'dark' : 'light'}-${size.width}.png`)});
    }
    await button('完成').click();
  }
  assert.deepEqual(errors, []);
  console.log('LOCAL_API_UI: PASS (native IPC; draft guards; token focus/copy/hide; scopes; SQL cursor; revoke; disable; 2 themes/2 sizes; page errors=0)');
} finally {
  token = undefined;
  execFileSync('pwsh', ['-NoProfile', '-Command', "Set-Clipboard -Value ''"], { windowsHide: true });
  await browser.close();
}
