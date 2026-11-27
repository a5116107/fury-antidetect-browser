// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(new URL('../desktop/package.json', import.meta.url));
const ts = require('typescript');
const source = readFileSync(new URL('../desktop/src/proxyBatch.ts', import.meta.url), 'utf8');
const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ES2022 } }).outputText;
const { runProxyBatch } = await import(`data:text/javascript;base64,${Buffer.from(js).toString('base64')}`);
const tick = () => new Promise(resolve => setTimeout(resolve, 5));

let active = 0, peak = 0, complete = 0;
const progress = [];
await runProxyBatch(Array.from({ length: 11 }, (_, i) => i), async () => {
  peak = Math.max(peak, ++active); await tick(); active--; complete++;
}, (done, total) => progress.push([done, total]), new AbortController().signal);
assert.equal(peak, 3); assert.equal(complete, 11); assert.equal(active, 0);
assert.deepEqual(progress, Array.from({ length: 11 }, (_, i) => [i + 1, 11]));
console.log('PASS batch checks have at most three active jobs and monotonic progress');

const abort = new AbortController();
let launched = 0, finished = 0;
await runProxyBatch(Array.from({ length: 20 }, (_, i) => i), async () => {
  launched++; await tick(); abort.abort(); finished++;
}, () => {}, abort.signal);
assert.equal(launched, 3); assert.equal(finished, 3);
console.log('PASS cancellation stops the queue and drains all already-started checks');

active = 0; complete = 0;
await assert.rejects(runProxyBatch([0, 1, 2, 3], async n => {
  active++; await tick(); active--; complete++;
  if (n === 0) throw new Error('fixture failure');
}, () => {}, new AbortController().signal), /Some checks failed/);
assert.equal(active, 0); assert.equal(complete, 4);
console.log('PASS thrown check errors are reported only after active jobs finish');

const loadPure = async (file, transform = text => text) => {
  const source = transform(readFileSync(new URL(file, import.meta.url), 'utf8'));
  const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ES2022 } }).outputText;
  return import(`data:text/javascript;base64,${Buffer.from(js).toString('base64')}`);
};
const { proxyUrl } = await loadPure('../desktop/src/proxyUrl.ts');
const url = proxyUrl('socks5', '2001:db8::1', 1080, 'fixture;user', 'p@ss:+%40');
const parsed = new URL(url);
assert.equal(parsed.hostname, '[2001:db8::1]');
assert.equal(decodeURIComponent(parsed.username), 'fixture;user');
assert.equal(decodeURIComponent(parsed.password), 'p@ss:+%40');
console.log('PASS form URI generation brackets IPv6 and encodes credentials exactly once');

