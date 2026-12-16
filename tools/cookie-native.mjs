// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';

export function evidence(name) {
  const isolated = process.env.FURY_COOKIE_ISOLATED === '1' || process.env.FURY_COOKIE_PREVIEW_FILE;
  return resolve(isolated ? process.env.FURY_COOKIE_EXPORT_HOME : 'dist-win', name);
}

export async function verifyEntry(page) {
  await page.waitForLoadState('domcontentloaded');
  const index = process.env.FURY_WORKSPACE_INDEX || new URL('../desktop/dist/index.html', import.meta.url);
  const entry = readFileSync(index, 'utf8').match(/src="\/assets\/([^"/]+\.js)"/)?.[1];
  assert.ok(entry, 'Missing Vite entry in the expected build');
  assert.equal(await page.locator('script[type=module]').getAttribute('src'), '/assets/' + entry);
  console.log(`COOKIE_NATIVE_ENTRY: PASS ${entry}`);
  return entry;
}
