// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import { homedir } from 'node:os';
import { pathToFileURL } from 'node:url';

const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT ||
  `${homedir()}/AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs`));
const [endpoint, poolA, batchOne, batchTwo, editorProfile, recoveryName] = process.argv.slice(2);
const browser = await chromium.connectOverCDP(endpoint);
const page = browser.contexts()[0].pages()[0];
const errors = [];
page.on('pageerror', error => errors.push(error.message));
page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });

const button = name => page.getByRole('button', { name, exact: true });
const navButton = name => page.getByRole('navigation').getByRole('button', { name, exact: true });
const wait = async (predicate, message, timeout = 12000) => {
  const end = Date.now() + timeout;
  while (Date.now() < end) {
    if (await predicate()) return;
    await page.waitForTimeout(80);
  }
  assert.fail(message);
};
const setTheme = async theme => {
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: theme, exact: true }).click();
  await button('完成').click();
};
const openPools = async () => {
  const toggle = button('管理资源池');
  if (!(await page.locator('.proxyPoolContent').count())) await toggle.click();
  await page.locator('.proxyPoolContent').waitFor();
};
const poolCard = name => page.locator('.proxyPoolCard').filter({ hasText: name });
const profileRow = name => page.locator('tr[data-row]').filter({ has: page.getByRole('checkbox', { name, exact: true }) });

