// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';

if (process.argv[2] === '--close-browser') {
  const socket = new WebSocket(process.argv[3]);
  const timer = setTimeout(() => { socket.close(); process.exitCode = 1; }, 8000);
  await new Promise((done, fail) => {
    socket.onopen = () => socket.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
    socket.onclose = done;
    socket.onerror = fail;
  });
  clearTimeout(timer);
} else {
  const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(), 'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
  const browser = await chromium.connectOverCDP(process.argv[2]);
  const page = browser.contexts()[0].pages()[0];
  const readOnly = process.argv[3] === '--read-only';
  const team = process.argv[3] === '--team' || process.argv[3] === '--team-tasks';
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
    await page.waitForLoadState('domcontentloaded');
    if (team) {
      const base = process.argv[4];
      const invoke = (command, args = {}) => page.evaluate(([command, args]) => window.__TAURI_INTERNALS__.invoke(command, args), [command, args]);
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
        assert.equal((await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.id===profile).overrides.core_version,'158.0.8127.89');
        const edit={name:'Native team health',notes:'',tags:[],timezone:'Etc/UTC',languages:['en-US','en'],proxy_id:imported.saved[0].id,start_urls:['http://check.invalid/business'],status:'',overrides:{core_version:'157.0.8103.39'}};
        await rest('PATCH',`/v1/profiles/${profile}`,edit);
        const missing=await page.evaluate(async id=>{try{await window.__TAURI_INTERNALS__.invoke('launch',{profileId:id,origin:'team',force:false,diagnostics:true});return false;}catch(e){return e.code==='core.missing';}},profile);
        assert.equal(missing,true,'A team pin missing on this machine never uses the installed default');
        edit.overrides.core_version='158.0.8127.89';await rest('PATCH',`/v1/profiles/${profile}`,edit);
        console.log('CORE_TEAM_PIN: PASS (actual server roundtrip; missing pinned version denies native launch without fallback; owner can restore intended pin)');
        await invoke('launch', { profileId: profile, origin: 'team', force: false, diagnostics: true });
        const action = action => invoke('profile_health', { action, id: profile, origin: 'team', value: null, runId: null });
        assert.equal((await action('status')).available, true);
        await action('run');
        let report;
        await until(async () => { report = (await action('status')).report; return report && report.state !== 'running'; }, 'Real team health reaches a terminal state');
        assert.equal(report.state, 'complete');
        assert.equal(report.checks.find(item => item.key === 'exit')?.verdict, 'pass');
        assert.equal(report.checks.find(item => item.key === 'exit')?.facts[0], '203.0.113.42');
        for (const key of ['dns','webrtc','ipv6']) assert.equal(report.checks.find(item => item.key === key)?.verdict, 'unknown');
        assert.equal((await action('history'))[0].id, report.id);
        const foreign = (await rest('POST', '/v1/auth/login', { email: 'stranger@example.test', password: 'fixture-password-strong-enough' })).token;
        const foreignHeaders = { Authorization: `Bearer ${foreign}`, 'Content-Type': 'application/json' };
        const lock = await fetch(`${base}/v1/profiles/${profile}/lock`, { method: 'POST', headers: foreignHeaders, body: JSON.stringify({ machine_id: 'foreign-fixture', machine_name: 'Foreign fixture' }) });
        assert.equal(lock.status, 404, 'Foreign organisation never claims the actual owner-launched profile');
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
        console.log('HEALTH_NATIVE_TEAM: PASS (real Tauri signup/keys, sealed source import, team profile launch, live browser health/history and encrypted cookie bundle upload; no mocked invoke or DOM state)');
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
      } finally {
        if (profile) await invoke('stop', { profileId: profile, origin: 'team' }).catch(() => {});
        await invoke('logout').catch(() => {});
      }
    } else if (readOnly) {
      const profileCount = Number(process.argv[4]);
      const proxyCount = Number(process.argv[5]);
      assert.ok(Number.isInteger(profileCount) && profileCount > 0 && Number.isInteger(proxyCount));
      await button('环境体检').first().waitFor();
      assert.equal(await button('环境体检').count(), profileCount);
      await button('环境体检').first().click();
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
    await page.getByRole('row').filter({ hasText: 'Health fixture' }).getByRole('button', { name: '环境体检', exact: true }).click();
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
    await dns.fill('http://{nonce}.dns.invalid/dns');
    await page.getByRole('textbox', { name: '预期 DNS 解析器 IP', exact: true }).fill('192.0.2.53');
    await page.getByRole('textbox', { name: '仅 IPv6 检测服务地址', exact: true }).fill('http://v6.invalid/ip');
    await page.getByRole('textbox', { name: '预期 IPv6 出口（可选）', exact: true }).fill('2001:db8::1');
    await page.getByRole('textbox', { name: 'STUN 服务（每行一个）', exact: true }).fill('');
    await page.getByRole('checkbox', { name: '允许这些可选服务使用未加密 HTTP', exact: true }).check();
    await button('保存检测设置').click();
    await page.getByText('检测设置已保存', { exact: true }).waitFor();
    await health().getByRole('button', { name: '关闭', exact: true }).click();
    await page.getByRole('row').filter({ hasText: 'Health fixture' }).getByRole('button', { name: '环境体检', exact: true }).click();
    await tab('高级检测').click();
    await until(async () => await dns.inputValue() === 'http://{nonce}.dns.invalid/dns', 'Settings read back after closing and reopening');
    await tab('体检结果').click();
    assert.equal(await button('启用体检后启动').isDisabled(), true);
    await page.getByRole('checkbox', { name: /允许本次启动开启仅本机/ }).check();
    await button('启用体检后启动').click();
    await until(async () => await button('开始体检').isEnabled(), 'Explicit health-mode launch enables checking');
    await button('开始体检').click();
    await button('取消体检').waitFor();
    await button('取消体检').click();
    await until(async () => /已取消/.test(await page.locator('.healthHead').innerText()), 'Cancellation reaches a terminal state');
    await button('开始体检').click();
    await until(async () => /检测完成/.test(await page.locator('.healthHead').innerText()), 'Browser health completes');
    assert.equal(await page.locator('.healthChecks > li').count(), 8);
    assert.match(await page.locator('.healthChecks').innerText(), /192\.0\.2\.53/);
    assert.match(await page.locator('.healthChecks').innerText(), /2001:db8::1/);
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
      await page.getByRole('row').filter({ hasText: 'Health fixture' }).getByRole('button', { name: '环境体检', exact: true }).click();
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
        const contrast = await button('开始体检').evaluate(element => {
          const luminance = color => {
            const channels = color.match(/[\d.]+/g).slice(0,3).map(Number).map(x => x/255).map(x => x<=.04045 ? x/12.92 : ((x+.055)/1.055)**2.4);
            return channels[0]*.2126+channels[1]*.7152+channels[2]*.0722;
          };
          const style = getComputedStyle(element);
          const [low,high]=[luminance(style.color),luminance(style.backgroundColor)].sort((a,b)=>a-b);
          return (high+.05)/(low+.05);
        });
        assert.ok(contrast >= 4.5, 'Primary action contrast meets 4.5:1');
        const labels = await page.locator('.healthChecks small, .healthReportMeta, .healthSummaryCard > span, .healthSummaryCard small, .healthFacts li, .healthBadge').evaluateAll(elements => {
          const luminance = color => color.match(/[\d.]+/g).slice(0,3).map(Number).map(x => x/255).map(x => x<=.04045 ? x/12.92 : ((x+.055)/1.055)**2.4).reduce((total, x, index) => total+x*[.2126,.7152,.0722][index],0);
          return elements.map(element => {
            const style = getComputedStyle(element);
            let parent = element;
            while (parent.parentElement && getComputedStyle(parent).backgroundColor === 'rgba(0, 0, 0, 0)') parent = parent.parentElement;
            const [low,high] = [luminance(style.color),luminance(getComputedStyle(parent).backgroundColor)].sort((a,b) => a-b);
            return { size: parseFloat(style.fontSize), contrast: (high+.05)/(low+.05) };
          });
        });
        assert.ok(labels.length >= 12);
        assert.ok(labels.every(label => label.size >= 12 && label.contrast >= 4.5), 'Health labels meet 12px and 4.5:1, not only the main action');
        await page.screenshot({ path: resolve(`dist-win/health-${theme === '深色' ? 'dark':'light'}-${size.width}.png`) });
      }
    }
    await tab('检测历史').click(); await button('清空历史').click();
    await page.locator('.askScrim #ask-confirm').click();
    await until(async () => /暂无体检记录/.test(await health().innerText()), 'History clear persists');
    await health().getByRole('button', { name: '关闭', exact: true }).click();
    assert.deepEqual(errors, []);
    console.log('HEALTH_NATIVE_UI: PASS (explicit launch; invalid/unsaved guards; config reopen; run/cancel; 8 evidence rows; copy/redaction; settings immediately invalidate old reports; history clear; 2 themes/2 sizes; keyboard; page errors=0)');
    }
  } catch (error) {
    await page.screenshot({path:resolve('dist-win/health-failed.png')}).catch(()=>{});
    throw error;
  } finally {
    if (!readOnly && !team) execFileSync('pwsh', ['-NoProfile', '-Command', "Set-Clipboard -Value ''"], { windowsHide: true });
    await browser.close();
  }
}
