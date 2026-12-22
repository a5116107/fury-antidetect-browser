// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {readCookieExport,verifyEntry,assertCookieRecords} from './cookie-native.mjs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { evaluateWebKit } from './webkit-native.mjs';

function healthMetrics() {
  const dialog = document.querySelector('.healthDialog'), body = dialog?.querySelector('.healthBody');
  const row = [...document.querySelectorAll('tr[data-row]')].find(row => row.textContent.includes('Health fixture'));
  const entry = row?.querySelector('button.healthBadge');
  const rect = el => {
    if (!el) return null;
    const {x, y, right, bottom, width, height} = el.getBoundingClientRect();
    return {x, y, right, bottom, width, height};
  };
  const luminance = color => color.match(/[\d.]+/g).slice(0,3).map(Number).map(x => x / 255)
    .map(x => x <= .04045 ? x / 12.92 : ((x + .055) / 1.055) ** 2.4)
    .reduce((total, x, index) => total + x * [.2126,.7152,.0722][index], 0);
  const labels = [...document.querySelectorAll('.healthChecks small, .healthReportMeta, .healthSummaryCard > span, .healthSummaryCard small, .healthFacts li, .healthBadge, .healthFoot > .primary')].map(el => {
    const style = getComputedStyle(el);
    let surface = el;
    while (surface.parentElement && getComputedStyle(surface).backgroundColor === 'rgba(0, 0, 0, 0)') surface = surface.parentElement;
    const [low, high] = [luminance(style.color), luminance(getComputedStyle(surface).backgroundColor)].sort((a, b) => a - b);
    return {size: parseFloat(style.fontSize), contrast: (high + .05) / (low + .05)};
  });
  return {viewport: {width: innerWidth, height: innerHeight}, root: document.documentElement.scrollWidth,
    entry: entry && {text: entry.textContent, title: entry.title, description: entry.getAttribute('aria-description'),
      name: entry.getAttribute('aria-label'), className: entry.className, focused: document.activeElement === entry,
      font: parseFloat(getComputedStyle(entry).fontSize), rect: rect(entry)},
    dialog: rect(dialog), overflow: body && body.scrollWidth - body.clientWidth,
    checks: dialog?.querySelectorAll('.healthChecks > li').length ?? 0,
    entries: [...document.querySelectorAll('tr[data-row] button.healthBadge')].map(el => el.textContent),
    text: dialog?.innerText ?? '', labels,
    selected: dialog?.querySelector('[role=tab][aria-selected=true]')?.id ?? null,
    scripts: [...document.querySelectorAll('script[type=module]')].map(el => el.getAttribute('src')),
    errors: window.__healthErrors ?? []};
}

function observeHealthReads() {
  const callbacks = window.__TAURI_INTERNALS__.callbacks, original = callbacks.get;
  if (window.__healthReads) throw Error('Health observer already installed');
  const reads = window.__healthReads = {active:0, max:0, seen:[], waiters:[], hold:true, restore:() => {delete callbacks.get;}};
  callbacks.get = function(id) {
    const callback = original.call(this, id);
    if (!callback) return callback;
    return result => {
      if (result !== null && !(result && Object.hasOwn(result,'check') && Object.hasOwn(result,'started_at'))) return callback(result);
      reads.active++; reads.max = Math.max(reads.max, reads.active); reads.seen.push(result?.id ?? null);
      const deliver = () => {reads.active--; callback(result);};
      if (reads.hold) reads.waiters.push(deliver); else deliver();
    };
  };
  return true;
}

if (process.argv[3] === '--webkit') {
  const request = JSON.parse(readFileSync(0, 'utf8'));
  const expressions = {
    snapshot: `(${healthMetrics.toString()})()`,
    install: `(() => {window.__healthErrors=[];addEventListener('error',e=>window.__healthErrors.push(e.message));addEventListener('unhandledrejection',e=>window.__healthErrors.push(String(e.reason)));return true;})()`,
    zoom: `(() => {document.documentElement.style.zoom=${JSON.stringify(String(request.zoom ?? ''))};return true;})()`,
    observe: `(${observeHealthReads.toString()})()`,
    reads: `(() => {const r=window.__healthReads;return {active:r.active,max:r.max,count:r.seen.length,waiting:r.waiters.length};})()`,
    release: `(() => {const r=window.__healthReads;r.hold=false;r.waiters.splice(0).forEach(deliver=>deliver());return true;})()`,
    restore: `(() => {const r=window.__healthReads;r.hold=false;r.waiters.splice(0).forEach(deliver=>deliver());r.restore();delete window.__healthReads;return true;})()`,
  };
  assert.ok(Object.hasOwn(expressions, request.operation), 'Known health inspection operation');
  const result = await evaluateWebKit(process.argv[2], expressions[request.operation]);
  if (request.operation === 'snapshot') {
    const index = process.env.FURY_WORKSPACE_INDEX || new URL('../desktop/dist/index.html', import.meta.url);
    const entry = readFileSync(index,'utf8').match(/src="\/assets\/([^"/]+\.js)"/)?.[1];
    assert.ok(entry, 'Expected embedded Vite entry exists');
    assert.deepEqual(result.scripts, ['/assets/' + entry], 'Inspect the real matching GTK embedded UI');
    assert.deepEqual(result.errors, [], 'No native page errors or unhandled rejections');
  }
  console.log(JSON.stringify(result));
  process.exit(0);
}