const pending = [];
const sniffs = [];
globalThis.__proxyApiFixture = {
  parseProxyLine: () => new Promise(resolve => pending.push(resolve)),
  sniffProxyKind: () => new Promise(resolve => sniffs.push(resolve)),
};
try {
  const { spreadPastedProxy } = await loadPure('../desktop/src/proxyLine.ts',
    text => text.replace('import { api } from "./api";', 'const api = globalThis.__proxyApiFixture;'));
  const input = { value: '', selectionStart: 0, selectionEnd: 0 };
  const applied = [];
  const event = text => ({ currentTarget: input, clipboardData: { getData: () => text }, preventDefault() {} });
  const apply = value => { applied.push(value); input.value = value.host; };
  const row = host => ({ kind: 'http', host, port: 80, shape: 'HostPort', username: null, password: null });
  spreadPastedProxy(apply)(event('first:80'));
  // A second render creates another handler but must still invalidate the first.
  spreadPastedProxy(apply)(event('second:80'));
  pending[1](row('second')); await tick();
  pending[0](row('first')); await tick();
  assert.equal(applied.length, 1); assert.equal(input.value, 'second');
  spreadPastedProxy(apply)(event('HOST,1080,USER,PASSWORD'));
  assert.equal(pending.length, 3, 'CSV paste must reach the shared parser');
  input.value = 'manually-edited'; pending[2](row('csv')); await tick();
  assert.equal(input.value, 'manually-edited'); assert.equal(applied.length, 1);
  console.log('PASS mixed-format single paste rejects stale responses across renders and preserves newer typing');
} finally { delete globalThis.__proxyApiFixture; }
const { proxyState, matchesProxy, proxyObservation, validProxyEndpoint, scopedSelection, draftWriter, remainingDraft } = await loadPure('../desktop/src/proxyExperience.ts');
assert.equal(proxyState(), 'unchecked');
assert.equal(proxyState({ ok: true }, true), 'checking');
assert.equal(proxyState({ ok: false, proxy_ok: true, checker_status: 429 }), 'limited');
assert.equal(proxyState({ ok: false }), 'failed');
assert.equal(proxyState({ ok: true, checked_at: 1 }, false, 16 * 60_000), 'stale');
assert.equal(proxyState({ ok: true, route_changed: true }), 'stale');
for (const port of [0, -1, 65536, 1.5, '1e3', '']) assert.equal(validProxyEndpoint('host', port), false);
assert.equal(validProxyEndpoint('HOST', '1080'), true);
assert.equal(validProxyEndpoint('[2001:db8::1]', 65535), true);
assert.equal(validProxyEndpoint('http://host', 80), false);
const proxy = { id: 'one', name: 'Singapore', kind: 'socks5', host: 'gateway', port: 1080, last_check: { ok: true, ip: '203.0.113.42', country: 'SG' } };
const filters = { query: '', state: '', protocol: '', country: '', usage: '' };
assert.equal(matchesProxy(proxy, { ...filters, query: 'SING', usage: 'unused' }, proxy.last_check, false, 0), true);
assert.equal(matchesProxy(proxy, { ...filters, state: 'failed' }, proxy.last_check, false, 0), false);
assert.equal(matchesProxy(proxy, { ...filters, country: 'SG', protocol: 'http' }, proxy.last_check, false, 0), false);
assert.deepEqual(scopedSelection([proxy], new Set(['one', 'hidden'])), [proxy]);
assert.equal(proxyObservation(proxy, { action: 'check', status: 'pending', afterRotation: true }), undefined);
assert.equal(proxyObservation(proxy, { action: 'rotate', status: 'error' }), proxy.last_check);
console.log('PASS unified verdicts distinguish lookup limits/staleness; filters and batch actions stay scoped');
const writes = [];
const writer = draftWriter(async value => { await tick(); writes.push(value); });
await Promise.all([writer.write({ text: 'first' }), writer.write({ text: 'second' }), writer.write(null)]);
assert.deepEqual(writes, [{ text: 'first' }, { text: 'second' }, null]);
const draft = { text: 'saved\nfailed\nnot selected', protocol: 'auto', prefix: '', checker: 'quick', custom: '', selected: [1, 2] };
assert.deepEqual(remainingDraft(draft, new Set([1])), { ...draft, text: 'failed\nnot selected', selected: [1] });
console.log('PASS encrypted draft writes serialize; handled rows are removed without losing remaining selection');
console.log('PROXY_BATCH_QUEUE: PASS');

