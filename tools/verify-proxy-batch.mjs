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
console.log('PROXY_BATCH_QUEUE: PASS');