try {
  await page.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(() => !!window.__TAURI_INTERNALS__), true);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('combobox', { name: '语言' }).selectOption('zh');
  await button('完成').click();
  await navButton('代理').click();
  await openPools();

  const north = poolCard('Residential North');
  let members = north.locator('.proxyPoolMembers > li');
  assert.equal(await members.count(), 2);
  assert.match(await members.nth(0).innerText(), /Pool North/);
  await members.nth(0).getByRole('button', { name: '下移', exact: true }).focus();
  await page.keyboard.press('Enter');
  await wait(async () => (await members.nth(0).innerText()).includes('Pool South'), 'Pool priority did not save after keyboard activation');
  assert.equal(await members.nth(0).locator('.proxyPoolPriority').innerText(), '1');
  await page.screenshot({ path: resolve('dist-win/proxy-pools-order.png') });

  await button('收起资源池').click();
  await page.getByRole('checkbox', { name: 'Pool Candidate', exact: true }).check();
  await button('管理资源池').click();
  await page.getByLabel('资源池名称', { exact: true }).fill('UI-created pool');
  await button('用所选代理创建资源池').click();
  await wait(async () => await poolCard('UI-created pool').count() === 1, 'Selected saved proxy was not added to a new pool');
  assert.match(await poolCard('UI-created pool').innerText(), /Pool Candidate/);
  await page.getByRole('checkbox', { name: 'Pool Candidate', exact: true }).uncheck();
  console.log('PASS native pool management: selected-proxy creation, persistent priority, keyboard order controls');

  await navButton('环境').click();
  const editorRow = profileRow('Pool editor profile');
  await editorRow.getByRole('button', { name: '编辑', exact: true }).click();
  const dialog = page.getByRole('dialog').filter({ has: page.getByRole('tab', { name: '代理', exact: true }) });
  await dialog.getByRole('tab', { name: '代理', exact: true }).click();
  await dialog.getByRole('button', { name: '代理资源池', exact: true }).click();
  const poolPicker = dialog.locator('#p-proxy-pool');
  await wait(async () => await poolPicker.isEnabled(), 'Profile proxy-pool choices did not finish loading');
  await poolPicker.click();
  await page.getByRole('option', { name: /Residential North/ }).click();
  await dialog.locator('.modalFoot button.primary').click();
  await wait(async () => await profileRow('Pool editor profile').getByText('Residential North', { exact: true }).count() === 1,
    'Edited profile did not retain its saved pool assignment');
  console.log('PASS native profile editor: pool assignment is saved and rendered in the profile list');

  await profileRow('Pool batch one').getByRole('checkbox', { name: 'Pool batch one', exact: true }).check();
  await profileRow('Pool batch two').getByRole('checkbox', { name: 'Pool batch two', exact: true }).check();
  const bulkPool = page.getByRole('combobox', { name: '分配资源池', exact: true });
  await bulkPool.click();
  await page.getByRole('option', { name: /Residential North/ }).click();
  const review = page.locator('.poolAssignmentModal');
  await review.waitFor();
  assert.equal(await review.locator('.poolAssignmentStatus').count(), 2);
  assert.equal(await review.getByText('可分配', { exact: true }).count(), 2);
  await review.getByRole('button', { name: '分配给可处理环境', exact: true }).click();
  await wait(async () => await review.getByText('已分配', { exact: true }).count() === 2,
    'Batch pool assignment did not report each completed row');
  await review.getByRole('button', { name: '关闭', exact: true }).click();
  await wait(async () => await page.getByRole('checkbox', { name: 'Pool batch one', exact: true }).count() === 1,
    'Batch assignment did not return to the profile list');
  console.log('PASS native bulk assignment: per-profile preview and per-row save outcome');

  await navButton('代理').click();
  await openPools();
  const recovery = poolCard('Recovery Fixture');
  await recovery.getByText('需要确认恢复', { exact: true }).waitFor();
  await recovery.getByRole('button', { name: '确认已关闭并释放', exact: true }).click();
  const ask = page.locator('.askScrim');
  await ask.waitFor();
  assert.ok((await ask.innerText()).includes(recoveryName));
  await ask.locator('#ask-confirm').click();
  await wait(async () => await recovery.getByText('可用', { exact: true }).count() === 1,
    'Confirmed recovery did not make the endpoint available');
  assert.deepEqual(errors, []);
  console.log('PASS native recovery: profile/PID confirmation is required before returning a proxy');

  for (const [label, file] of [['浅色', 'proxy-pools-light.png'], ['深色', 'proxy-pools-dark.png']]) {
    await setTheme(label);
    await page.screenshot({ path: resolve(`dist-win/${file}`) });
  }
  await page.setViewportSize({ width: 900, height: 560 });
  await wait(async () => await page.evaluate(() => innerWidth === 900 && innerHeight === 560), '900x560 WebView size');
  const overflow = await page.locator('.proxyPoolShelf button, .proxyPoolShelf input, .proxyPoolShelf select').evaluateAll(elements =>
    elements.filter(element => element.getClientRects().length).some(element => {
      const rect = element.getBoundingClientRect();
      return rect.left < -1 || rect.right > innerWidth + 1;
    }));
  assert.equal(overflow, false, 'A pool control overflows the 900px workspace');
  await page.screenshot({ path: resolve('dist-win/proxy-pools-minimum.png') });
  console.log('PASS native pool UI: dark/light themes, labeled keyboard actions, 900x560 controls fit');
} catch (error) {
  const diagnostic = await page.evaluate(async id => {
    const invoke = window.__TAURI_INTERNALS__?.invoke;
    if (!invoke) return { native: false };
    const [pools, profiles] = await Promise.all([
      invoke('proxy_pools').catch(problem => ({ error: String(problem) })),
      invoke('profiles', { projectId: null, origin: 'local' }).catch(problem => ({ error: String(problem) })),
    ]);
    return {
      pickerDisabled: document.querySelector('#p-proxy-pool')?.disabled ?? null,
      pools: Array.isArray(pools) ? pools.map(pool => pool.name) : pools,
      profile: Array.isArray(profiles) ? profiles.find(profile => profile.id === id) : profiles,
    };
  }, editorProfile).catch(problem => ({ error: String(problem) }));
  console.error('Proxy pool native UI diagnostics:', JSON.stringify(diagnostic));
  await page.screenshot({ path: resolve('dist-win/proxy-pools-failed.png') });
  throw error;
} finally {
  await browser.close();
}
