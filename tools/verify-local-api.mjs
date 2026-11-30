// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual packaged Tauri controls + loopback API, in the Python-owned fixture.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT ||
  join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint, port] = process.argv.slice(2);
const browser = await chromium.connectOverCDP(endpoint);
const page = browser.contexts()[0].pages()[0];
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
  await page.locator('.localApiSettings input[type=number]').waitFor();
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
  await page.getByRole('checkbox',{name:'读取本机 Android 设备状态',exact:true}).check();
  await page.getByRole('checkbox', { name: '读取本机任务摘要', exact: true }).check();
  await page.getByRole('checkbox', { name: '读取本机环境体检结论', exact: true }).check();
  assert.equal(await page.getByRole('checkbox', { name: '取消本机任务', exact: true }).isChecked(), false,
    'Mobile write access is opt-in');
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
  assert.ok(identity.data.scopes.includes('tasks:read') && identity.data.scopes.includes('health:read'));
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
  await page.getByRole('checkbox', { name: '启用本地 API', exact: true }).uncheck();
  await button('保存设置').click();
  await until(async () => /已关闭/.test(await page.locator('.localApiHeading').innerText()), 'Listener disabled');
  await assert.rejects(get('/status'));
  await button('完成').click();

  for (const theme of ['深色', '浅色']) {
    await button('设置').click();
    await button(theme).click();
    await tab('本地 API').click();
    await page.locator('.localApiSettings input[type=number]').waitFor();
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
