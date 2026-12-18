// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {randomUUID} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';

// Fixture readback uses the same signed export as the desktop product.
export async function readCookieExport(invoke, target) {
  const scope = {kind:'all'}, format = 'json';
  const preview = await invoke('manage_cookies', {...target, requestId:randomUUID(),
    operation:{action:'export_preview', scope, format}});
  assert.equal(preview.complete, true, 'Fixture export requires complete partition provenance');
  assert.equal(preview.formats.json.allowed, true, 'Fixture export requires lossless JSON');
  if (preview.count === 0) return {cookies:[]};
  const result = await invoke('finish_cookie_export', {...target, requestId:randomUUID(), save:false,
    operation:{action:'export_read', scope, format, token:preview.token, ack:true}});
  const cookies = JSON.parse(result.text);
  assert.equal(Array.isArray(cookies), true);
  assert.equal(result.complete, true);
  assert.equal(cookies.length, preview.count, 'Fixture export count matches the signed preview');
  return {cookies};
}

export function assertCookieRecords(actual, expected) {
  const identity = cookie => JSON.stringify([cookie.domain, cookie.name, cookie.path,
    cookie.partition?.storeId, cookie.partition?.firstPartyDomain,
    cookie.partitionKey?.topLevelSite, cookie.partitionKey?.hasCrossSiteAncestor]);
  const sorted = rows => [...rows].sort((a,b)=>identity(a).localeCompare(identity(b)));
  assert.deepEqual(sorted(actual), sorted(expected), 'Every native Cookie identity, value, lifetime and flag is retained');
}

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