{
  const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
  const browser = await chromium.connectOverCDP(process.argv[2]);
  const page = browser.contexts()[0].pages()[0];
  const readOnly = process.argv[3] === '--read-only';
  const team = ['--team','--team-tasks','--team-handoff','--team-identity'].includes(process.argv[3]);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  const button = name => page.getByRole('button', { name, exact: true });
  const tab = name => page.getByRole('tab', { name: new RegExp(`^${name}(?:\\s*\\d+)?$`) });
  const health = () => page.getByRole('dialog', { name: /环境体检/ });
  const until = async (predicate, label, milliseconds = 42_000) => {
    const deadline = Date.now() + milliseconds;
    while (Date.now() < deadline) { if (await predicate()) return; await page.waitForTimeout(120); }
    assert.fail(label);
  };
  try {
    await verifyEntry(page);
    if (team) {
      const base = process.argv[4];
      const invoke = async (command, args = {}) => {
        const result = await page.evaluate(async ([command,args]) => {
          try { return {ok:true,value:await window.__TAURI_INTERNALS__.invoke(command,args)}; }
          catch (error) { return {ok:false,status:error.status,code:error.code}; }
        }, [command,args]);
        assert.ok(result.ok,`Owner ${command} denied: status=${result.status ?? 'unknown'} code=${result.code ?? 'unknown'}`);
        return result.value;
      };
      const password = 'native-fixture-password';
      let token, profile;
      const rest = async (method, path, body, expected = 200) => {
        const response = await fetch(base + path, { method, headers: { 'Content-Type': 'application/json', ...(token ? { Authorization: `Bearer ${token}` } : {}) }, body: body ? JSON.stringify(body) : undefined });
        assert.equal(response.status, expected, `${method} ${path.split('/').slice(0,3).join('/')}`);
        return response.json();
      };
      try {
        await invoke('signup', { url: base, email: 'native-owner@example.test', password, orgName: 'Native health fixture' });
        token = (await rest('POST', '/v1/auth/login', { email: 'native-owner@example.test', password })).token;
        assert.equal(typeof token, 'string');
        if (process.argv[3] === '--team-handoff') {
          const local = await invoke('save_profile', {origin:'local', profile:{id:'',project_id:null,
            name:'Local Cookie origin fixture',notes:'',tags:[],status:'',persona_id:'win11-rtx4060-1920x1080',
            fp_seed:0,proxy_id:null,allow_no_proxy:true,timezone:'Etc/UTC',languages:['en-US','en'],overrides:{},start_urls:[]}});
          let localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:null});
          const rankPeer=await invoke('save_profile',{origin:'local',profile:{id:'',project_id:null,name:'Local rank peer',notes:'',tags:[],status:'',persona_id:'win11-rtx4060-1920x1080',fp_seed:0,proxy_id:null,allow_no_proxy:true,timezone:'Etc/UTC',languages:['en-US'],overrides:{},start_urls:[]}});
          localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:null});
          localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:{expected_revision:localGroups.revision,change:{action:'create',name:'Native local group'}}});
          const localGroup=localGroups.groups[0].id;
          localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:{expected_revision:localGroups.revision,change:{action:'assign',profile_ids:[local.id,rankPeer.id],group_id:localGroup}}});
          localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:{expected_revision:localGroups.revision,change:{action:'reorder_profiles',profile_ids:[rankPeer.id],group_id:localGroup,previous_id:null,next_id:local.id}}});
          assert.deepEqual(localGroups.members.map(m=>m.profile_id),[rankPeer.id,local.id]);
          assert.equal(localGroups.groups[0].profile_count,2);
          assert.deepEqual(await invoke('profile_groups',{origin:'local',projectId:null,edit:null}),localGroups,'Local group membership persists through IPC');
          localGroups=await invoke('profile_groups',{origin:'local',projectId:null,edit:{expected_revision:localGroups.revision,change:{action:'delete',id:localGroup}}});
          assert.equal(localGroups.members.find(m=>m.profile_id===local.id)?.group_id,null,'Deleting the group keeps the local environment');
          const sharedDenied=await page.evaluate(async()=>{try{await window.__TAURI_INTERNALS__.invoke('profile_groups',{origin:'shared',projectId:null,edit:null});return false;}catch(error){return error.code==='pw.noPermission';}});
          assert.equal(sharedDenied,true,'A shared row never borrows the active local or team grouping scope');
          const cookies = [{name:'local-cookie-scope',value:'fixture-local-value',domain:'check.invalid',path:'/',expires:Math.floor(Date.now()/1000)+3600}];
          assert.equal((await invoke('import_cookies',{id:local.id,origin:'local',cookies})).imported,1);
          const observed=await readCookieExport(invoke,{id:local.id,origin:'local'});
          assert.equal(observed.cookies.find(cookie=>cookie.name==='local-cookie-scope')?.value,'fixture-local-value');
          await page.reload();
          await page.getByRole('navigation').waitFor();
          const localRow=page.getByRole('row').filter({hasText:'Local Cookie origin fixture'});
          await localRow.getByRole('checkbox').check();
          await page.getByRole('button',{name:'网站与数据',exact:true}).click();
          const manager=page.getByRole('dialog').filter({has:page.locator('#ck-title')});
          await manager.getByText('尚未读取数据',{exact:true}).waitFor();
          const mButton=name=>manager.getByRole('button',{name,exact:true});
          await mButton('刷新').click();
          await manager.getByText('1 条 Cookie',{exact:true}).waitFor();
          assert.ok(!(await manager.innerText()).includes('fixture-local-value'),'Native metadata load never displays Cookie values');
          await mButton('新增 Cookie').click();
          await manager.getByLabel('名称',{exact:true}).fill('native-managed-cookie');
          await manager.getByLabel('域名',{exact:true}).fill('check.invalid');
          await manager.getByLabel('值',{exact:true}).fill('NATIVE_MANAGER_SECRET');
          await manager.getByLabel('到期时间（Unix 秒）',{exact:true}).fill(String(Math.floor(Date.now()/1000)+3600));
          await mButton('保存').click();
          await manager.getByText('2 条 Cookie',{exact:true}).waitFor();
          const managedRow=manager.getByRole('row').filter({hasText:'native-managed-cookie'});
          await managedRow.getByRole('button',{name:'编辑',exact:true}).click();
          assert.equal(await manager.getByLabel('值',{exact:true}).inputValue(),'NATIVE_MANAGER_SECRET');
          await manager.getByLabel('值',{exact:true}).fill('NATIVE_MANAGER_EDITED');
          await mButton('保存').click();
          await manager.locator('.cookieEditor').waitFor({state:'hidden'});
          await mButton('关闭').click();
          await page.getByRole('button',{name:'网站与数据',exact:true}).click();
          await mButton('刷新').click();
          await manager.getByText('2 条 Cookie',{exact:true}).waitFor();
          await managedRow.getByRole('button',{name:'显示值',exact:true}).click();
          await managedRow.getByText('NATIVE_MANAGER_EDITED',{exact:true}).waitFor();
          await managedRow.getByRole('button',{name:'隐藏值',exact:true}).click();
          await manager.screenshot({path:'dist-win/environment-cookie-manage-native.png'});
          await managedRow.getByRole('button',{name:'删除',exact:true}).click();
          await page.getByRole('dialog').filter({hasText:'删除这 1 条 Cookie？'}).getByRole('button',{name:'删除',exact:true}).click();
          await manager.getByText('1 条 Cookie',{exact:true}).waitFor();
          await mButton('关闭').click();
          const after=await readCookieExport(invoke,{id:local.id,origin:'local'});
          assert.equal(after.cookies.find(cookie=>cookie.name==='local-cookie-scope')?.value,'fixture-local-value');
          assert.ok(!after.cookies.some(cookie=>cookie.name==='native-managed-cookie'));
          console.log('COOKIE_NATIVE_MANAGER_UI: PASS (actual installed-protocol component/native IPC/Agent/core; explicit closed read; masked list; create/edit/reopen/readback/delete; original peer retained)');
          await invoke('delete_profile',{id:local.id,origin:'local'});
          console.log('COOKIE_NATIVE_ORIGIN: PASS (signed-in team shell; explicit local import/export; normal temporary close; no team credentials borrowed)');
        }
        const project = await invoke('create_project', { name: 'Native health project' });
        const params = { origin: 'team', scope: 'native-health-team', provider: 'bestgo' };
        const source = await invoke('proxy_source', { params: { ...params, action: 'fetch', request_id: crypto.randomUUID(), config: { provider: 'bestgo', url: 'http://global.rrp.bestgo.work:8089/gen?count=1', allow_http: true, response: 'text', json_path: '', fields: ['host','port','username','password'] } } });
        const imported = await invoke('proxy_source', { params: { ...params, action: 'import', source_id: source.source_id, protocol: 'http', selected: [1], name_prefix: 'Team health' } });
        assert.equal(imported.saved.length, 1);
        assert.equal(imported.rejected.length, 0);
        const proxies = await rest('GET', '/v1/proxies');
        assert.equal(proxies.length, 1);
        assert.doesNotMatch(JSON.stringify(proxies), /exit-pass|exit-user/);
        profile = (await invoke('save_profile', { origin: 'team', profile: { id: '', project_id: project.id, name: 'Native team health', persona_id: 'win11-rtx4060-1920x1080', timezone: 'Etc/UTC', languages: ['en-US','en'], overrides: {core_version:'158.0.8127.89'}, start_urls: ['http://check.invalid/business'], proxy_id: imported.saved[0].id } })).id;
        let teamGroups=await invoke('profile_groups',{origin:'team',projectId:project.id,edit:null});
        teamGroups=await invoke('profile_groups',{origin:'team',projectId:project.id,edit:{expected_revision:teamGroups.revision,change:{action:'create',name:'Native shared group'}}});
        const teamGroup=teamGroups.groups[0].id;
        teamGroups=await invoke('profile_groups',{origin:'team',projectId:project.id,edit:{expected_revision:teamGroups.revision,change:{action:'assign',profile_ids:[profile],group_id:teamGroup}}});
        teamGroups=await invoke('profile_groups',{origin:'team',projectId:project.id,edit:{expected_revision:teamGroups.revision,change:{action:'create',name:'Native rank anchor'}}});
        const rankAnchor=teamGroups.groups.find(g=>g.name==='Native rank anchor').id;
        teamGroups=await invoke('profile_groups',{origin:'team',projectId:project.id,edit:{expected_revision:teamGroups.revision,change:{action:'reorder_group',id:rankAnchor,previous_id:null,next_id:teamGroup}}});
        assert.equal(teamGroups.groups[0].id,rankAnchor);
        assert.deepEqual(await rest('GET',`/v1/projects/${project.id}/groups`),teamGroups,'The independent team API observes the native write');
        console.log('GROUPS_NATIVE_TRANSPORT: PASS (real Tauri/IPC/SQLite local CRUD and retained environment; team CRUD/assignment independently read back through server API; origin isolation)');
        console.log('GROUP_ORDER_NATIVE: PASS (actual local profile order and shared team group order; native transport; independent readback; existing environments preserved)');
        assert.equal((await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.id===profile).overrides.core_version,'158.0.8127.89');
        const edit={name:'Native team health',notes:'',tags:[],timezone:'Etc/UTC',languages:['en-US','en'],proxy_id:imported.saved[0].id,start_urls:['http://check.invalid/business'],status:'',overrides:{core_version:'157.0.8103.39'}};
        await rest('PATCH',`/v1/profiles/${profile}`,edit);
        const missing=await page.evaluate(async id=>{try{await window.__TAURI_INTERNALS__.invoke('launch',{profileId:id,origin:'team',force:false,diagnostics:true});return false;}catch(e){return e.code==='core.missing';}},profile);
        assert.equal(missing,true,'A team pin missing on this machine never uses the installed default');
        edit.overrides.core_version='158.0.8127.89';await rest('PATCH',`/v1/profiles/${profile}`,edit);
        console.log('CORE_TEAM_PIN: PASS (actual server roundtrip; missing pinned version denies native launch without fallback; owner can restore intended pin)');
        edit.overrides.core_version='camoufox-159.0-beta.43';await rest('PATCH',`/v1/profiles/${profile}`,edit);
        try {
          const extension = 'a'.repeat(32);
          const result = await invoke('install_extension_from_store_team',{profileIds:[profile],extId:extension});
          assert.deepEqual(result,{extension:null,installed:[],skipped:[{id:profile,reason:'core.extensionsUnsupported'}]},'The actual server lock spec qualifies the engine before proxy opening or package fetch');
          assert.deepEqual(await invoke('extensions',{profileId:profile}),[],'A denied team install leaves no assigned extension');
          const lease = await rest('POST',`/v1/profiles/${profile}/lock`,{machine_id:crypto.randomUUID(),machine_name:'Independent extension boundary',force:false});
          await rest('POST',`/v1/profiles/${profile}/unlock`,{lock_token:lease.lock_token});
        } finally {
          edit.overrides.core_version='158.0.8127.89';await rest('PATCH',`/v1/profiles/${profile}`,edit);
        }
        console.log('GECKO_EXTENSION_TEAM: PASS (real native Tauri, PostgreSQL current engine and lease; unsupported before proxy/package use; zero assignment; independent lock proves release; original Chromium configuration restored)');
        await invoke('launch', { profileId: profile, origin: 'team', force: false, diagnostics: true });
        const action = action => invoke('profile_health', { action, id: profile, origin: 'team', value: null, runId: null });
        assert.equal((await action('status')).available, true);
        await action('run');
        let report;
        await until(async () => { report = (await action('status')).report; return report && report.state !== 'running'; }, 'Real team health reaches a terminal state');
        assert.equal(report.state, 'complete', JSON.stringify(report.checks.map(({key,code,verdict})=>({key,code,verdict}))));
        assert.equal(report.checks.find(item => item.key === 'exit')?.verdict, 'pass');
        assert.equal(report.checks.find(item => item.key === 'exit')?.facts[0], '203.0.113.42');
        for (const key of ['dns','webrtc','ipv6']) assert.equal(report.checks.find(item => item.key === key)?.verdict, 'unknown');
        assert.equal((await action('history'))[0].id, report.id);
        assert.deepEqual(await action('summary'),{id:report.id,started_at:report.started_at,state:report.state,check:report.checks.find(item=>item.key==='fingerprint')??null},'Team summary uses the same authorized local health report');
        const foreign = (await rest('POST', '/v1/auth/login', { email: 'stranger@example.test', password: 'fixture-password-strong-enough' })).token;
        const foreignHeaders = { Authorization: `Bearer ${foreign}`, 'Content-Type': 'application/json' };
        const lock = await fetch(`${base}/v1/profiles/${profile}/lock`, { method: 'POST', headers: foreignHeaders, body: JSON.stringify({ machine_id: 'foreign-fixture', machine_name: 'Foreign fixture' }) });
        assert.equal(lock.status, 404, 'Foreign organisation never claims the actual owner-launched profile');
        const siteSnapshot=await invoke('site_activity',{id:profile,origin:'team',request:{action:'read',request_id:crypto.randomUUID(),days:30}});
        assert.equal(siteSnapshot.engine,'chromium');assert.equal(siteSnapshot.tabs_state,'observed');assert.ok(siteSnapshot.current_tabs>=1);
        const currentSites=await invoke('site_activity',{id:profile,origin:'team',request:{action:'page',snapshot:siteSnapshot.snapshot,kind:'tabs'}});
        assert.ok(currentSites.items.some(tab=>tab.origin==='http://check.invalid'));
        const wrongActivityOrigin=await page.evaluate(async id=>{
          try{await window.__TAURI_INTERNALS__.invoke('site_activity',{id,origin:'local',request:{action:'read',request_id:crypto.randomUUID(),days:30}});return null;}
          catch(error){return error.code;}
        },profile);
        assert.equal(wrongActivityOrigin,'activity.accessChanged');
        await invoke('site_activity',{id:profile,origin:'team',request:{action:'close',snapshot:siteSnapshot.snapshot}});
        const cookieInput={text:'Cookie: native_team_import=NATIVE_TEAM_IMPORT_SECRET',target:'http://check.invalid/'};
        const importPreview=await invoke('manage_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'import_preview',input:cookieInput}});
        assert.deepEqual(importPreview.ready,[1]);assert.ok(!JSON.stringify(importPreview).includes('NATIVE_TEAM_IMPORT_SECRET'));
        const importedCookie=await invoke('manage_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'import_apply',input:cookieInput,token:importPreview.token,selected:[1]}});
        assert.equal(importedCookie.applied,1);
        assert.equal((await readCookieExport(invoke,{id:profile,origin:'team'})).cookies.find(c=>c.name==='native_team_import')?.value,'NATIVE_TEAM_IMPORT_SECRET');
        const exportScope={kind:'all'};
        const exportPreview=await invoke('manage_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'export_preview',scope:exportScope,format:'json'}});
        assert.ok(!JSON.stringify(exportPreview).includes('NATIVE_TEAM_IMPORT_SECRET'));
        const exportFile=await invoke('finish_cookie_export',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'export_read',scope:exportScope,format:'json',token:exportPreview.token,ack:true},save:false});
        assert.equal(JSON.parse(exportFile.text).find(c=>c.name==='native_team_import')?.value,'NATIVE_TEAM_IMPORT_SECRET');
        const cleanupInput={origin:'http://cleanup-native.invalid/',cookies:true,local_storage:false,shared_cookies:false,partitioned_cookies:false};
        await invoke('import_cookies',{id:profile,origin:'team',cookies:[{name:'cleanup_native',value:'CLEANUP_NATIVE_SECRET',domain:'cleanup-native.invalid',path:'/'}]});
        const cleanupPlan=await invoke('manage_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'site_plan',input:cleanupInput}});
        assert.equal(cleanupPlan.cookies,1);assert.ok(!JSON.stringify(cleanupPlan).includes('CLEANUP_NATIVE_SECRET'));
        const cleanup=await invoke('manage_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'site_apply',input:cleanupInput,token:cleanupPlan.token,ack:true}});
        assert.equal(cleanup.state,'applied');assert.equal(cleanup.results[0].remaining,0);
        assert.ok(!(await readCookieExport(invoke,{id:profile,origin:'team'})).cookies.some(c=>c.name==='cleanup_native'));
        console.log('SITE_CLEANUP_NATIVE_TEAM: PASS (actual Tauri/Agent/PG/current lease; masked exact site plan; confirmed delete; independent browser readback and unrelated encrypted session preserved)');
        console.log('COOKIE_EXPORT_NATIVE_TEAM: PASS (actual Tauri completion transport, actor-bound range preview and current-lease readback; original encrypted session retained)');
        console.log('COOKIE_IMPORT_NATIVE_TEAM: PASS (actual Tauri transport; explicit import preview/confirm; independent real browser session-cookie readback; encrypted original session retained)');
        console.log('ACTIVITY_NATIVE_TEAM_TRANSPORT: PASS (actual authenticated Tauri/Agent/Server active lease; native history/tabs; explicit local origin cannot borrow team data; snapshot released)');
        await invoke('import_cookies', { id: profile, cookies: [{ name: 'health-team-cookie', value: 'HEALTH_TEAM_COOKIE_SECRET', domain: 'check.invalid', path: '/', expires: Math.floor(Date.now()/1000)+3600 }] });
        await invoke('stop', { profileId: profile, origin: 'team' });
        const response = await fetch(`${base}/v1/profiles/${profile}/bundle`, { headers: { Authorization: `Bearer ${token}` } });
        assert.equal(response.status, 200);
        const bundle = Buffer.from(await response.arrayBuffer());
        assert.ok(bundle.length > 0);
        assert.equal(bundle.includes(Buffer.from('HEALTH_TEAM_COOKIE_SECRET')), false);
        const denied = await fetch(`${base}/v1/profiles/${profile}/bundle`, { headers: foreignHeaders });
        assert.equal(denied.status, 404, 'Foreign organisation never reads a bundle proven to exist for its owner');
        assert.equal((await action('status')).running, false);
        const ownerSummary=await action('summary');
        await invoke('logout');
        await invoke('signup',{url:base,email:'summary-foreign@example.test',password,orgName:'Independent summary fixture'});
        const rejectedSummary=await page.evaluate(async id=>{
          try{await window.__TAURI_INTERNALS__.invoke('profile_health',{action:'summary',id,origin:'team'});return {accepted:true};}
          catch(error){return {accepted:false,status:error.status};}
        },profile);
        assert.deepEqual(rejectedSummary,{accepted:false,status:404},'An independent organization cannot read the old account local summary');
        await invoke('logout');await invoke('login',{email:'native-owner@example.test',password});
        assert.deepEqual(await action('summary'),ownerSummary,'The original account restores the same scoped local summary');
        // Native logout intentionally revokes every session for that user,
        // including this verifier's independent REST session.
        await rest('GET','/v1/projects',undefined,401);
        token=(await rest('POST','/v1/auth/login',{email:'native-owner@example.test',password})).token;
        console.log('HEALTH_TEAM_SUMMARY: PASS (actual native owner history projection; account/organization switch denied by existing view authority; original account scoped readback)');
        console.log('HEALTH_NATIVE_TEAM: PASS (real Tauri signup/keys, sealed source import, team profile launch, live browser health/history and encrypted cookie bundle upload; no mocked invoke or DOM state)');
        if(process.argv[3]==='--team-identity') {
          await page.reload();await page.getByRole('navigation').waitFor();
          execFileSync('node',[resolve('tools/verify-profile-identity.mjs'),process.argv[2],profile,'1280','team'],{stdio:'inherit',timeout:130000,windowsHide:true});
          console.log('IDENTITY_TEAM_NATIVE: PASS (actual authenticated Tauri server transport; normal preview/copy/replacement/recovery and receipt recovery controls; original encrypted session retained)');
        }
        if (process.argv[3] === '--team-handoff') {
          const memberBrowser = await chromium.connectOverCDP(process.argv[5]);
          const memberPage = memberBrowser.contexts()[0].pages()[0];
          await verifyEntry(memberPage);
          memberPage.on('pageerror', error => errors.push(error.message));
          memberPage.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
          const memberInvoke = async (command, args = {}) => {
            const result = await memberPage.evaluate(async ([command,args]) => {
              try { return {ok:true,value:await window.__TAURI_INTERNALS__.invoke(command,args)}; }
              catch (error) { return {ok:false,status:error.status,code:error.code}; }
            }, [command,args]);
            assert.ok(result.ok,`Member ${command} denied: status=${result.status ?? 'unknown'} code=${result.code ?? 'unknown'}`);
            return result.value;
          };
          const memberEmail = 'native-handoff-member@example.test';
          const memberPassword = 'native-member-password';
          const rejected = async (target, command, args, status, code) => {
            const result = await target.evaluate(async ([command,args]) => {
              try { await window.__TAURI_INTERNALS__.invoke(command,args); return {accepted:true}; }
              catch (error) { return {accepted:false,status:error.status,code:error.code}; }
            }, [command,args]);
            assert.equal(result.accepted,false,`${command} must be denied`);
            if(status) assert.equal(result.status,status,`${command} denial status`);
            if(code) assert.equal(result.code,code,`${command} denial code`);
          };
          let geckoRotation,handoffFailed=false;
          try {
            const invitation = await invoke('invite',{email:memberEmail,role:'member'});
            const member = await memberInvoke('enrol',{url:base,code:invitation.code,password:memberPassword,createsOrg:false,emailProof:null});
            assert.equal(member.org_id,(await invoke('me')).org_id,'The second client joins the exact organisation');
            const verification = await memberInvoke('own_verify_code');
            assert.equal(typeof verification,'string');
            await memberPage.reload();
            await memberPage.getByText('你的验证码：',{exact:true}).waitFor();
            assert.ok(await memberPage.getByText(verification,{exact:true}).isVisible(),'The member sees their native public-key verification code');
            await page.reload();
            await page.getByRole('navigation').getByRole('button',{name:'用户',exact:true}).click();
            const memberRow = page.getByRole('row').filter({hasText:memberEmail});
            await memberRow.getByRole('button',{name:'允许加入',exact:true}).click();
            const admission = page.getByRole('dialog').filter({hasText:memberEmail});
            await admission.waitFor();
            assert.ok(await admission.evaluate(dialog=>dialog===document.activeElement.closest('[role="dialog"]')),'Opening admission moves keyboard focus inside its named dialog');
            await page.keyboard.press('Escape');
            await admission.waitFor({state:'hidden'});
            assert.ok(await memberRow.getByRole('button',{name:'允许加入',exact:true}).evaluate(button=>document.activeElement===button),'Escape closes admission and restores focus to the initiating member');
            await memberRow.getByRole('button',{name:'允许加入',exact:true}).click();
            await admission.waitFor();
            await admission.getByText(verification,{exact:true}).waitFor();
            const tabStops=await admission.locator('button:not(:disabled),input:not(:disabled),textarea:not(:disabled),select:not(:disabled),summary,[tabindex="0"]').evaluateAll(items=>items.filter(e=>e.getClientRects().length).length);
            for(let i=0;i<tabStops+1;i++){
              await page.keyboard.press('Tab');
              assert.ok(await admission.evaluate(dialog=>dialog.contains(document.activeElement)),'Tab and Shift+Tab stay within the modal workflow');
            }
            await page.keyboard.press('Shift+Tab');
            assert.ok(await admission.evaluate(dialog=>dialog.contains(document.activeElement)),'Reverse keyboard navigation stays inside the confirmation dialog');
            const projectBox = admission.getByRole('checkbox',{name:'Native health project',exact:true});
            const confirmed = admission.getByRole('checkbox',{name:'对方告知的就是此验证码',exact:true});
            assert.equal(await projectBox.isChecked(),false,'No project is pre-authorised');
            assert.equal(await confirmed.isChecked(),false,'Verification is never pre-confirmed');
            assert.equal(await admission.getByRole('button',{name:'交出密钥',exact:true}).isDisabled(),true);
            await projectBox.check();
            assert.equal(await admission.getByRole('button',{name:'允许加入',exact:true}).isDisabled(),true,'Project selection never skips identity verification');
            await confirmed.check();
            await admission.screenshot({path:'dist-win/team-admission.png'});
            const named = await admission.getAttribute('aria-labelledby') || await admission.getAttribute('aria-label');
            assert.ok(named,'The real handoff dialog must have an accessible name');
            await admission.getByRole('button',{name:'允许加入',exact:true}).click();
            await admission.waitFor({state:'hidden'});
            await page.getByRole('tab',{name:'项目访问权限',exact:true}).click();
            const permissionRow=page.getByRole('row').filter({hasText:memberEmail});
            for(const [permission,label] of [['read_site_activity','查看访问网站和 Cookie 元数据'],['manage_groups','管理环境分组和共享顺序']]){
              const box=permissionRow.getByRole('checkbox',{name:label,exact:true});
              assert.equal(await box.isChecked(),false,'New permissions are not silently enabled');
              await box.focus();await page.keyboard.press('Space');
              await until(async()=> (await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id)?.permissions.includes(permission),'Normal permission control saves through the real server');
              await until(()=>box.isChecked(),'Saved permission is read back in its ordinary checkbox');
              await box.click();
              await until(async()=> !(await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id)?.permissions.includes(permission),'Normal permission control revokes through the real server');
              await until(async()=>!(await box.isChecked()),'Revoked permission is read back in its ordinary checkbox');
            }
            console.log('GROUPS_NATIVE_PERMISSIONS: PASS (ordinary project access checkboxes grant/revoke group management and metadata-only access; new rights default off)');
            await permissionRow.screenshot({path:'dist-win/environment-groups-native-permissions.png'});
            await memberPage.getByRole('button',{name:'重新检查',exact:true}).click();
            await memberPage.getByPlaceholder('密码',{exact:true}).fill(memberPassword);
            await memberPage.getByRole('button',{name:'解锁',exact:true}).click();
            await memberPage.getByRole('navigation').waitFor();
            assert.equal((await memberInvoke('me')).role,'member');
            if(process.argv.includes('--gecko-extensions-only')){
              const {verifyGeckoTeamNative}=await import('./verify-gecko-team-native.mjs');
              await verifyGeckoTeamNative({page,memberPage,invoke,memberInvoke,rest,project,member,endpoint:process.argv[2],extensionsOnly:true});
              assert.deepEqual(errors,[],'No native application console or page errors');
            } else {
            const originalGrant=(await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id).permissions;
            let restrictedRun;
            try {
              await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view','launch'],expires_at:null});
              await rejected(memberPage,'launch',{profileId:profile,origin:'team',force:false,diagnostics:true},0,'err.cdpDenied');
              restrictedRun=await memberInvoke('launch',{profileId:profile,origin:'team',force:false,diagnostics:false});
              assert.equal(restrictedRun.launched,true);
              assert.ok(['deny_cdp','lock_devtools','lock_data_export'].every(key=>restrictedRun.restrictions[key]===true));
              const processArgs=execFileSync('powershell',['-NoProfile','-Command',`(Get-CimInstance Win32_Process -Filter "ProcessId = ${Number(restrictedRun.pid)}").CommandLine`],{encoding:'utf8',windowsHide:true});
              assert.ok(processArgs.includes('--fury-lock-devtools')&&processArgs.includes('--fury-lock-data-export'),'Native Tauri member actually launches the hardened Chromium process');
              assert.ok(!processArgs.includes('--remote-debugging-'),'Native restricted member has no debugging listener');
              const stopped=await memberInvoke('stop',{profileId:profile,origin:'team'});
              restrictedRun=null;
              assert.equal(stopped.forced,false);
              assert.ok(stopped.uploaded_version>=1);
              console.log('TEAM_LAUNCH_NATIVE_RESTRICTIONS: PASS (two native clients; current member view+launch; diagnostics denied with lock release; real hardened Chromium process; normal close and encrypted upload)');
            } finally {
              if(restrictedRun) await memberInvoke('stop',{profileId:profile,origin:'team'});
              await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:originalGrant,expires_at:null});
            }
            await memberPage.locator('.sidebar').getByRole('button',{name:/^Native health project/}).click();
            const groupNavigation=memberPage.getByRole('region',{name:'业务分组',exact:true});
            await groupNavigation.getByRole('button',{name:/^全部分组/}).waitFor();
            assert.equal(await groupNavigation.getByRole('button',{name:'新建分组',exact:true}).count(),0,'View-only group access does not gain manage controls');
            const memberGrant=(await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id).permissions.filter(permission=>permission!=='edit_profile');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups'],expires_at:null});
            await groupNavigation.getByRole('button',{name:'新建分组',exact:true}).waitFor();
            await groupNavigation.getByRole('button',{name:'新建分组',exact:true}).click();
            await groupNavigation.getByRole('textbox',{name:'分组名称',exact:true}).fill('Member workspace group');
            await groupNavigation.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).click();
            await until(async()=> (await rest('GET',`/v1/projects/${project.id}/groups`)).groups.some(g=>g.name==='Member workspace group'),'Ordinary team group create is independently visible to the owner');
            await memberPage.getByRole('combobox',{name:'分组排序',exact:true}).selectOption('manual:asc');
            await memberPage.getByRole('button',{name:'上移Native shared group',exact:true}).click();
            await until(async()=> (await rest('GET',`/v1/projects/${project.id}/groups`)).groups[0].id===teamGroup,'Ordinary group order persists through server/CAS');
            await memberPage.getByRole('checkbox',{name:'Native team health',exact:true}).check();
            await memberPage.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption(rankAnchor);
            const groupMove=memberPage.getByRole('dialog',{name:'移动所选到分组…',exact:true});
            await until(()=>groupMove.getByRole('button',{name:'确认移组',exact:true}).isDisabled(),'Current group-management-only grant must reach the native membership preview');
            assert.equal(await groupMove.getByRole('button',{name:'确认移组',exact:true}).isDisabled(),true,'Group-management permission alone does not permit membership edits');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups','edit_profile'],expires_at:null});
            await until(async()=> await groupMove.getByRole('button',{name:'确认移组',exact:true}).isEnabled(),'Ordinary preview observes refreshed server profile rights');
            await groupMove.getByRole('button',{name:'确认移组',exact:true}).click();await groupMove.getByText(/移组已保存并读回/).waitFor();
            assert.equal((await rest('GET',`/v1/projects/${project.id}/groups`)).members.find(m=>m.profile_id===profile).group_id,rankAnchor,'Team preview commit is independently observed by the owner');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups'],expires_at:null});
            await until(async()=> await groupMove.getByRole('button',{name:'恢复原分组',exact:true}).isDisabled(),'A saved undo loses write capability when profile edit permission is revoked');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups','edit_profile'],expires_at:null});
            await until(async()=> await groupMove.getByRole('button',{name:'恢复原分组',exact:true}).isEnabled(),'Explicit regrant permits unchanged-revision undo');
            await groupMove.getByRole('button',{name:'恢复原分组',exact:true}).click();await memberPage.locator('#ask-confirm').click();await groupMove.getByText(/原分组已恢复并读回/).waitFor();
            assert.equal((await rest('GET',`/v1/projects/${project.id}/groups`)).members.find(m=>m.profile_id===profile).group_id,teamGroup,'Team ordinary undo restores its original group');
            await groupMove.getByRole('button',{name:'关闭',exact:true}).click();
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups','edit_profile','create_profile'],expires_at:null});
            await groupNavigation.getByRole('button',{name:/^Native shared group\s*1$/}).click();
            await memberPage.getByRole('button',{name:'新建环境',exact:true}).click();
            const creationEditor=memberPage.getByRole('dialog').filter({has:memberPage.getByRole('heading',{name:'新建环境',exact:true})});
            await creationEditor.locator('#p-name').fill('Native grouped creation');assert.equal(await creationEditor.getByRole('combobox',{name:'新环境所属分组'}).inputValue(),teamGroup);
            await creationEditor.getByRole('tab',{name:'代理',exact:true}).click();await creationEditor.getByRole('button',{name:/^已保存\s*$/}).click();await creationEditor.locator('#p-proxy').click();await memberPage.getByRole('option',{name:/Team health/}).click();
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'create_profile'],expires_at:null});
            await creationEditor.getByRole('button',{name:'创建',exact:true}).click();await creationEditor.getByRole('button',{name:'仅重试归组',exact:true}).waitFor();
            const knownCreated=(await rest('GET',`/v1/projects/${project.id}/profiles`)).filter(p=>p.name==='Native grouped creation');assert.equal(knownCreated.length,1);
            assert.equal(await creationEditor.getByRole('button',{name:'创建',exact:true}).isDisabled(),true,'An already-created row is not created again after grouping failure');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups','edit_profile','create_profile'],expires_at:null});
            await creationEditor.getByRole('button',{name:'仅重试归组',exact:true}).click();await creationEditor.waitFor({state:'hidden'});
            assert.equal((await rest('GET',`/v1/projects/${project.id}/profiles`)).filter(p=>p.name==='Native grouped creation').length,1);
            assert.equal((await rest('GET',`/v1/projects/${project.id}/groups`)).members.find(m=>m.profile_id===knownCreated[0].id).group_id,teamGroup,'Actual failed grouping retries only the saved ID after regrant');
            await rest('DELETE',`/v1/profiles/${knownCreated[0].id}`);
            await groupNavigation.getByRole('button',{name:/^全部分组/}).click();
            console.log('GROUP_CREATION_TEAM_RECOVERY: PASS (normal member creation defaults to selected group; real manage-right revoke fails only grouping; explicit retry after regrant files the same single ID; no duplicate creation)');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[...memberGrant,'manage_groups'],expires_at:null});
            console.log('GROUP_MOVE_TEAM_REVIEW: PASS (real member preview; manage-only denies membership; live edit grant/revoke fences save and undo; independent owner readback; browser data unchanged)');
            await page.locator('.sidebar nav').getByRole('button',{name:'环境',exact:true}).click();
            await until(async()=>{const refs=await page.locator('tr[data-project-section]').evaluateAll(rows=>rows.map(row=>row.dataset.projectSection));return refs.some(ref=>ref.startsWith('local:'))&&refs.some(ref=>ref.startsWith('team:'))},'The actual signed-in master workspace shows separate local and team partitions');
            await until(async()=>await page.locator('tr[data-group] strong').filter({hasText:'分组待核对'}).count()===0,'Signed-in master reads each local/team metadata scope through its own transport');
            const masterRows=await page.locator('tr[data-profile-key]').evaluateAll(rows=>rows.map(row=>row.dataset.profileKey));
            assert.equal(new Set(masterRows).size,masterRows.length,'Local/team project headings never duplicate environments');assert.ok(masterRows.includes('team:'+profile));
            assert.equal(await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).count(),0,'A mixed master view never borrows a project write scope');
            console.log('GROUP_MASTER_TEAM_SOURCES: PASS (real signed-in local/team partitions and metadata transports; unique rows; no implicit mixed-scope write controls)');
            await groupNavigation.getByRole('button',{name:'新建分组',exact:true}).click();
            await groupNavigation.getByRole('textbox',{name:'分组名称',exact:true}).fill('Unsubmitted revoked draft');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:memberGrant,expires_at:null});
            await until(async()=> await groupNavigation.getByRole('button',{name:'新建分组',exact:true}).count()===0,'Revoking manage rights removes the loaded workspace write controls');
            assert.equal(await groupNavigation.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).isDisabled(),true,'Revoking permission also disables an already-open draft');
            assert.equal(await groupNavigation.getByRole('textbox',{name:'分组名称',exact:true}).inputValue(),'Unsubmitted revoked draft','Revocation preserves the unsaved text until explicit cancellation');
            await groupNavigation.locator('.profileGroupDraft').getByRole('button',{name:'取消',exact:true}).click();
            assert.equal(await memberPage.getByRole('button',{name:'下移Native shared group',exact:true}).isDisabled(),true,'Existing cached project does not retain stale reorder authority');
            await rejected(memberPage,'profile_groups',{origin:'team',projectId:project.id,edit:{expected_revision:(await rest('GET',`/v1/projects/${project.id}/groups`)).revision,change:{action:'create',name:'Revoked workspace group'}}},403);
            console.log('GROUP_WORKSPACE_TEAM_UI: PASS (normal member controls; server-resolved grant/revoke; ordinary create/reorder independently read back; stale authority denied)');
            const launch = {profileId:profile,origin:'team',force:false,diagnostics:false};
            await invoke('launch',launch);
            await rejected(memberPage,'launch',launch,409);
            assert.equal((await action('status')).running,true,'A rejected takeover leaves the owner running');
            await invoke('stop',{profileId:profile,origin:'team'});
            const restricted=await memberInvoke('launch',launch);
            assert.equal(restricted.restrictions.deny_cdp,true,'The default operator grant never gains DevTools or cookie export');
            await memberInvoke('stop',{profileId:profile,origin:'team'});
            await rejected(memberPage,'launch',{...launch,diagnostics:true},undefined,'err.cdpDenied');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view','launch','edit_profile','export_cookies','manage_site_data'],expires_at:null});
            const sensitive=await memberInvoke('launch',{...launch,diagnostics:true});
            assert.equal(sensitive.restrictions.deny_cdp,false,'Explicit cookie-export permission permits the requested data channel');
            const memberCookies = await readCookieExport(memberInvoke,{id:profile});
            assert.equal(memberCookies.cookies.find(c=>c.name==='health-team-cookie')?.value,'HEALTH_TEAM_COOKIE_SECRET','The independent client decrypts/restores the owner browser cookie');
            {
              const cleanupRights=['view','launch','manage_site_data'];
              const fullRights=['view','launch','edit_profile','export_cookies','manage_site_data'];
              const cleanupGrant=permissions=>rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions,expires_at:null});
              const readCookies=async()=>{
                let value;
                const readInvoke=async(command,args)=>{
                  const result=await memberPage.evaluate(async([command,args])=>{
                    try{return {ok:true,value:await window.__TAURI_INTERNALS__.invoke(command,args)}}
                    catch(error){return {ok:false,code:error.code,status:error.status}}
                  },[command,args]);
                  if(!result.ok)throw Object.assign(new Error('Native Cookie export denied'),{code:result.code,status:result.status});
                  return result.value;
                };
                await until(async()=>{
                  try{value=await readCookieExport(readInvoke,{id:profile,origin:'team'});return true}
                  catch(error){if(error.code==='profile.operationBusy')return false;throw error}
                },'The replay-safe independent read waits for the native panel lease',8000);
                return value;
              };
              const manager=memberPage.getByRole('dialog').filter({has:memberPage.locator('#ck-title')});
              const cleanupPanel=manager.locator('.siteCleanup');
              const cleanupAddress=manager.getByRole('textbox',{name:'站点源地址',exact:true});
              const confirmed=manager.getByRole('checkbox',{name:/^确认此范围与不可撤销的删除/});
              const clear=manager.getByRole('button',{name:'清理已确认的数据',exact:true});
              const openCleanup=async()=>{
                await memberPage.locator('#profile-search').fill('Native team health');
                await memberPage.getByRole('row').filter({has:memberPage.getByRole('checkbox',{name:'Native team health',exact:true})}).getByRole('checkbox').check();
                await memberPage.getByRole('button',{name:'网站与数据',exact:true}).click();
                await manager.getByRole('tab',{name:'清理站点数据',exact:true}).click();
              };
              const previewCleanup=async()=>{
                await cleanupAddress.fill('http://cleanup-native.invalid');
                await manager.getByRole('button',{name:'预览清理范围',exact:true}).click();
                await confirmed.waitFor();await confirmed.check();assert.ok(await clear.isEnabled());
              };
              for(const [width,height,theme] of [[1280,800,'深色'],[900,560,'浅色']]){
                await memberPage.getByRole('button',{name:'设置',exact:true}).click();
                await memberPage.getByRole('button',{name:theme,exact:true}).click();await memberPage.getByRole('button',{name:'完成',exact:true}).click();
                const session=await memberPage.context().newCDPSession(memberPage);
                try{const view=await memberPage.evaluate(()=>({width:innerWidth,height:innerHeight}));const {windowId,bounds}=await session.send('Browser.getWindowForTarget');
                  await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+width-view.width,height:bounds.height+height-view.height}});
                }finally{await session.detach()}
                await cleanupGrant(fullRights);
                await memberInvoke('import_cookies',{id:profile,origin:'team',cookies:[{name:'cleanup_consent',value:'CLEANUP_GRANT_SECRET',domain:'cleanup-native.invalid',path:'/',expires:Math.floor(Date.now()/1000)+3600}]});
                await cleanupGrant(cleanupRights);await openCleanup();await previewCleanup();
                await cleanupGrant(['view','launch']);
                await until(()=>cleanupAddress.isDisabled(),'Live cleanup grant revoke reaches the open native panel');
                assert.equal(await clear.count(),0,'Actual revoke retires the checked plan');
                assert.equal(await cleanupAddress.inputValue(),'');
                assert.equal(await cleanupPanel.locator('input:checked').count(),1,'Opt-in cleanup types do not survive revoke');
                await cleanupGrant(cleanupRights);await until(()=>cleanupAddress.isEnabled(),'Manage-only regrant re-enables the native panel');
                assert.equal(await clear.count(),0,'Actual regrant requires a fresh preview');
                await manager.getByRole('button',{name:'关闭',exact:true}).click();
                await cleanupGrant(fullRights);
                const preserved=await readCookies();
                assert.equal(preserved.cookies.find(c=>c.name==='cleanup_consent')?.value,'CLEANUP_GRANT_SECRET','Revocation never dispatches the old deletion');
                assert.equal(preserved.cookies.find(c=>c.name==='health-team-cookie')?.value,'HEALTH_TEAM_COOKIE_SECRET');
                await cleanupGrant(cleanupRights);await openCleanup();await previewCleanup();
                await clear.press('Enter');await manager.getByText('已从浏览器读回核对清理结果',{exact:true}).waitFor();
                await manager.getByRole('button',{name:'重新检测当前数据',exact:true}).click();
                await manager.getByText('Cookie 0 条',{exact:true}).waitFor();
                await confirmed.check();await memberInvoke('stop',{profileId:profile,origin:'team'});
                await until(()=>cleanupAddress.isDisabled(),'Normal stop invalidates the native cleanup context');
                assert.equal(await clear.count(),0);assert.equal(await cleanupAddress.inputValue(),'');
                await cleanupGrant(fullRights);
                await manager.locator('.cookieStart button').click();await until(()=>cleanupAddress.isEnabled(),'Normal explicit launch recovers the cleanup panel');
                assert.equal(await clear.count(),0);assert.equal(await cleanupAddress.inputValue(),'');
                await manager.getByRole('button',{name:'关闭',exact:true}).click();
                const final=await readCookies();
                assert.equal(final.cookies.some(c=>c.name==='cleanup_consent'),false);
                assert.equal(final.cookies.find(c=>c.name==='health-team-cookie')?.value,'HEALTH_TEAM_COOKIE_SECRET');
                console.log(`SITE_CLEANUP_TEAM_SCOPE_NATIVE_${width}: PASS (real PG, member grant/revoke/regrant, manage-only confirmation, normal stop/start, independent Cookie readback and peer preservation)`);
              }
            }
            await memberInvoke('import_cookies',{id:profile,cookies:[{name:'handoff-return-cookie',value:'MEMBER_RETURN_COOKIE_SECRET',domain:'check.invalid',path:'/',expires:Math.floor(Date.now()/1000)+3600}]});
            await memberInvoke('stop',{profileId:profile,origin:'team'});
            await invoke('launch',{...launch,diagnostics:true});
            const returned = await readCookieExport(invoke,{id:profile});
            assert.equal(returned.cookies.find(c=>c.name==='handoff-return-cookie')?.value,'MEMBER_RETURN_COOKIE_SECRET','The owner restores the member browser changes, not just an uploaded archive');
            await invoke('stop',{profileId:profile,origin:'team'});
            if(process.argv.includes('--gecko-team')){
              const {verifyGeckoTeamNative}=await import('./verify-gecko-team-native.mjs');
              geckoRotation=await verifyGeckoTeamNative({page,memberPage,invoke,memberInvoke,rest,project,member,endpoint:process.argv[2]});
            }
            for(const width of ['1280','900']){
              execFileSync('node',[resolve('tools/verify-cookie-import-panel.mjs'),process.argv[2],profile,width,'team'],
                {stdio:'inherit',timeout:100000,windowsHide:true,env:{...process.env,FURY_VERIFY_COOKIE_PENDING:'1'}});
            }
            const sharedPending=(await memberInvoke('pending_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
            assert.equal(sharedPending.state,'applied');assert.equal(sharedPending.total,2);
            assert.ok(!JSON.stringify(sharedPending).includes('PENDING_SECRET'),'Independent native team client receives only the encrypted scope projection');
            await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view'],expires_at:null});
            await rejected(memberPage,'launch',launch,403);
            await page.getByRole('navigation').getByRole('button',{name:'用户',exact:true}).click();
            await page.getByRole('tab',{name:'团队',exact:true}).click();
            const memberRow=page.getByRole('row').filter({hasText:member.email});
            const endSessions=memberRow.getByRole('button',{name:'结束会话',exact:true});
            await endSessions.waitFor();
            await endSessions.click();
            const sessionDialog=page.getByRole('dialog').filter({hasText:member.email});
            await sessionDialog.getByRole('button',{name:'取消',exact:true}).click();
            assert.equal((await memberInvoke('me')).role,'member','Cancelling the confirmation preserves the member session');
            await endSessions.click();
            await sessionDialog.getByRole('button',{name:'结束会话',exact:true}).click();
            const sessionNotice=page.getByRole('status').filter({hasText:member.email});
            await sessionNotice.waitFor();
            assert.match(await sessionNotice.innerText(),/已结束 .* 的 [1-9]\d* 个活动会话/,'The native UI reports the sessions actually revoked');
            await rejected(memberPage,'me',{},401);
            console.log('MEMBER_SESSION_REVOCATION_NATIVE_UI: PASS (row action; confirmation cancel preserves session; confirmed action ends active member sessions; success count read back; member request returns 401)');
            await memberInvoke('logout');
            await memberPage.reload();
            await memberPage.getByRole('button',{name:'登录',exact:true}).waitFor();
            const rotationInput={text:'Cookie: rotation_pending=ROTATION_PENDING_COOKIE_SECRET',target:'http://check.invalid/'};
            const rotationPlan=await invoke('pending_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'preview',input:rotationInput}});
            const rotationQueued=(await invoke('pending_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'stage',input:rotationInput,token:rotationPlan.token,selected:[1],ack:true}})).pending;
            await invoke('remove_member',{userId:member.user_id});
            const rotationPreserved=(await invoke('pending_cookies',{id:profile,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
            assert.equal(rotationPreserved.version,rotationQueued.version);assert.equal(rotationPreserved.state,'queued');
            await invoke('launch',{...launch,diagnostics:true});
            const rotated = await readCookieExport(invoke,{id:profile});
            assert.equal(rotated.cookies.find(c=>c.name==='handoff-return-cookie')?.value,'MEMBER_RETURN_COOKIE_SECRET','Actual membership removal/key rotation preserves authorised browser data');
            assert.equal(rotated.cookies.find(c=>c.name==='rotation_pending')?.value,'ROTATION_PENDING_COOKIE_SECRET','Actual rotation rewraps the queued selection before the ordinary startup applies it');
            await invoke('stop',{profileId:profile,origin:'team'});
            if(geckoRotation){
              const {id,version,generation,rotationCookie,partitionCookies}=geckoRotation;
              const context=await rest('GET',`/v1/profiles/${id}/pending-cookies`);
              assert.ok(context.key_generation>generation);assert.equal(context.pending.version,version);assert.equal(context.pending.key_generation,context.key_generation);
              const record=(await invoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
              assert.equal(record.state,'queued');assert.equal(record.version,version);assert.ok(!JSON.stringify(record).includes(rotationCookie.value));
              await invoke('launch',{profileId:id,origin:'team',force:false,diagnostics:true});
              const actual=(await invoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie);
              const applied=actual.find(cookie=>cookie.name===rotationCookie.name);
              assert.equal(applied?.value,rotationCookie.value);assert.equal(applied?.partition?.firstPartyDomain,'first.invalid');assert.equal(applied?.secure,true);assert.equal(applied?.expires??null,null);
              assertCookieRecords(actual.filter(cookie=>cookie.name==='native_partition'),partitionCookies);
              assert.equal(actual.find(cookie=>cookie.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
              assert.equal(actual.find(cookie=>cookie.name==='native_pending_a')?.value,'NATIVE_PENDING_SECRET');
              const completed=(await invoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
              assert.equal(completed.state,'applied');assert.equal(completed.version,version);assert.equal(completed.outcome.applied,1);
              const edited={...applied,value:'GECKO_ROTATION_LATER_EDIT'};
              const editInput={text:JSON.stringify([edited]),target:''};
              const editPlan=await invoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'import_preview',input:editInput}});
              const editResult=await invoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'import_apply',input:editInput,token:editPlan.token,selected:[1]}});
              assert.equal(editResult.state,'applied');assert.equal(editResult.applied,1);
              await invoke('stop',{profileId:id,origin:'team'});
              await invoke('launch',{profileId:id,origin:'team',force:false,diagnostics:true});
              const reopened=(await invoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie);
              assertCookieRecords(reopened.filter(cookie=>cookie.name===rotationCookie.name),[edited]);
              assertCookieRecords(reopened.filter(cookie=>cookie.name==='native_partition'),partitionCookies);
              await invoke('stop',{profileId:id,origin:'team'});
              console.log('GECKO_TEAM_PENDING_ROTATION_NATIVE: PASS (actual member removal/org generation increase; same encrypted queue version; new key opens original browser bundle and Secure FPI session selection; one-shot apply; normal Stop/reopen session retention; exact six-key data and member login retained)');
            }
            assert.equal((await invoke('org_members')).members.some(m=>m.user_id===member.user_id),false);
            console.log('TEAM_NATIVE_HANDOFF: PASS (two isolated native clients; normal verification/grant/unlock controls; real owner-to-member and member-to-owner cookies; exclusive lock; permission/session revocation; key rotation with restored data)');
            console.log('COOKIE_PENDING_NATIVE_TEAM: PASS (current embedded UI; real Windows 1280/900 and two themes; keyboard confirm/cancel; normal Start and switch; second native-client masked scope; actual org-key rotation preserves and applies queued data; prior Cookie data retained)');
            }
          } catch(error) {
            handoffFailed=true;
            throw error;
          } finally {
            const cleanupErrors=[];
            if(geckoRotation){
              await invoke('stop',{profileId:geckoRotation.id,origin:'team'}).catch(()=>{});
              await invoke('delete_profile',{id:geckoRotation.id,origin:'team'}).catch(error=>cleanupErrors.push(error));
            }
            await memberInvoke('stop',{profileId:profile,origin:'team'}).catch(()=>{});
            await memberInvoke('logout').catch(()=>{});
            await memberBrowser.close().catch(error=>cleanupErrors.push(error));
            if(cleanupErrors.length){
              console.log(`TEAM_NATIVE_CLEANUP: ${cleanupErrors.length} cleanup errors; original handoff failure=${handoffFailed}; outer fixture retains teardown ownership`);
              if(!handoffFailed)throw new AggregateError(cleanupErrors,'Native team cleanup failed');
            }
          }
        }
        if(process.argv[3]==='--team-tasks'){
          const spec={action:'health',once_at_ms:Date.now(),close_after:true,name:'Native team task',urls:[],days:1,sites_per_day:[1,1],hours:[0,24],dwell_seconds:[1,1],follow_link:false,at_once:1,set_stage:false};
          const task=(await invoke('farm_create',{spec,targets:[{id:profile,name:'Native team health',origin:'team',timezone:'Etc/UTC'}]})).id;
          assert.equal((await invoke('farm_list')).farms.find(f=>f.id===task).targets[0].server,base);
          await until(async()=> (await invoke('farm_due')).some(d=>d.farm_id===task),'Team task becomes due without local takeover');
          await invoke('farm_dispatch',{farmId:task,profileId:profile});
          let record;
          await until(async()=>{record=(await invoke('farm_list')).farms.find(f=>f.id===task);return record.history.length===1&&record.history[0].state!=='running';},'Native team task completes');
          assert.equal(record.history[0].state,'done');assert.equal((await action('status')).running,false);
          assert.equal((await action('history')).length,2,'Scheduled task uses the same real browser health store');
          const invitation=await rest('POST','/v1/org/invitations',{email:'native-task-member@example.test',role:'member'});
          await invoke('logout');
          await rest('GET','/v1/projects',undefined,401);
          token=(await rest('POST','/v1/auth/login',{email:'native-owner@example.test',password})).token;
          const member=await invoke('enrol',{url:base,code:invitation.code,password:'native-member-password',createsOrg:false,emailProof:null});
          assert.equal((await invoke('farm_list')).farms.some(f=>f.id===task),false,'No-grant member never sees stored owner task metadata');
          const denied=await page.evaluate(async id=>{try{await window.__TAURI_INTERNALS__.invoke('farm_pause',{id,paused:true});return false;}catch(e){return e.code==='task.denied';}},task);
          assert.equal(denied,true,'No-grant member cannot control another profile task');
          await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view'],expires_at:null});
          assert.equal((await invoke('farm_list')).farms.some(f=>f.id===task),true,'View grant permits only current task visibility');
          assert.equal((await invoke('farm_list')).farms.find(f=>f.id===task).can_control,false);
          const readOnlyControl=await page.evaluate(async id=>{try{await window.__TAURI_INTERNALS__.invoke('farm_action',{action:'retry',id,runIds:[],ack:true});return false;}catch(e){return e.code==='task.denied';}},task);
          assert.equal(readOnlyControl,true,'Read-only task visibility never grants control');
          const createDenied=await page.evaluate(async args=>{try{await window.__TAURI_INTERNALS__.invoke('farm_create',args);return false;}catch(e){return e.code==='task.denied';}}, {spec,targets:[{id:profile,name:'Native team health',origin:'team',timezone:'Etc/UTC'}]});
          assert.equal(createDenied,true,'Read-only member does not gain scheduling/automation rights');
          await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:[],expires_at:null});
          assert.equal((await invoke('farm_list')).farms.some(f=>f.id===task),false,'Revocation hides task history immediately');
          console.log('TASK_NATIVE_TEAM: PASS (pinned server; persisted claim; original lock/permission/keys; scheduled browser health and bundle save; view-only/no-grant/revoked task boundaries)');
        }
        if(process.argv[3]==='--team-handoff' && !process.argv.includes('--cookie-pending-only')) {
          // Same native window, actual sign-out/login and distinct org keys;
          // no fabricated localStorage scope or mocked transport.
          await page.reload();await page.getByRole('navigation').waitFor();
          const identity=await invoke('me');
          const preference=async who=>page.evaluate(user=>{
            const key=Object.keys(localStorage).find(k=>k.startsWith('fury.workspace.profiles:team:')&&k.endsWith(`:${user.org_id}:${user.user_id}`));
            return key ? {key,prefs:JSON.parse(localStorage.getItem(key))} : null;
          },who);
          const signOutUi=async()=>{
            await button('设置').click();await page.getByRole('tab',{name:'团队服务器',exact:true}).click();await button('退出登录').click();await button('登录').waitFor();
          };
          const signInUi=async(email,pass)=>{
            await page.locator('form.login input[type=email]').fill(email);await page.getByPlaceholder('密码',{exact:true}).fill(pass);await button('登录').click();
            await page.getByRole('navigation').waitFor();
          };
          const saveViewUi=async name=>{await button('保存视图').click();await page.locator('.askScrim input').fill(name);await page.locator('#ask-confirm').click()};
          await page.locator('.sidebar').getByRole('button',{name:/^Native health project/}).click();
          const teamRow=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:'Native team health',exact:true})});
          await teamRow.locator('.profileFavorite').click();
          assert.match(process.env.FURY_NATIVE_OWNER_PID,/^\d+$/);
          // Restore and position before measuring. Moving between monitors can
          // change DPI/layout as well as a previously maximized window's size.
          execFileSync('python',['-B','-c',"import ctypes,runpy,sys;from ctypes import wintypes;h=runpy.run_path(sys.argv[1]);pid=int(sys.argv[2]);u=ctypes.windll.user32;u.SetThreadDpiAwarenessContext.argtypes=[wintypes.HANDLE];u.SetThreadDpiAwarenessContext.restype=wintypes.HANDLE;previous=u.SetThreadDpiAwarenessContext(wintypes.HANDLE(-4));assert previous;hwnd=h['native_window'](u,pid);u.ShowWindow(hwnd,9);assert u.SetWindowPos(hwnd,None,30,30,0,0,0x11);h['window_size'](pid,1280,800);u.SetThreadDpiAwarenessContext(previous)",resolve('tools/verify-proxy-session.py'),process.env.FURY_NATIVE_OWNER_PID],{windowsHide:true});
          await page.waitForFunction(()=>innerWidth===1280&&innerHeight===800,undefined,{timeout:10000});
          const start=teamRow.getByRole('button',{name:'启动并切换',exact:true});await start.scrollIntoViewIfNeeded();
          const bounds=await start.boundingBox(),viewport=await page.evaluate(()=>[innerWidth,innerHeight]);
          assert.ok(bounds);assert.match(process.env.FURY_NATIVE_OWNER_PID,/^\d+$/);
          await start.evaluate(element=>{window.__furyNativeClick=null;element.addEventListener('click',event=>{window.__furyNativeClick={trusted:event.isTrusted,x:event.clientX,y:event.clientY};},{once:true});});
          const physicalClick=execFileSync('python',['-B','-c',"import json,runpy,sys;print(json.dumps(runpy.run_path(sys.argv[1])['native_click'](int(sys.argv[2]),*map(float,sys.argv[3:]))))",resolve('tools/verify-proxy-session.py'),process.env.FURY_NATIVE_OWNER_PID,String(bounds.x+bounds.width/2),String(bounds.y+bounds.height/2),...viewport.map(String)],{windowsHide:true,encoding:'utf8'});
          console.log('TEAM_NATIVE_CLICK_GEOMETRY',physicalClick.trim());
          await page.waitForFunction(()=>window.__furyNativeClick?.trusted===true,undefined,{timeout:3000});
          await teamRow.getByRole('button',{name:'切换',exact:true}).waitFor({timeout:35000});
          assert.ok((await page.locator('.notice.infoBar').innerText()).includes('已切换到Native team health'),'Team history records actual native activation, not a synthetic pointer launch');
          await teamRow.getByRole('button',{name:'停止',exact:true}).click();await teamRow.getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:20000});
          await saveViewUi('Owner continuity view');
          const original=await preference(identity);assert.ok(original.prefs.favorites.includes(`team:${profile}`));assert.equal(original.prefs.grouping.recentProfiles[0],`team:${profile}`);
          await signOutUi();
          const otherEmail='workspace-other-owner@example.test',otherPassword='workspace-other-password';
          await invoke('signup',{url:base,email:otherEmail,password:otherPassword,orgName:'Other workspace organization'});
          await page.reload();await page.getByRole('navigation').waitFor();
          const other=await invoke('me');assert.notEqual(other.org_id,identity.org_id);assert.notEqual(other.user_id,identity.user_id);
          assert.equal(await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Owner continuity view',exact:true}).count(),0);
          await page.locator('.profileFavorite').first().waitFor();assert.equal(await page.locator('.profileFavorite[aria-pressed=true]').count(),0,'The second real account inherits no favorites');
          await page.locator('.profileFavorite').first().click();await saveViewUi('Other continuity view');
          const separate=await preference(other);assert.equal(separate.prefs.grouping.recentProfiles.length,0);assert.notEqual(separate.key,original.key);
          assert.deepEqual((await preference(identity)).prefs,original.prefs,'Other organization edits leave owner preferences byte-equivalent');
          await signOutUi();await signInUi('native-owner@example.test',password);
          await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Owner continuity view',exact:true}).waitFor({state:'attached'});
          assert.equal(await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Other continuity view',exact:true}).count(),0);
          assert.deepEqual((await preference(identity)).prefs,original.prefs,'Returning via actual login restores owner preferences');
          await page.keyboard.press('Control+k');assert.match(await page.locator('.paletteRow').first().innerText(),/Native team health.*最近使用/s);await page.keyboard.press('Escape');
          await signOutUi();await signInUi(otherEmail,otherPassword);
          assert.deepEqual((await preference(other)).prefs,separate.prefs,'Second account roundtrip restores its independent preferences');
          await signOutUi();await signInUi('native-owner@example.test',password);
          await page.screenshot({path:'dist-win/environment-workspace-account-isolation.png'});
          console.log('WORKSPACE_ACCOUNT_ORG_NATIVE: PASS (same actual WebView A/B/A/B/A sign-out/login; distinct server-resolved account/org; normal favorite/view/start controls; MRU/history/columns isolated and recovered)');
        }
      } finally {
        if (profile) await invoke('stop', { profileId: profile, origin: 'team' }).catch(() => {});
        await invoke('logout').catch(() => {});
      }
    } else if (readOnly) {
      const profileCount = Number(process.argv[4]);
      const proxyCount = Number(process.argv[5]);
      assert.ok(Number.isInteger(profileCount) && profileCount > 0 && Number.isInteger(proxyCount));
      const entries=page.getByRole('button',{name:/^环境体检 · 上次：/});
      await entries.first().waitFor();
      assert.equal(await entries.count(), profileCount);
      await entries.first().click();
      await health().getByText('环境尚未运行。请明确启用体检后启动，再开始检测。', { exact: true }).waitFor();
      assert.equal(await button('开始体检').isDisabled(), true);
      assert.equal(await button('启用体检后启动').isDisabled(), true);
      await tab('高级检测').click();
      for (const label of ['DNS 证据服务地址', '预期 DNS 解析器 IP', '仅 IPv6 检测服务地址', '预期 IPv6 出口（可选）', 'STUN 服务（每行一个）']) {
        assert.equal(await page.getByRole('textbox', { name: label, exact: true }).inputValue(), '');
      }
      await health().getByRole('button', { name: '关闭', exact: true }).click();
      await page.getByRole('navigation').getByRole('button', { name: '代理', exact: true }).click();
      await until(async () => await page.locator('.proxyName').count() === proxyCount, 'Original saved proxy inventory loads');
      assert.deepEqual(errors, []);
      console.log(`HEALTH_INSTALLED_READBACK: PASS (${profileCount} original profiles; ${proxyCount} original proxies; health entry; closed-environment guard; optional services default empty; no check or launch requested; errors=0)`);
    } else {
    await button('设置').click();
    await page.getByRole('combobox', { name: /^(语言|Language)$/ }).selectOption('zh');
    await button('完成').click();
    const healthEntry = () => page.getByRole('row').filter({hasText:'Health fixture'}).getByRole('button',{name:/^环境体检 · 上次：/});
    await until(async () => /上次：已中断/.test(await healthEntry().innerText()), 'List reads the interrupted local observation after Agent restart');
    assert.match(await healthEntry().getAttribute('title'), /本机上次观察/);
    await healthEntry().click();
    await tab('检测历史').click();
    await until(async () => /已中断/.test(await health().innerText()), 'Interrupted report is shown');
    await tab('高级检测').click();
    const dns = page.getByRole('textbox', { name: 'DNS 证据服务地址', exact: true });
    await dns.fill('file:///invalid');
    await button('保存检测设置').click();
    await until(async () => /请核对/.test(await health().innerText()), 'Invalid checker is rejected');
    assert.equal(await dns.inputValue(), 'file:///invalid');
    await health().getByRole('button', { name: '关闭', exact: true }).click();
    await page.locator('.askScrim').waitFor();
    await page.locator('.askScrim').getByRole('button', { name: '取消', exact: true }).click();
    assert.equal(await dns.inputValue(), 'file:///invalid');
    await dns.fill('http://{nonce}.dns.invalid/dns/native');
    await page.getByRole('textbox', { name: '预期 DNS 解析器 IP', exact: true }).fill('192.0.2.53');
    await page.getByRole('textbox', { name: '仅 IPv6 检测服务地址', exact: true }).fill('http://v6.invalid/ip');
    await page.getByRole('textbox', { name: '预期 IPv6 出口（可选）', exact: true }).fill('2001:db8::1');
    await page.getByRole('textbox', { name: 'STUN 服务（每行一个）', exact: true }).fill('');
    await page.getByRole('checkbox', { name: '允许这些可选服务使用未加密 HTTP', exact: true }).check();
    await button('保存检测设置').click();
    await page.getByText('检测设置已保存', { exact: true }).waitFor();
    await health().getByRole('button', { name: '关闭', exact: true }).click();
    await healthEntry().click();
    await tab('高级检测').click();
    await until(async () => await dns.inputValue() === 'http://{nonce}.dns.invalid/dns/native', 'Settings read back after closing and reopening');
    await tab('体检结果').click();
    assert.equal(await button('启用体检后启动').isDisabled(), true);
    await page.getByRole('checkbox', { name: /允许本次启动开启仅本机/ }).check();
    await button('启用体检后启动').click();
    await until(async () => await button('开始体检').isEnabled(), 'Explicit health-mode launch enables checking');
    await button('开始体检').click();
    await button('取消体检').waitFor();
    await button('取消体检').click();
    await until(async () => /已取消/.test(await page.locator('.healthHead').innerText()), 'Cancellation reaches a terminal state');
    await health().getByRole('button',{name:'关闭',exact:true}).click();
    await until(async () => /上次：已取消/.test(await healthEntry().innerText()), 'Closing the panel immediately refreshes a cancelled check');
    assert.ok(!(await healthEntry().getAttribute('class')).includes(' pass'));
    await healthEntry().press('Enter');
    await button('开始体检').click();
    await until(async () => /检测完成/.test(await page.locator('.healthHead').innerText()), 'Browser health completes');
    assert.equal(await page.locator('.healthChecks > li').count(), 9);
    await health().getByRole('heading',{name:'稳定字段历史核对',exact:true}).waitFor();
    assert.match(await page.locator('.healthChecks').innerText(), /同一身份、配置和内核版本下/);
    assert.match(await page.locator('.healthChecks').innerText(), /192\.0\.2\.53/);
    assert.match(await page.locator('.healthChecks').innerText(), /2001:db8::1/);
    await health().getByRole('button',{name:'关闭',exact:true}).click();
    await until(async () => /上次：一致/.test(await healthEntry().innerText()), 'The original list entry reads back the completed stable-field comparison');
    assert.match(await healthEntry().getAttribute('title'), /本机上次观察.*检测完成/);
    assert.equal(await healthEntry().getAttribute('aria-description'),await healthEntry().getAttribute('title'));
    await healthEntry().press('Enter');
    await button('复制报告').click();
    const clipboard = execFileSync('pwsh', ['-NoProfile', '-Command', '[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new(); Get-Clipboard -Raw'], { encoding: 'utf8', windowsHide: true });
    assert.match(clipboard, /环境体检/);
    assert.doesNotMatch(clipboard, /CHECKER_SECRET|NEVER_RETAIN_PROVIDER_BODY|dns\.invalid/);
    await tab('高级检测').click();
    await page.getByRole('textbox', { name: '预期 DNS 解析器 IP', exact: true }).fill('192.0.2.54');
    await button('保存检测设置').click();
    await page.getByText('检测设置已保存', { exact: true }).waitFor();
    await tab('体检结果').click();
    await health().getByText('历史报告 · 不代表当前会话或检测设置', { exact: true }).waitFor();
    await tab('高级检测').click();
    await page.getByRole('textbox', { name: '预期 DNS 解析器 IP', exact: true }).fill('192.0.2.53');
    await button('保存检测设置').click();
    await page.getByText('检测设置已保存', { exact: true }).waitFor();
    await tab('体检结果').click();
    await button('开始体检').click();
    await until(async () => /检测完成/.test(await page.locator('.healthHead').innerText()), 'Fresh check finishes after settings change');
    await health().getByText('当前浏览器会话', { exact: true }).waitFor();
    for (const theme of ['深色', '浅色']) {
      await health().getByRole('button', { name: '关闭', exact: true }).click();
      await button('设置').click(); await button(theme).click(); await button('完成').click();
      await healthEntry().click();
      await page.locator('.healthChecks > li').first().waitFor();
      for (const size of [{width:1280,height:800},{width:900,height:560}]) {
        const viewport = await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
        const session = await browser.contexts()[0].newCDPSession(page);
        try { const {windowId,bounds}=await session.send('Browser.getWindowForTarget');
          await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-viewport.width,height:bounds.height+size.height-viewport.height}});
        } finally { await session.detach(); }
        await page.waitForTimeout(150);
        assert.ok(await page.locator('.healthBody').evaluate(el => el.scrollWidth <= el.clientWidth + 1), 'Health content does not overflow');
        await tab('体检结果').focus(); await page.keyboard.press('ArrowRight');
        assert.equal(await tab('检测历史').getAttribute('aria-selected'), 'true');
        await tab('体检结果').click();
        const metrics = await page.evaluate(healthMetrics);
        assert.ok(metrics.labels.length >= 12);
        assert.ok(metrics.labels.every(label => label.size >= 12 && label.contrast >= 4.5), 'Health action and labels meet 12px and 4.5:1');
        await page.screenshot({ path: resolve(`dist-win/health-${theme === '深色' ? 'dark':'light'}-${size.width}.png`) });
        await health().getByRole('button',{name:'关闭',exact:true}).click();
        await until(async()=>/上次：一致/.test(await healthEntry().innerText()),'List exposes the local last-observation comparison in each theme and width');
        try {
          for(const zoom of [1,1.5,2]) {
            await page.evaluate(value=>document.documentElement.style.zoom=String(value),zoom);
            await healthEntry().scrollIntoViewIfNeeded();await healthEntry().focus();
            const bounds=await healthEntry().evaluate(element=>{
              const box=element.getBoundingClientRect(),style=getComputedStyle(element);
              return {x:box.x,right:box.right,width:box.width,height:box.height,viewport:innerWidth,font:parseFloat(style.fontSize),focused:document.activeElement===element};
            });
            assert.ok(bounds.focused&&bounds.font>=12&&bounds.height>=28&&bounds.x>=0&&bounds.right<=bounds.viewport+1,`List action remains readable/reachable: ${JSON.stringify({theme,width:size.width,zoom,...bounds})}`);
            assert.match(await healthEntry().getAttribute('aria-description'),/本机上次观察.*检测完成/);
            await page.screenshot({path:resolve(`dist-win/health-list-${theme === '深色'?'dark':'light'}-${size.width}-${zoom}.png`)});
          }
        } finally {await page.evaluate(()=>document.documentElement.style.zoom='');}
        await healthEntry().press('Enter');await page.locator('.healthChecks > li').first().waitFor();
      }
    }
    await health().getByRole('button',{name:'关闭',exact:true}).click();
    // Hold actual result callbacks; Tauri's invoke function is immutable.
    for (let index=0;index<8;index++) await page.evaluate(async index => {
      await window.__TAURI_INTERNALS__.invoke('save_profile',{origin:'local',profile:{id:'',project_id:null,
        name:`Summary queue ${index}`,notes:'',tags:[],status:'',persona_id:'win11-rtx4060-1920x1080',
        fp_seed:17,proxy_id:null,allow_no_proxy:true,timezone:'Etc/UTC',languages:['en-US'],overrides:{},start_urls:[]}});
    },index);
    await until(async()=>await page.locator('tr[data-row]').filter({hasText:'Summary queue'}).count()===8,'Actual fixture rows reach the list');
    await until(async()=>!(await page.locator('tr[data-row] button.healthBadge').allTextContents()).some(text=>text.includes('读取中')),'Initial list summary reads finish');
    await page.evaluate(observeHealthReads);
    try {
      await page.locator('#profile-search').fill('Summary queue');
      await until(()=>page.evaluate(()=>window.__healthReads.waiters.length===4),'Four actual summaries are in flight');
      await page.locator('#profile-search').fill('Health fixture');
      await healthEntry().getByText('上次：读取中',{exact:true}).waitFor();
      assert.equal(await page.evaluate(()=>window.__healthReads.max),4,'A changed filter does not overlap four stale reads with four new reads');
      await page.evaluate(()=>{const reads=window.__healthReads;reads.hold=false;reads.waiters.splice(0).forEach(resolve=>resolve());});
      await until(async()=>/上次：一致/.test(await healthEntry().innerText()),'Retired results never replace the current visible profile');
      assert.equal(await page.evaluate(()=>window.__healthReads.seen.length),5,'The hidden four queued rows are never read');
      await page.waitForTimeout(5_500);
      assert.equal(await page.evaluate(()=>window.__healthReads.seen.length),5,'Ordinary five-second profile polling does not reread health history');
      await until(()=>page.evaluate(()=>window.__healthReads.seen.length===6),'The visible row refreshes once after thirty seconds',35_000);
      assert.equal(await page.evaluate(()=>window.__healthReads.max),4);
      await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
      const count=await page.evaluate(()=>window.__healthReads.seen.length);
      await page.waitForTimeout(1_000);
      assert.equal(await page.evaluate(()=>window.__healthReads.seen.length),count,'Leaving the list retires the summary queue');
      await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
      await until(async()=>/上次：一致/.test(await healthEntry().innerText()),'Returning rereads the same encrypted local history');
    } finally {
      await page.evaluate(()=>{const reads=window.__healthReads;reads.hold=false;reads.waiters.splice(0).forEach(resolve=>resolve());reads.restore();delete window.__healthReads;});
    }
    console.log('HEALTH_LIST_QUEUE: PASS (actual summaries; maximum four in flight; stale-filter responses retired; hidden queue stopped; five-second profile poll reused; thirty-second refresh; unmount/return)');
    await healthEntry().click();
    await tab('检测历史').click(); await button('清空历史').click();
    await page.locator('.askScrim').getByText(/固定字段基线/).waitFor();
    await page.locator('.askScrim').getByRole('button', {name:'取消',exact:true}).click();
    assert.ok(await page.locator('.healthHistory > li').count() > 0,'Cancelling clear retains the existing anchor reports');
    await health().getByRole('button',{name:'关闭',exact:true}).click();
    await until(async () => /上次：一致/.test(await healthEntry().innerText()), 'Cancelling clear retains the same list observation');
    await healthEntry().click();await tab('检测历史').click();
    await button('清空历史').click();
    await page.locator('.askScrim #ask-confirm').click();
    await until(async () => /暂无体检记录/.test(await health().innerText()), 'History clear persists');
    await health().getByRole('button', { name: '关闭', exact: true }).click();
    await until(async () => /上次：无记录/.test(await healthEntry().innerText()), 'Confirmed clear invalidates the list observation immediately');
    assert.ok(!(await healthEntry().getAttribute('class')).includes(' pass'));
    assert.deepEqual(errors, []);
    console.log('HEALTH_NATIVE_UI: PASS (explicit launch; invalid/unsaved guards; config reopen; run/cancel; 9 evidence rows including stable fingerprint anchor; local list summary after restart/cancel/complete/clear/cancel-clear; copy/redaction; settings immediately invalidate old reports; 2 themes/2 sizes; keyboard; page errors=0)');
    }
  } catch (error) {
    await page.screenshot({path:resolve('dist-win/health-failed.png')}).catch(()=>{});
    throw error;
  } finally {
    if (!readOnly && !team) execFileSync('pwsh', ['-NoProfile', '-Command', "Set-Clipboard -Value ''"], { windowsHide: true });
    await browser.close();
  }
}
