// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import {verifyEntry} from './cookie-native.mjs';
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
const { proxyState, matchesProxy, proxyObservation, proxyExitCountry, groupProxiesByExit, proxyChoiceIdentity, validProxyEndpoint, scopedSelection, draftWriter, remainingDraft, readWithin } = await loadPure('../desktop/src/proxyExperience.ts');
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
for (const result of [{ ok: false }, { ok: false, proxy_ok: true }, { ok: true, route_changed: true }]) {
  assert.equal(matchesProxy(proxy, { ...filters, state: 'attention' }, result, false, 0), true);
}
assert.equal(matchesProxy(proxy, { ...filters, state: 'attention' }, proxy.last_check, false, 0), false);
assert.equal(matchesProxy(proxy, { ...filters, country: 'SG', protocol: 'http' }, proxy.last_check, false, 0), false);
assert.deepEqual(scopedSelection([proxy], new Set(['one', 'hidden'])), [proxy]);
assert.equal(proxyObservation(proxy, { action: 'check', status: 'pending', afterRotation: true }), undefined);
assert.equal(proxyObservation(proxy, { action: 'rotate', status: 'error' }), proxy.last_check);
const latest={...proxy,last_check:{ok:true,country:'SG',checked_at:200}};
assert.equal(proxyObservation(latest,{action:'check',status:'error',checkedAt:100}),latest.last_check,'A stale UI action must not hide a newer saved check');
assert.equal(proxyObservation(latest,{action:'check',status:'error',checkedAt:300}).ok,false,'A newer active-session verdict still wins');
const sessionProxy = { ...proxy, session: { requested_country: 'US', label: 'SID-digest01' } };
assert.equal(matchesProxy(sessionProxy, { ...filters, session: 'dynamic', query: 'SID-digest01' }, undefined, false, 0), true);
assert.equal(matchesProxy(sessionProxy, { ...filters, session: 'fixed' }, undefined, false, 0), false);
assert.equal(matchesProxy(proxy, { ...filters, session: 'fixed' }, undefined, false, 0), true);
console.log('PASS unified verdicts distinguish lookup limits/staleness; filters and batch actions stay scoped');
const unknown={...proxy,id:'unknown',last_country:null,last_check:undefined,session:{requested_country:'US'}};
const us={...proxy,id:'us',last_country:'us',last_check:undefined};
assert.equal(proxyExitCountry(unknown),'');
assert.equal(proxyExitCountry(us),'US');
assert.equal(proxyExitCountry({...us,last_check:{ok:true,country:'SG'}}),'SG');
assert.equal(proxyExitCountry({...unknown,last_country:'unknown'}),'');
assert.deepEqual(groupProxiesByExit([us,proxy,unknown,{...proxy,id:'sg2'}]).map(g=>[g.country,g.rows.map(p=>p.id)]),[['SG',['one','sg2']],['US',['us']],['',['unknown']]]);
assert.deepEqual(groupProxiesByExit([us],()=>({ok:true,country:'JP'})).map(g=>g.country),['JP']);
assert.equal(matchesProxy(unknown,{...filters,country:'unknown'},undefined,false,0),true);
assert.equal(matchesProxy(us,{...filters,country:'US'},undefined,false,0),true);
assert.deepEqual(groupProxiesByExit([]),[]);
console.log('PASS automatic exit groups follow observed countries, preserve row order and keep requested-only regions unknown');
const sameGateway={...proxy,name:'gateway:1080',username:'SECRET_ACCOUNT',password:'SECRET_PASSWORD',rotate_url:'https://rotate.invalid/SECRET_TOKEN'};
const firstIdentity=proxyChoiceIdentity({...sameGateway,id:'first-id',session:{label:'SID-digest01'}});
const secondIdentity=proxyChoiceIdentity({...sameGateway,id:'second-id',session:{label:'SID-digest02'}});
assert.notEqual(firstIdentity,secondIdentity,'Same-gateway sessions need distinguishable labels');
assert.doesNotMatch(firstIdentity,/SECRET|rotate\.invalid/,'A picker label never exposes credential or rotation fields');
assert.notEqual(proxyChoiceIdentity({...sameGateway,id:'first-id'}),proxyChoiceIdentity({...sameGateway,id:'second-id'}));
console.log('PASS saved-proxy choice identities distinguish same-gateway sessions without credentials');
assert.equal(await readWithin(Promise.resolve('ready'),'slow',20),'ready');
await assert.rejects(readWithin(new Promise(()=>{}),'slow',10),/slow/);
await assert.rejects(readWithin(Promise.reject(new Error('read failed')),'slow',20),/read failed/);
console.log('PASS read deadlines release loading and retain the real failure without replaying requests');
const writes = [];
const writer = draftWriter(async value => { await tick(); writes.push(value); });
await Promise.all([writer.write({ text: 'first' }), writer.write({ text: 'second' }), writer.write(null)]);
assert.deepEqual(writes, [{ text: 'first' }, null]);
let recovered=false;
const failingWriter=draftWriter(async value=>{if(value?.text==='fail')throw new Error('vault locked');recovered=true;});
await assert.rejects(failingWriter.write({text:'fail'}),/vault locked/);
await failingWriter.write(null);
assert.equal(recovered,true,'A failed save must not poison the next clear');
const draft = { text: 'saved\nfailed\nnot selected', protocol: 'auto', prefix: '', checker: 'quick', custom: '', selected: [1, 2] };
assert.deepEqual(remainingDraft(draft, new Set([1])), { ...draft, text: 'failed\nnot selected', selected: [1] });
console.log('PASS encrypted drafts serialize and coalesce superseded writes; handled rows retain selection');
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
    await verifyEntry(page);
    assert.ok(page, 'Native Tauri WebView must be the target');
    const verifySavedPicker = async () => {
      const sidebarWidth=await page.locator('.sidebar').evaluate(e=>e.getBoundingClientRect().width);
      await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
      const profileRow = () => page.getByRole('row').filter({ hasText: 'Proxy guard fixture' });
      await profileRow().getByRole('button', { name: '编辑', exact: true }).click();
      assert.equal(await page.locator('.sidebar').evaluate(e=>e.getBoundingClientRect().width),sidebarWidth,'Navigation must not shift the shared sidebar');
      await page.getByRole('tab', { name: '代理', exact: true }).click();
      await page.getByRole('button', { name: '已保存', exact: true }).click();
      await page.locator('#p-proxy-country:not(:disabled)').waitFor();
      await page.locator('#p-proxy').click();
      await page.getByRole('listbox').getByRole('option').filter({hasText:'— 无 —'}).click();
      await page.locator('#p-proxy-country').click();
      await page.getByRole('option').filter({hasText:'日本'}).click();
      await page.locator('#p-proxy').click();
      assert.match(await page.locator('.selectHeading').innerText(),/日本/);
      assert.doesNotMatch(await page.getByRole('listbox').innerText(),/新加坡|待检测/);
      await page.keyboard.press('Escape');
      await page.locator('#p-proxy-country').click();
      await page.getByRole('option').filter({hasText:'待检测 / 地区未知'}).click();
      await page.locator('#p-proxy').click();
      assert.match(await page.locator('.selectHeading').innerText(),/待检测/);
      await page.keyboard.press('Escape');
      await page.locator('#p-proxy-country').click();
      await page.getByRole('option').filter({hasText:'新加坡'}).click();
      await page.locator('#p-proxy').click();
      const search=page.locator('.selectSearch');
      const popup=page.locator('.selectPop');
      await search.fill('新加坡');
      await popup.getByRole('option').first().waitFor();
      assert.ok(await popup.getByRole('option').count()>0,'Searching a group name finds its proxy members');
      await search.fill('no-matching-region');
      await page.locator('.selectEmpty').waitFor();
      assert.equal(await popup.getByRole('option').count(),0);
      await search.fill('');
      await popup.getByRole('option').filter({hasText:'socks.exit.invalid'}).first().waitFor();
      assert.equal(await popup.getByRole('option').evaluateAll(options=>new Set(options.map(o=>o.textContent)).size===options.length),true,'Same-gateway proxy choices are distinguishable');
      assert.doesNotMatch(await page.getByRole('listbox').innerText(),/fixture-password|fixture-user|Proxy-Authorization/);
      await page.screenshot({path:'dist-win/proxy-picker-desktop-dark.png'});
      await page.getByRole('option').filter({ hasText: 'socks.exit.invalid' }).first().click();
      await page.getByRole('button', { name: '保存', exact: true }).click();
      await page.locator('#p-proxy').waitFor({ state: 'detached' });
      await profileRow().getByRole('button', { name: '编辑', exact: true }).click();
      await page.getByRole('tab', { name: '代理', exact: true }).click();
      await page.locator('#p-proxy:not(:disabled)').waitFor();
      await page.waitForFunction(() => document.querySelector('#p-proxy')?.innerText.includes('socks.exit.invalid'));
      assert.match(await page.locator('#p-proxy').innerText(), /socks.exit.invalid/);
      const selectedBefore=await page.locator('#p-proxy').innerText();
      await page.locator('#p-proxy-country').click();
      await page.getByRole('option').filter({hasText:'日本'}).click();
      assert.equal(await page.locator('#p-proxy').innerText(),selectedBefore,'Filtering another country must not change the saved binding');
      await page.locator('#p-proxy').click();
      assert.ok(await page.getByRole('listbox').getByRole('option',{selected:true}).count()===1,'The current binding remains available outside the region filter');
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('#p-proxy').evaluate(e=>e===document.activeElement),true,'Escape restores focus without closing the profile');
      await page.locator('.proxyCheckbox').check();
      assert.equal(await page.locator('#p-proxy').innerText(),selectedBefore,'Unused-only filtering also retains the current binding');
      console.log('PASS saved proxy picker groups measured countries, filters/searches, distinguishes sessions and retains current binding');
      assert.ok(await page.locator('.proxyCheckbox').evaluate(e=>e.getBoundingClientRect().width<=18),'Saved-proxy usage filter checkbox must retain its compact shared style');
      assert.equal(await page.evaluate(async () => {
        const rows=await window.__TAURI_INTERNALS__.invoke('profiles',{projectId:null,origin:'local'});
        return rows.find(p=>p.name==='Proxy guard fixture')?.proxy?.display?.includes('socks.exit.invalid');
      }),true,'Independent installed-agent read must confirm the actual binding');
      await page.getByRole('button', { name: '取消', exact: true }).click();
    };
    if (process.argv.includes('--diagnose-ui')) {
      const summary=await page.evaluate(()=>({
        headings:[...document.querySelectorAll('[role="dialog"] h2')].map(e=>e.textContent),
        inputCharacters:document.querySelector('#pp-text')?.value?.length,
        draftRestoreNotice:document.body.innerText.includes('已恢复上次未导入的内容'),
        draftFailed:document.body.innerText.includes('草稿尚未保存'),
        previewRows:document.querySelectorAll('.proxyImportPreview tbody tr').length,
        viewport:[innerWidth,innerHeight],
      }));
      await page.screenshot({path:'dist-win/proxy-visual-failure.png'});
      console.log('FIXTURE_UI_DIAGNOSIS',JSON.stringify(summary));
    } else if (process.argv.includes('--choose-checker')) {
      const id = process.argv[process.argv.indexOf('--choose-checker') + 1];
      await page.locator(`#${id}`).selectOption('custom');
      await page.locator(`#${id}-url`).waitFor();
      console.log('PASS native WebView selects the scoped custom checker');
    } else if (process.argv.includes('--protocol-failures')) {
      const fixture=JSON.parse(readFileSync(process.argv[process.argv.indexOf('--protocol-failures')+1],'utf8'));
      const errors=[],requests=[];
      page.on('pageerror',error=>errors.push(error.message));
      page.on('console',message=>{if(message.type()==='error')errors.push(message.text());});
      page.on('requestfailed',request=>requests.push(request.failure()?.errorText));
      await page.getByRole('button',{name:/^(Settings|设置)$/,exact:true}).click();
      await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('zh');
      await page.getByRole('button',{name:'完成',exact:true}).click();
      const open=async()=>{
        await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
        await page.getByRole('button',{name:'批量导入与检测代理',exact:true}).click();
        await page.locator('#pp-text:not(:disabled)').waitFor();
      };
      const input=async text=>{
        await page.locator('#pp-text').fill(text);
        await page.waitForFunction(count=>document.querySelectorAll('[data-import-line]').length===count,text.split('\n').length);
        await page.getByRole('button',{name:new RegExp(`^导入选中.*${text.split('\n').length}`)}).waitFor();
        await page.waitForFunction(()=>!document.querySelector('.proxyImport .modalFoot .primary')?.disabled);
      };
      await open();
      await page.locator('#bi-checker').selectOption('custom');
      await page.locator('#bi-checker-url').fill('http://check.invalid/json');
      await input(fixture.closed);
      assert.equal(await page.locator('#bi-protocol').inputValue(),'auto');
      await page.getByRole('button',{name:/^导入选中.*10/}).click();
      await page.waitForFunction(()=>document.querySelectorAll('[data-import-line] [role="alert"]').length===10);
      const summary=page.locator('.proxyImport').getByRole('status').filter({hasText:'已导入 0'});
      assert.match(await summary.innerText(),/失败 10/);
      assert.ok((await summary.innerText()).length<120,'A batch summary stays compact instead of repeating every reason');
      assert.doesNotMatch(await page.locator('.proxyImport').innerText(),/Protocol not identified|configured route|fixture-password|fixture-session-/);
      assert.equal(await page.locator('[data-import-line] input:checked').count(),10,'Rejected rows stay selected');
      assert.match(await page.locator('[data-import-line="1"] [role="alert"]').innerText(),/网关.*关闭/);
      await page.waitForFunction(()=>[...document.querySelectorAll('.proxyImport button')].some(button=>button.textContent==='重新检测失败项（10）'&&!button.disabled));
      await page.screenshot({path:'dist-win/proxy-protocol-failures-dark.png'});
      await page.locator('.proxyImport .modalFoot').getByRole('button',{name:'保留草稿并关闭',exact:true}).click();
      await open();
      assert.equal(await page.locator('#pp-text').inputValue(),fixture.closed,'The encrypted failed draft reopens unchanged');
      await input(fixture.valid+'\n'+fixture.closed);
      await page.getByRole('button',{name:/^导入选中.*11/}).click();
      await page.locator('.proxyImport').getByRole('status').filter({hasText:'已导入 1'}).waitFor();
      await page.waitForFunction(()=>document.querySelectorAll('[data-import-line]').length===10&&document.querySelectorAll('[data-import-line] [role="alert"]').length===10);
      assert.equal(await page.locator('[data-import-line]').count(),10);
      assert.equal(await page.locator('[data-import-line] [role="alert"]').count(),10,'Partial import retains row-local reasons after line renumbering');
      await page.locator('.proxyImport .modalFoot').getByRole('button',{name:'保留草稿并关闭',exact:true}).click();
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await page.getByRole('button',{name:'浅色',exact:true}).click();
      await page.getByRole('button',{name:'完成',exact:true}).click();
      await open();await input(fixture.closed);
      await page.getByRole('button',{name:/^导入选中.*10/}).click();
      await page.waitForFunction(()=>document.querySelectorAll('[data-import-line] [role="alert"]').length===10);
      await page.waitForFunction(()=>!document.querySelector('.proxyImport .modalFoot .primary')?.disabled);
      await page.screenshot({path:'dist-win/proxy-protocol-failures-light.png'});
      await input(fixture.validNew);
      assert.equal(await page.locator('[data-import-line] [role="alert"]').count(),0,'Editing input clears stale errors');
      await page.getByRole('button',{name:/^检测选中.*1/}).click();
      await page.locator('[data-proxy-state="ok"]').waitFor();
      assert.match(await page.locator('[data-import-line] .proxyProtocol').innerText(),/http/i);
      await page.getByRole('button',{name:/^导入选中.*1/}).click();
      await page.locator('.proxyImport').getByRole('status').filter({hasText:'已导入 1'}).waitFor();
      await page.getByRole('dialog').getByRole('button',{name:'完成',exact:true}).click();
      await page.locator('.proxyImport').waitFor({state:'detached'});
      await open();await input(fixture.silent);
      await page.getByRole('button',{name:/^检测选中.*10/}).click();
      await page.getByText('排队等待检测…',{exact:true}).first().waitFor();
      await page.getByRole('button',{name:'停止后续检测',exact:true}).click();
      await page.locator('.proxyImport .modalFoot').getByRole('button',{name:'保留草稿并关闭',exact:true}).waitFor({state:'visible'});
      await page.waitForFunction(()=>!document.querySelector('.proxyImport progress'),null,{timeout:25000});
      assert.equal(await page.getByText('排队等待检测…',{exact:true}).count(),0,'Cancellation clears queued markers after active requests drain');
      assert.equal(await page.locator('[data-proxy-state="checking"]').count(),0);
      await page.waitForFunction(()=>document.querySelector('.proxyImport')?.contains(document.activeElement));
      await page.keyboard.press('Escape');await page.locator('.proxyImport').waitFor({state:'detached'});
      assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
      console.log('PROXY_PROTOCOL_NATIVE: PASS (compact localized row failures, selection/draft recovery, partial import, automatic authenticated detection, queued/cancel states, dark/light and errors0)');
    } else if (process.argv.includes('--picker-only')) {
      const label=process.argv[process.argv.indexOf('--picker-only')+1];
      const width=label==='minimum'?900:1280,height=label==='minimum'?560:800;
      const errors=[],requests=[];
      page.on('pageerror',error=>errors.push(error.message));
      page.on('console',message=>{if(message.type()==='error')errors.push(message.text());});
      page.on('requestfailed',request=>requests.push(request.failure()?.errorText));
      await page.waitForFunction(({width,height})=>Math.abs(innerWidth-width)<2&&Math.abs(innerHeight-height)<2,{width,height});
      await page.getByRole('button',{name:/^(Settings|设置)$/,exact:true}).click();
      await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('zh');
      await page.getByRole('button',{name:'完成',exact:true}).click();
      await verifySavedPicker();
      for(const theme of ['dark','light']) {
        await page.getByRole('button',{name:'设置',exact:true}).click();
        await page.getByRole('button',{name:theme==='dark'?'深色':'浅色',exact:true}).click();
        await page.getByRole('button',{name:'完成',exact:true}).click();
        await page.getByRole('row').filter({hasText:'Proxy guard fixture'}).getByRole('button',{name:'编辑',exact:true}).click();
        await page.getByRole('tab',{name:'代理',exact:true}).click();
        await page.locator('#p-proxy:not(:disabled)').waitFor();
        await page.locator('#p-proxy-country').click();
        const region=await page.locator('.selectPop').boundingBox();
        assert.ok(region.x>=0&&region.x+region.width<=width+1,'Country popup fits');
        await page.keyboard.press('Escape');
        await page.locator('.selectPop').waitFor({state:'detached'});
        assert.equal(await page.locator('#p-proxy').isVisible(),true,'Escape closes the country menu and retains its profile dialog');
        await page.locator('#p-proxy').click();
        const box=await page.locator('.selectPop').boundingBox();
        assert.ok(box.x>=0&&box.y>=0&&box.x+box.width<=width+1&&box.y+box.height<=height+1,'Grouped proxy popup fits the actual native viewport');
        await page.screenshot({path:`dist-win/proxy-picker-${label}-${theme}.png`});
        await page.keyboard.press('Escape');
        assert.equal(await page.locator('#p-proxy').evaluate(e=>e===document.activeElement),true);
        await page.keyboard.press('Escape');
        await page.locator('#p-proxy').waitFor({state:'detached'});
      }
      assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
      console.log(`PROXY_PICKER_NATIVE: PASS (${width}x${height}; grouped country choice/search/unknown/current binding/save/reopen/keyboard/dark/light; page/console/network errors0)`);
    } else if (process.argv.includes('--layout-only')) {
      const label = process.argv[process.argv.indexOf('--layout-only') + 1];
      const errors = [], requests = [];
      page.on('pageerror', e => errors.push(e.message));
      page.on('requestfailed', r => requests.push(r.url().split('?')[0]));
      await page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').first().waitFor();
      if (label === 'desktop') {
        const first = page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').first();
        await first.getByRole('button',{name:'编辑',exact:true}).click();
        const oldName=await page.locator('#f-name').inputValue();
        await page.locator('#f-name').fill('很长的代理名称 '.repeat(20));
        assert.equal(await page.locator('#proxy-form-save').isDisabled(),true,'Multibyte names exceeding the saved contract need inline validation');
        await page.getByText('名称过长，请缩短后再保存。',{exact:true}).waitFor();
        const longName='跨地区独立工作环境 / Singapore / '+ '很长的代理名称 '.repeat(5);
        await page.locator('#f-name').fill(longName);
        await page.locator('#proxy-form-save').click();
        await page.locator('#f-name').waitFor({state:'detached'});
        const named=page.getByRole('button',{name:`查看代理：${longName}`,exact:true});
        await named.waitFor();
        assert.equal(await named.evaluate(e=>e.scrollWidth>e.clientWidth),true,'Long proxy names should truncate, not widen the table');
        await named.click();
        await page.locator('.proxyDetail').evaluate(e=>Promise.all(e.getAnimations().map(a=>a.finished)));
        const drawerFits=await page.locator('.proxyDetail').evaluate(e=>e.scrollWidth<=e.clientWidth+1);
        assert.equal(drawerFits,true,'Long proxy names must wrap inside details');
        await page.keyboard.press('Escape');
        await named.locator('xpath=ancestor::tr').getByRole('button',{name:'编辑',exact:true}).click();
        await page.locator('#f-name').fill(oldName);
        await page.locator('#proxy-form-save').click();
        await page.locator('#f-name').waitFor({state:'detached'});
        console.log('PASS native long-name edit/save/readback: ellipsis in inventory, wrapped title in detail, no horizontal page growth');
      }
      const size = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
      const metrics = await page.locator('.proxyTableScroll').evaluate(e => ({ height:e.clientHeight, top:e.getBoundingClientRect().top }));
      const rowHeight = await page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').first().evaluate(e => e.getBoundingClientRect().height);
      assert.ok(metrics.height >= 150, `Native ${label} table too short: ${metrics.height}`);
      assert.ok(rowHeight <= 76, `Native ${label} row too tall: ${rowHeight}`);
      const fit = () => page.evaluate(() => [...document.querySelectorAll('.proxyPageHead button,.proxyFilters input,.proxyFilters select,.proxyBatchBar button,.proxyBatchBar select')].filter(e => e.getClientRects().length).every(e => { const r=e.getBoundingClientRect();return r.left>=0&&r.right<=innerWidth+1; }));
      assert.equal(await fit(), true, `Native ${label} toolbar overflow`);
      await page.locator('.proxyTableScroll').evaluate(e => { e.scrollTop=e.scrollHeight; });
      const last = page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').last();
      await last.getByRole('button', { name:'编辑',exact:true }).click();
      await page.locator('#f-host').waitFor();
      await page.getByRole('button', { name:'取消',exact:true }).click();
      const head = await page.locator('.proxyInventory thead th').first().evaluate(e => e.getBoundingClientRect().top);
      assert.ok(Math.abs(head-metrics.top)<=2, `Native ${label} table heading not sticky`);
      await page.locator('.proxyTableScroll').evaluate(e => { e.scrollTop=0;e.scrollLeft=0; });
      for (const theme of ['dark','light']) {
        await page.getByRole('button',{name:'设置',exact:true}).click();
        await page.getByRole('button',{name:theme==='dark'?'深色':'浅色',exact:true}).click();
        await page.getByRole('button',{name:'完成',exact:true}).click();
        assert.equal(await page.locator('html').getAttribute('data-theme'),theme);
        const deletePaint=await page.locator('.proxyInventory button.icon.danger').first().evaluate(e=>getComputedStyle(e).backgroundColor);
        assert.equal(deletePaint,'rgba(0, 0, 0, 0)','Delete is quiet until hovered in both themes');
        await page.screenshot({path:`dist-win/proxy-visual-${label}-${theme}.png`});
        await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
        await page.getByRole('row').filter({hasText:'Proxy guard fixture'}).getByRole('button',{name:'编辑',exact:true}).click();
        await page.getByRole('tab',{name:'代理',exact:true}).click();
        await page.locator('#p-proxy:not(:disabled)').waitFor();
        await page.locator('#p-proxy-country').click();
        const countryPopup=await page.locator('.selectPop').boundingBox();
        assert.ok(countryPopup.x>=0&&countryPopup.x+countryPopup.width<=size.width+1,'Country menu fits the native viewport');
        await page.keyboard.press('Escape');
        await page.locator('.selectPop').waitFor({state:'detached'});
        assert.equal(await page.locator('#p-proxy').isVisible(),true,'Escape closes the country menu and retains its profile dialog');
        await page.locator('#p-proxy').click();
        const popup=await page.locator('.selectPop').boundingBox();
        assert.ok(popup.x>=0&&popup.y>=0&&popup.x+popup.width<=size.width+1&&popup.y+popup.height<=size.height+1,'Grouped saved-proxy popup fits without horizontal or vertical clipping');
        assert.ok(await page.locator('.selectDescription').count()>0,'Two-line choices show protocol, exit IP and usage separately');
        await page.screenshot({path:`dist-win/proxy-picker-${label}-${theme}.png`});
        await page.keyboard.press('Escape');
        assert.equal(await page.locator('#p-proxy').evaluate(e=>e===document.activeElement),true);
        await page.keyboard.press('Escape');
        await page.locator('#p-proxy').waitFor({state:'detached'});
        await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
      }
      await page.locator('.proxyName').first().click();
      const drawer=page.locator('.proxyDetail');
      await drawer.waitFor();
      await drawer.evaluate(e => Promise.all(e.getAnimations().map(a => a.finished)));
      const focusable=drawer.locator('button:not(:disabled)');
      await focusable.last().focus();await page.keyboard.press('Tab');
      assert.equal(await focusable.first().evaluate(e=>e===document.activeElement),true);
      await page.screenshot({path:`dist-win/proxy-visual-${label}-detail.png`});
      await page.keyboard.press('Escape');
      await drawer.waitFor({state:'detached'});
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await page.getByRole('button',{name:'深色',exact:true}).click();
      await page.getByRole('button',{name:'完成',exact:true}).click();
      await page.getByRole('button',{name:'批量导入与检测代理',exact:true}).click();
      await page.locator('#pp-text:not(:disabled)').waitFor();
      await page.getByText('已选 0 · 有效 0 · 格式错误 0', {exact:true}).waitFor();
      await page.screenshot({path:`dist-win/proxy-visual-${label}-import.png`});
      const foot=await page.locator('.proxyImport .modalFoot').evaluate(e=>e.getBoundingClientRect().bottom);
      assert.ok(foot<=size.height+1,`Native ${label} import footer clipped`);
      await page.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
      assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
      console.log(`PROXY_VISUAL_LAYOUT: PASS (${size.width}x${size.height}; table ${metrics.height}px; row ${rowHeight}px; dark/light, drawer focus, sticky header, scroll actions, import footer)`);
    } else {
    const failures = [], consoleErrors = [], failedRequests = [];
    page.on('pageerror', e => failures.push(e.message));
    page.on('console', e => { if (e.type() === 'error') consoleErrors.push(e.text()); });
    page.on('requestfailed', r => failedRequests.push(r.url().split('?')[0]));
    await page.getByRole('button', { name: '前往环境绑定', exact: true }).click();
    await verifySavedPicker();
    await page.getByRole('navigation').getByRole('button', { name: '代理', exact: true }).click();
    const assigned = page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').filter({ hasText: 'socks.exit.invalid' }).filter({ hasText: /1 个环境/ });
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
    const row = page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').first();
    const trigger = row.locator('.proxyName');
    await trigger.click();
    const detail = page.getByRole('dialog', { name: await trigger.textContent(), exact: true });
    await detail.waitFor();
    await detail.getByText('连接信息', { exact: true }).waitFor();
    assert.equal(await detail.locator('input[type="password"]').count(), 0);
    await page.keyboard.press('Escape');
    await detail.waitFor({ state: 'detached' });
    assert.equal(await trigger.evaluate(e => e === document.activeElement), true);
    await page.getByRole('button', { name: /^待处理/ }).click();
    assert.equal(await page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').count(), 0);
    await page.getByRole('button', { name: '清除筛选', exact: true }).click();
    await page.getByRole('button', { name: /^可用/ }).click();
    for (const result of await page.locator('.proxyInventory tbody [data-proxy-state]').all()) assert.equal(await result.getAttribute('data-proxy-state'), 'ok');
    await page.getByRole('button', { name: '清除筛选', exact: true }).click();
    console.log('PASS native redesign: compact status shortcuts, safe detail drawer, Escape and restored keyboard focus');
    const bounds = await page.evaluate(() => {
      const controls = [...document.querySelectorAll('.proxyFilters input,.proxyFilters select,.proxyBatchBar button,.proxyBatchBar select')].filter(e => e.getClientRects().length);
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
    const rowHeight = await page.locator('.proxyInventory tbody tr:not(.proxyRegionHeading)').first().evaluate(e => e.getBoundingClientRect().height);
    assert.ok(rowHeight <= 76, `Compact rows should be <=76 CSS pixels, observed ${rowHeight}`);
    const tableHeight = await page.locator('.proxyTableScroll').evaluate(e => e.getBoundingClientRect().height);
    assert.ok(tableHeight >= 300, `Inventory should retain useful height, observed ${tableHeight}`);
    await page.screenshot({ path: 'dist-win/proxy-experience-inventory.png' });
    assert.deepEqual(failures, []); assert.deepEqual(consoleErrors, []); assert.deepEqual(failedRequests, []);
    console.log('PASS native WebView DOM/overflow/contrast; page errors 0, console errors 0, failed requests 0');
    console.log('PROXY_NATIVE_CDP: PASS');
    }
  } finally { await browser.close(); }
}
