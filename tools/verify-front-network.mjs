// SPDX-License-Identifier: AGPL-3.0-or-later
// Real packaged WebView + Tauri + agent, started by verify-front-network.py.
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint, port, origin, recovery] = process.argv.slice(2);
const browser = await chromium.connectOverCDP(endpoint);
const page = browser.contexts()[0].pages()[0];
const errors = [];
page.on('pageerror', e => errors.push(e.message));
page.on('console', m => { if (m.type() === 'error') errors.push(m.text()); });
const settings = async () => {
  await page.getByRole('button', { name: /^(设置|Settings)$/ }).click();
};
const network = async () => { await page.getByRole('tab', { name: /^(网络连接|Network)$/ }).click(); };
const test = () => page.getByRole('button', { name: '测试前置代理', exact: true });
const save = () => page.getByRole('button', { name: '保存前置代理', exact: true });
const readablePrimary = async (control, label) => {
  for (const hovered of [false, true]) {
    if (hovered) await control.hover(); else await page.mouse.move(0, 0);
    await control.evaluate(async e => {
      // Measure the settled native theme, not the browser's in-flight colour
      // transition while WebView2 applies the window colour scheme.
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      await Promise.all(e.getAnimations().map(animation => animation.finished.catch(() => {})));
    });
    const rendered = await control.evaluate(e => {
      const luminance = color => {
        const c = color.match(/[\d.]+/g).slice(0, 3).map(Number).map(x => x / 255).map(x => x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4);
        return c[0] * .2126 + c[1] * .7152 + c[2] * .0722;
      };
      const style = getComputedStyle(e);
      const [low, high] = [luminance(style.color), luminance(style.backgroundColor)].sort((a, b) => a - b);
      return { contrast: (high + .05) / (low + .05), color: style.color,
        background: style.backgroundColor, opacity: style.opacity,
        disabled: e.disabled, theme: document.documentElement.dataset.theme,
        sheets: [...document.styleSheets].map(sheet => sheet.href) };
    });
    assert.ok(rendered.contrast >= 4.5, `${label} ${hovered ? 'hover' : 'normal'} primary-action contrast ${rendered.contrast.toFixed(2)}:1 must meet 4.5:1: ${JSON.stringify(rendered)}`);
    console.log(`PASS ${rendered.theme} ${label} ${hovered ? 'hover' : 'normal'} contrast ${rendered.contrast.toFixed(2)}:1 (${rendered.background})`);
  }
};
const assertEventually = async (fn, message, timeout = 10_000) => {
  const end = Date.now() + timeout;
  while (Date.now() < end) { if (await fn()) return; await page.waitForTimeout(75); }
  assert.fail(message);
};
try {
  await page.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(() => '__TAURI_INTERNALS__' in window), true, 'Packaged Tauri, not a mock');
  if (recovery) {
    await page.waitForFunction(() => document.querySelector('main header'));
    const call = (name, args = {}) => page.evaluate(([command, params]) => window.__TAURI_INTERNALS__.invoke(command, params), [name, args]);
    const before = await call('proxies', { origin: 'local' });
    const retained = page.getByRole('row').filter({ hasText: 'Recovery retained profile' });
    await page.clock.install();
    await page.clock.pauseAt(new Date());
    // Let pre-existing native calls settle. Frozen JS polling must not be
    // what starts the Agent on behalf of the next ordinary data request.
    await new Promise(resolve => setTimeout(resolve, 1000));
    const crashed = await fetch(`${recovery}/crash`, { method: 'POST' });
    assert.equal(crashed.status, 200, 'Only the disposable owning Agent is crashed');
    const actual = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('proxies', { origin: 'local' }).then(rows => ({ rows }), error => ({ error })));
    assert.deepEqual(actual, { rows: before }, 'An ordinary proxy read automatically starts a missing Agent without shell polling or replaying a write');
    const concurrent = await Promise.all(Array.from({ length: 32 }, () => call('proxies', { origin: 'local' })));
    for (const rows of concurrent) assert.deepEqual(rows, before);
    assert.equal((await call('shell_state')).agent_ready, true);
    await page.clock.resume();
    try {
      await assertEventually(async () => await retained.count() === 1, 'Ordinary polling shows the persisted profile');
    } catch (error) {
      console.log('RECOVERY_READBACK_DIAGNOSTIC', JSON.stringify({ shell: await call('shell_state'), rows: await call('profiles', {}), text: (await page.locator('main').innerText()).slice(0, 1800), errors }));
      await page.screenshot({ path: resolve('dist-win/agent-autostart-native-failure.png') });
      throw error;
    }
    await page.clock.pauseAt(new Date(Date.now() + 100));
    const held = await fetch(`${recovery}/hold`, { method: 'POST' });
    assert.equal(held.status, 200, 'An exclusive fixture lock creates a real, reversible startup failure');
    await page.clock.resume();
    await page.locator('[data-service-recovery]').waitFor({ timeout: 25_000 });
    assert.equal(await page.locator('[data-service-recovery]').count(), 1, 'Exactly one automatic-recovery notice');
    assert.equal(await retained.count(), 1, 'Service interruption retains the last known rows');
    assert.equal(await page.getByText(/fury-agent serve/).count(), 0, 'No terminal handoff');
    assert.equal(await page.getByText(/quit and reopen Fury|请退出并重新打开 Fury/).count(), 0, 'No manual restart handoff');
    for (const [width,height] of [[900,560],[1280,800]]) {
      await page.setViewportSize({ width,height });
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),true);
      await page.screenshot({ path:resolve(`dist-win/agent-autostart-recovering-${width}.png`) });
    }
    const released = await fetch(`${recovery}/release`, { method: 'POST' });
    assert.equal(released.status, 200);
    await page.locator('[data-service-recovery]').waitFor({ state: 'detached', timeout: 25_000 });
    assert.equal(await retained.count(), 1);
    await page.screenshot({ path:resolve('dist-win/agent-autostart-recovered.png') });
    assert.equal(await page.locator('main > .notice').filter({ hasText: /local (agent|service).*not running|后台服务未运行/ }).count(), 0);
    console.log('AGENT_NATIVE_RECOVERY: PASS (real owned crash; JS polling paused; ordinary request restores adjacent Agent; 32 concurrent reads; saved data unchanged)');
    console.log('AGENT_NATIVE_FAILURE_RECOVERY: PASS (exclusive startup lock; one recovery notice; last-known profile retained; automatic retry clears notice; no terminal/reopen instruction)');
  }
  await settings();
  const language = page.getByRole('combobox', { name: /^(语言|Language)$/ });
  await language.selectOption('zh');
  await network();
  await page.locator('#front-proxy-host').waitFor();
  await assertEventually(async () => await page.locator('#front-proxy-port').inputValue() === port, 'Read stored entry through the real agent');
  await page.locator('#front-proxy-port').fill('0');
  assert.equal(await save().isEnabled(), false);
  assert.equal(await test().isEnabled(), false);
  assert.match(await page.locator('#front-entry-error').innerText(), /1–65535/);
  await page.locator('#front-proxy-port').fill(port);
  await page.locator('#front-proxy-host').fill('http://localhost');
  assert.equal(await save().isEnabled(), false);
  await page.locator('#front-proxy-host').fill('127.0.0.1');
  await page.getByRole('button', { name: '读取系统代理', exact: true }).click();
  await page.locator('.networkDiscovery').waitFor();
  assert.equal(await page.locator('#front-proxy-port').inputValue(), port, 'Read is not apply');
  const candidates = page.locator('.networkCandidate button');
  const systemCandidateCount = await candidates.count();
  if (await candidates.count()) {
    await candidates.first().click();
    assert.match(await page.locator('.networkNotice').innerText(), /草稿/);
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: '丢弃草稿', exact: true }).click();
    await settings(); await network();
    await assertEventually(async () => await page.locator('#front-proxy-port').inputValue() === port, 'Discard preserves stored entry');
  }
  await test().click();
  await page.locator('.networkVerdict.limited').waitFor();
  assert.match(await page.locator('.networkVerdict').innerText(), /HTTP 429/);
  assert.equal(await page.locator('.networkVerdict.ok').count(), 0);
  await page.locator('#front-proxy-port').fill(String(Number(port) + 1));
  assert.equal(await page.locator('.networkVerdict').count(), 0, 'Editing invalidates a previous test');
  await page.locator('#front-proxy-port').fill(port);
  await fetch(`${origin}/fixture-status/slow`);
  await test().click();
  assert.equal(await page.getByRole('button', { name: '正在测试入口…' }).isDisabled(), true);
  assert.equal(await page.getByRole('button', { name: '完成', exact: true }).isDisabled(), true);
  await page.locator('.networkVerdict.failed').waitFor({ timeout: 8000 });
  assert.match(await page.locator('.networkVerdict').innerText(), /6 秒/);
  await fetch(`${origin}/fixture-status/200`);
  await page.locator('.networkAuth summary').click();
  await page.locator('#front-proxy-password').fill('wrong-front-password');
  await test().click();
  await page.locator('.networkVerdict.failed').waitFor();
  assert.match(await page.locator('.networkVerdict').innerText(), /未接受认证/);
  assert.equal(await page.locator('.networkVerdict.limited').count(), 0);
  await page.locator('#front-proxy-password').fill('');
  await page.locator('.networkAuth summary').click();
  await test().click();
  await page.locator('.networkVerdict.ok').waitFor();
  assert.match(await page.locator('.networkVerdict').innerText(), /198\.51\.100\.24/);
  await save().click();
  await page.getByRole('status').filter({ hasText: '已保存，后续环境启动' }).waitFor();
  await page.getByRole('tab', { name: '常规', exact: true }).click();
  await network();
  await assertEventually(async () => await page.locator('#front-proxy-port').inputValue() === port, 'Saved values reload from agent');
  await page.locator('#front-proxy-host').focus();
  await page.keyboard.press('Tab');
  assert.equal(await page.locator('#front-proxy-port').evaluate(e => e === document.activeElement), true);
  const done = page.getByRole('button', { name: '完成', exact: true });
  await done.focus(); await page.keyboard.press('Tab');
  assert.equal(await page.getByRole('tab', { name: '常规', exact: true }).evaluate(e => e === document.activeElement), true, 'Focus stays inside settings');
  const following = page.getByRole('checkbox', { name: '跟随系统固定代理', exact: true });
  await page.locator('#front-proxy-port').fill('0');
  await following.check();
  assert.equal(await page.locator('#front-proxy-host').isDisabled(), true);
  assert.equal(await page.locator('#front-proxy-username').inputValue(), '', 'Old authentication is cleared, not moved to a system entry');
  await save().click();
  await page.locator('.networkNotice').waitFor();
  await page.getByRole('tab', { name: '常规', exact: true }).click();
  await network();
  assert.equal(await following.isChecked(), true, 'Follow preference reloads from encrypted settings');
  assert.equal(await page.locator('#front-proxy-port').inputValue(), port, 'An invalid abandoned manual draft does not block follow mode or replace its saved fallback');
  await page.getByRole('button', { name: '读取系统代理', exact: true }).click();
  await page.locator('.networkDiscovery').waitFor();
  assert.equal(await following.isChecked(), true, 'Status read does not apply or change the selected mode');
  if (await page.locator('.frontNetwork .error[role=alert]').count()) {
    assert.doesNotMatch(await page.locator('.frontNetwork .error[role=alert]').innerText(), /^fp\./,
      'Follow failures have a translated recovery action');
  }
  // Use normal theme controls, not injected DOM/storage state.
  for (const theme of ['浅色', '深色']) {
    await page.getByRole('tab', { name: '常规', exact: true }).click();
    await page.getByRole('button', { name: theme, exact: true }).click();
    await readablePrimary(page.getByRole('button', { name: '完成', exact: true }), 'General settings');
    await network();
    await page.locator('#front-proxy-host').waitFor();
    await readablePrimary(save(), 'Network settings');
    await page.screenshot({ path: resolve(`dist-win/maturity-network-${theme === '深色' ? 'dark' : 'light'}.png`) });
  }
  const metrics = await page.evaluate(() => {
    const fields = [...document.querySelectorAll('.networkEntryGrid input,.networkEntryGrid select')];
    const form = document.querySelector('.settings').getBoundingClientRect();
    return { overflow: fields.some(e => { const r = e.getBoundingClientRect(); return r.left < form.left || r.right > form.right; }), labels: fields.every(e => e.labels?.length), viewport: [innerWidth, innerHeight] };
  });
  assert.equal(metrics.overflow, false); assert.equal(metrics.labels, true);
  await following.uncheck();
  await page.locator('.networkAuth summary').click();
  await page.locator('.networkAuth input[type=checkbox]').uncheck();
  await page.locator('#front-proxy-username').fill('front-user');
  await page.locator('#front-proxy-password').fill('front-password');
  await save().click();
  await page.locator('.networkNotice').waitFor();
  assert.equal(await following.isChecked(), false, 'Explicit manual mode restores the operator-selected entry');
  await page.locator('.networkAuth summary').click();
  const invoke = (command, args = {}) => page.evaluate(([name, data]) => window.__TAURI_INTERNALS__.invoke(name, data), [command, args]);
  const autoPreference = await page.evaluate(() => localStorage.getItem('fury.update.auto'));
  for (const network of [false, true]) {
    assert.deepEqual(await invoke('check_update', { network }), { current: '0.7.3', latest: null, notes: null, status: 'unconfigured' });
  }
  // Preserve the actual Tauri error DTO inside the WebView; a rejection that
  // crosses Playwright's evaluate boundary becomes a Node Error without code.
  const refusedInstall = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('install_update').then(() => null, error => error));
  assert.equal(refusedInstall?.code, 'update.channelUnconfigured', 'A direct native call cannot install from an implicit publisher');
  for (const theme of ['浅色', '深色']) {
    await page.getByRole('tab', { name: '常规', exact: true }).click();
    await page.getByRole('button', { name: theme, exact: true }).click();
    await page.getByRole('tab', { name: '关于', exact: true }).click();
    await page.getByRole('status').filter({ hasText: '当前为本地维护版本' }).waitFor();
    assert.equal(await page.getByRole('button', { name: '检查更新', exact: true }).isDisabled(), true);
    const automatic = page.getByRole('checkbox', { name: 'Fury 启动时及之后每 6 小时检查更新', exact: true });
    assert.equal(await automatic.isDisabled(), true);
    assert.equal(await automatic.isChecked(), false);
    assert.equal(await page.getByText('已是最新版本。', { exact: true }).count(), 0, 'No feed evidence is not an up-to-date verdict');
    for (const [width, height] of [[900, 560], [1280, 800]]) {
      await page.setViewportSize({ width, height });
      await page.getByRole('status').filter({ hasText: '当前为本地维护版本' }).scrollIntoViewIfNeeded();
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.screenshot({ path: resolve(`dist-win/update-channel-${theme === '深色' ? 'dark' : 'light'}-${width}.png`) });
    }
  }
  assert.equal(await page.evaluate(() => localStorage.getItem('fury.update.auto')), autoPreference, 'Readiness does not overwrite the operator preference');
  await page.getByRole('button', { name: '完成', exact: true }).focus();
  await page.keyboard.press('Escape');
  assert.equal(await page.getByRole('button', { name: '设置', exact: true }).evaluate(e => document.activeElement === e), true);
  console.log('UPDATE_CHANNEL_NATIVE: PASS (real native check/install guards; no implicit publisher; explicit local-build state, disabled unbound controls, preference preserved; themes/CSS widths/keyboard; no unsigned fallback)');
  assert.deepEqual(errors, []);
  console.log('FRONT_NETWORK_NATIVE: PASS (real Tauri/agent, read-only system discovery, validation, 429 vs verified, timeout/busy, stale-result reset, follow save/reopen, credentials cleared, manual recovery, keyboard, dark/light, errors=0)');
  console.log('NATIVE_VIEWPORT='+JSON.stringify(metrics.viewport));
  console.log('SYSTEM_FIXED_CANDIDATES='+systemCandidateCount+'; primary-action contrast >=4.5:1 in both themes');
  console.log('SYSTEM_APPLY_DISCARD='+(systemCandidateCount ? 'PASS (actual system candidate)' : 'NOT RUN (current OS has no supported enabled fixed entry)'));
} finally { await browser.close(); }
