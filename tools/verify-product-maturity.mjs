// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { existsSync, readdirSync, readFileSync } from 'node:fs';

const modulePath = process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs');
const { chromium } = await import(pathToFileURL(modulePath));
const cache = join(process.env.LOCALAPPDATA, 'ms-playwright');
const executablePath = readdirSync(cache).filter(n => /^chromium-\d+$/.test(n))
  .sort((a, b) => Number(b.split('-')[1]) - Number(a.split('-')[1]))
  .flatMap(n => [join(cache, n, 'chrome-win64/chrome.exe'), join(cache, n, 'chrome-win/chrome.exe')]).find(existsSync);
assert.ok(executablePath, 'Use an already installed Chromium; this verifier installs nothing');
const browser = await chromium.launch({ executablePath, headless: true });
const errors = [];
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  page.on('pageerror', e => errors.push(e.message));
  await page.goto(process.argv[2] || 'http://127.0.0.1:5275/prototypes/product-maturity.html');
  const names = ['网络连接', '环境', '代理资源', '任务中心', '流程工作台', '开放接口', '内核管理', '团队与数据'];
  for (const name of names) {
    await page.getByRole('navigation').getByRole('button', { name, exact: true }).click();
    assert.equal(await page.locator('#title').textContent(), name);
    for (const state of ['default', 'empty', 'loading', 'error']) {
      await page.locator('#state').selectOption(state);
      assert.ok((await page.locator('#screen').innerText()).length > 20);
      if (state !== 'default') {
        await page.locator('#screen button').click();
        assert.equal(await page.locator('#state').inputValue(), 'default');
      }
    }
  }
  await page.getByRole('navigation').getByRole('button', { name: '网络连接', exact: true }).click();
  await page.getByRole('button', { name: '读取系统代理', exact: true }).click();
  await page.getByRole('button', { name: '使用此入口', exact: true }).click();
  assert.match(await page.locator('#feedback').innerText(), /尚未|保存后才生效/);
  await page.getByRole('button', { name: '测试入口', exact: true }).click();
  assert.match(await page.locator('#result').innerText(), /最终出口尚未检查/);
  await page.screenshot({ path: resolve('dist-win/product-maturity-prototype.png'), fullPage: true });
  for (const theme of ['light', 'dark']) {
    if (await page.locator('html').getAttribute('data-theme') !== theme) await page.locator('#theme').click();
    await page.setViewportSize({ width: 900, height: 560 });
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
  const html = readFileSync('docs/project/prototypes/product-maturity.html', 'utf8');
  for (const link of html.matchAll(/(?:href|src)="([^"#]+)"/g)) {
    if (!/^https?:/.test(link[1])) assert.ok(existsSync(resolve('docs/project/prototypes', link[1])), 'Local prototype link exists');
  }
  assert.deepEqual(errors, []);
  console.log('PRODUCT_MATURITY_PROTOTYPE: PASS (8 pages, 32 states, recovery controls, 2 themes, 900x560/1280x800, local links, page errors=0)');
} finally { await browser.close(); }