// Optional real native WebView checks. Reuse the installed browser tool's
// Playwright dependency: no project runtime dependency or replacement page.
if (process.argv.includes('--cdp')) {
  const path = await import('node:path');
  const browserRequire = createRequire(path.join(process.env.APPDATA, 'npm/node_modules/agent-browser/package.json'));
  const { chromium } = browserRequire('playwright-core');
  const port = process.argv[process.argv.indexOf('--cdp') + 1];
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  try {
    const page = browser.contexts().flatMap(c => c.pages()).find(p => /tauri|localhost/.test(p.url()));
    assert.ok(page, 'Native Tauri WebView must be the target');
    if (process.argv.includes('--choose-checker')) {
      const id = process.argv[process.argv.indexOf('--choose-checker') + 1];
      await page.locator(`#${id}`).selectOption('custom');
      await page.locator(`#${id}-url`).waitFor();
      console.log('PASS native WebView selects the scoped custom checker');
    } else {
    const failures = [], consoleErrors = [], failedRequests = [];
    page.on('pageerror', e => failures.push(e.message));
    page.on('console', e => { if (e.type() === 'error') consoleErrors.push(e.text()); });
    page.on('requestfailed', r => failedRequests.push(r.url().split('?')[0]));
    await page.getByRole('button', { name: '前往环境绑定', exact: true }).click();
    const profileRow = () => page.getByRole('row').filter({ hasText: 'Proxy guard fixture' });
    await profileRow().getByRole('button', { name: '编辑', exact: true }).click();
    await page.getByRole('tab', { name: '代理', exact: true }).click();
    await page.getByRole('button', { name: '已保存', exact: true }).click();
    await page.locator('#p-proxy').click();
    await page.getByRole('option').filter({ hasText: 'socks.exit.invalid' }).first().click();
    await page.getByRole('button', { name: '保存', exact: true }).click();
    await page.locator('#p-proxy').waitFor({ state: 'detached' });
    await profileRow().getByRole('button', { name: '编辑', exact: true }).click();
    await page.getByRole('tab', { name: '代理', exact: true }).click();
    assert.match(await page.locator('#p-proxy').textContent(), /socks.exit.invalid/);
    await page.getByRole('button', { name: '取消', exact: true }).click();
    await page.getByRole('navigation').getByRole('button', { name: '代理', exact: true }).click();
    const assigned = page.locator('.proxyInventory tbody tr').filter({ hasText: 'socks.exit.invalid' }).filter({ hasText: /1 个环境/ });
    await assigned.first().waitFor();
    assert.equal(await assigned.first().getByRole('button', { name: '删除', exact: true }).isDisabled(), true);
    console.log('PASS native product journey: import handoff, assign saved proxy, reopen persisted profile and protect its proxy from deletion');
    await page.getByRole('button', { name: '设置前置代理', exact: true }).click();
    const frontPort = page.locator('#front-proxy-port');
    await frontPort.waitFor();
    const savedPort = await frontPort.inputValue();
    await frontPort.fill('65536');
    await page.getByRole('button', { name: '完成', exact: true }).click();
    await page.locator('#ask-confirm').waitFor();
    await page.keyboard.press('Escape');
    await page.locator('#ask-confirm').waitFor({ state: 'detached' });
    assert.equal(await frontPort.inputValue(), '65536');
    await page.getByRole('button', { name: '完成', exact: true }).click();
    await page.locator('#ask-confirm').click();
    await frontPort.waitFor({ state: 'detached' });
    await page.getByRole('button', { name: '设置前置代理', exact: true }).click();
    await frontPort.waitFor();
    assert.equal(await frontPort.inputValue(), savedPort);
    await page.getByRole('button', { name: '完成', exact: true }).click();
    console.log('PASS native front settings protect unsaved changes; discard/reopen preserves the saved connection');
    await page.locator('#proxy-search').fill('no-matching-proxy.invalid');
    await page.getByText('没有符合筛选条件的代理。', { exact: true }).waitFor();
    await page.getByRole('button', { name: '清除筛选', exact: true }).click();
    await page.getByRole('button', { name: '新建代理', exact: true }).click();
    await page.locator('#f-host').fill('fixture.invalid');
    await page.locator('#f-port').fill('1080');
    await page.locator('#f-host').press('Escape');
    const confirmation = page.getByRole('dialog', { name: '丢弃此代理的未保存修改？' });
    await confirmation.waitFor();
    await confirmation.locator('#ask-confirm').focus();
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.textContent), '取消');
    await page.keyboard.press('Escape');
    await confirmation.waitFor({ state: 'detached' });
    assert.equal(await page.locator('#f-port').inputValue(), '1080');
    await page.getByRole('button', { name: '取消', exact: true }).click();
    await page.locator('#ask-confirm').click();
    await page.locator('#f-host').waitFor({ state: 'detached' });
    console.log('PASS native WebView keyboard Escape cancels confirmation without losing fields; Tab stays inside the confirmation');
    const bounds = await page.evaluate(() => {
      const controls = [...document.querySelectorAll('.proxyFilters input,.proxyFilters select,.proxyBatchBar button,.proxyBatchBar select')];
      return controls.every(e => { const r = e.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth + 1; });
    });
    assert.equal(bounds, true, 'Inventory controls must fit the native viewport');
    const palette = await page.evaluate(() => {
      const s = getComputedStyle(document.documentElement);
      return Object.fromEntries(['--surface', '--text', '--text-dim', '--ok', '--warn'].map(k => [k, s.getPropertyValue(k).trim()]));
    });
    const lum = hex => {
      const rgb = hex.replace('#', '').match(/../g).map(n => parseInt(n, 16) / 255).map(n => n <= .04045 ? n / 12.92 : ((n + .055) / 1.055) ** 2.4);
      return rgb.reduce((sum, n, i) => sum + n * [.2126, .7152, .0722][i], 0);
    };
    const bg = lum(palette['--surface']);
    for (const token of ['--text', '--text-dim', '--ok', '--warn']) {
      const fg = lum(palette[token]), ratio = (Math.max(fg, bg) + .05) / (Math.min(fg, bg) + .05);
      assert.ok(ratio >= 4.5, `${token} contrast ${ratio.toFixed(2)} below 4.5`);
    }
    await page.screenshot({ path: 'dist-win/proxy-experience-inventory.png' });
    assert.deepEqual(failures, []); assert.deepEqual(consoleErrors, []); assert.deepEqual(failedRequests, []);
    console.log('PASS native WebView DOM/overflow/contrast; page errors 0, console errors 0, failed requests 0');
    console.log('PROXY_NATIVE_CDP: PASS');
    }
  } finally { await browser.close(); }
}
