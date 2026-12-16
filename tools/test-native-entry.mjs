// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {existsSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {homedir, tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {after, before, beforeEach, test} from 'node:test';
import {pathToFileURL} from 'node:url';
import {verifyEntry} from './cookie-native.mjs';

const {chromium} = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT ||
  join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const previousIndex = process.env.FURY_WORKSPACE_INDEX;
const scratchBase = resolve(tmpdir());
let home, browser, page, base;
const server = createServer((request, response) => {
  const path = new URL(request.url, 'http://localhost').pathname;
  if (path.startsWith('/assets/')) {
    response.writeHead(200, {'Content-Type':'text/javascript'});
    response.end(`window.loadedEntry = ${JSON.stringify(path)};`);
  } else {
    response.writeHead(200, {'Content-Type':'text/html'});
    response.end(path === '/missing' ? '<h1>No module</h1>' :
      `<script type="module" src="/assets/entry-${path === '/stale' ? 'old' : 'current'}.js"></script>`);
  }
});

before(async () => {
  home = mkdtempSync(join(scratchBase, 'fury-native-entry-'));
  writeFileSync(join(home, 'index.html'), '<script type="module" src="/assets/entry-current.js"></script>');
  writeFileSync(join(home, 'malformed.html'), '<h1>No built entry</h1>');
  await new Promise((done, fail) => { server.once('error', fail); server.listen(0, '127.0.0.1', done); });
  base = `http://127.0.0.1:${server.address().port}`;
  browser = await chromium.launch({channel:'msedge', headless:true});
  page = await browser.newPage();
  page.setDefaultTimeout(1500);
});

beforeEach(() => { process.env.FURY_WORKSPACE_INDEX = join(home, 'index.html'); });

after(async () => {
  try { await browser?.close(); }
  finally {
    if (server.listening) await new Promise((done, fail) => server.close(error => error ? fail(error) : done()));
    if (previousIndex === undefined) delete process.env.FURY_WORKSPACE_INDEX;
    else process.env.FURY_WORKSPACE_INDEX = previousIndex;
    if (home) {
      assert.equal(dirname(home), scratchBase);
      rmSync(home, {recursive:true});
      assert.equal(existsSync(home), false);
      console.log('NATIVE_ENTRY_FIXTURE_CLEANUP: PASS');
    }
  }
});

test('the explicit embedded index matches the actual loaded module outside the repository cwd', async () => {
  const cwd = process.cwd();
  try {
    process.chdir(home);
    await page.goto(base);
    assert.equal(await page.evaluate(() => window.loadedEntry), '/assets/entry-current.js');
    assert.equal(await verifyEntry(page), 'entry-current.js');
  } finally { process.chdir(cwd); }
});

test('a successfully loaded stale module fails the current build check', async () => {
  await page.goto(base + '/stale');
  assert.equal(await page.evaluate(() => window.loadedEntry), '/assets/entry-old.js');
  await assert.rejects(verifyEntry(page), {code:'ERR_ASSERTION'});
});

test('a missing explicit index fails without falling back to historical dist', async () => {
  process.env.FURY_WORKSPACE_INDEX = join(home, 'absent.html');
  await page.goto(base);
  await assert.rejects(verifyEntry(page), {code:'ENOENT'});
});

test('an explicit index without a built module fails', async () => {
  process.env.FURY_WORKSPACE_INDEX = join(home, 'malformed.html');
  await page.goto(base);
  await assert.rejects(verifyEntry(page), /Missing Vite entry/);
});

test('a page without the expected module fails', async () => {
  await page.goto(base + '/missing');
  await assert.rejects(verifyEntry(page), /Timeout/);
});
