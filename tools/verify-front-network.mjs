// SPDX-License-Identifier: AGPL-3.0-or-later
// Real packaged WebView + Tauri + agent, started by verify-front-network.py.
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint, port, origin] = process.argv.slice(2);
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
  assert.deepEqual(errors, []);
  console.log('FRONT_NETWORK_NATIVE: PASS (real Tauri/agent, read-only system discovery, validation, 429 vs verified, timeout/busy, stale-result reset, follow save/reopen, credentials cleared, manual recovery, keyboard, dark/light, errors=0)');
  console.log('NATIVE_VIEWPORT='+JSON.stringify(metrics.viewport));
  console.log('SYSTEM_FIXED_CANDIDATES='+systemCandidateCount+'; primary-action contrast >=4.5:1 in both themes');
  console.log('SYSTEM_APPLY_DISCARD='+(systemCandidateCount ? 'PASS (actual system candidate)' : 'NOT RUN (current OS has no supported enabled fixed entry)'));
} finally { await browser.close(); }
