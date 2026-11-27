// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const { chromium } = await import(pathToFileURL(process.env.FURY_PLAYWRIGHT || join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint, mode='main', proxyId] = process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint);
const page=browser.contexts()[0].pages()[0];
const errors=[], failedRequests=[];
page.on('pageerror',e=>errors.push(e.message));
page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
page.on('requestfailed',r=>failedRequests.push(r.failure()?.errorText));
const waitFor=async(fn,message)=>{const end=Date.now()+8000;while(Date.now()<end){if(await fn())return;await page.waitForTimeout(80);}assert.fail(message);};
const openUS=async()=>{
  await page.locator('.proxyName').filter({hasText:'Gateway US'}).click();
  await page.locator('.proxySessionSection').waitFor();
  await page.locator('.proxyDetail').evaluate(e=>Promise.all(e.getAnimations().map(animation=>animation.finished)));
};
const checkContrast=async()=>{
  const palette=await page.evaluate(()=>{const s=getComputedStyle(document.documentElement);return ['--surface','--text-dim','--warn'].map(k=>s.getPropertyValue(k).trim());});
  const luminance=hex=>hex.replace('#','').match(/../g).map(c=>parseInt(c,16)/255).map(n=>n<=.04045?n/12.92:((n+.055)/1.055)**2.4).reduce((sum,n,i)=>sum+n*[.2126,.7152,.0722][i],0);
  const bg=luminance(palette[0]);
  for(const color of palette.slice(1)){const fg=luminance(color);assert.ok((Math.max(fg,bg)+.05)/(Math.min(fg,bg)+.05)>=4.5,'Session text/status contrast meets 4.5:1');}
};
try {
  await page.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(()=> '__TAURI_INTERNALS__' in window),true);
  if(mode==='main') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
    await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
    await page.getByRole('button',{name:'完成',exact:true}).click();
    await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
    await waitFor(async()=>await page.locator('.proxyName').count()===3,'Three fixture proxies loaded');
    await page.getByRole('button',{name:'批量导入与检测代理',exact:true}).click();
    await page.locator('#bi-protocol').selectOption('http');
    await page.locator('#pp-prefix').fill('Imported session');
    const a='http://ACCOUNT-region-US-sid-NEWSID01-t-5:PASSWORD@alpha.example:3000';
    const b='beta.example,10000,ACCOUNT-zone-custom-region-SG-session-22345678-sessTime-10-sessAuto-1,PASSWORD';
    const joined='gamma.example:3000:ACCOUNT-region-US-sid-NEWSID02-t-5:PASSWORDdelta.example:10000:ACCOUNT-region-SG-session-32345678-sessTime-10:PASSWORD';
    await page.locator('#pp-text').fill([a,b,joined].join('\n'));
    await waitFor(async()=>await page.locator('.proxyImportPreview tbody tr').count()===3,'Mixed import preview loaded');
    assert.equal(await page.locator('.proxyImportPreview .proxySessionCompact').count(),2);
    assert.match(await page.locator('.proxyImportPreview').innerText(),/疑似连着两条代理/);
    assert.doesNotMatch(await page.locator('.proxyImportPreview').innerText(),/ACCOUNT|PASSWORD|NEWSID01/);
    await page.locator('.proxyImport .modalFoot button.primary').click();
    await waitFor(async()=>await page.locator('.proxyImportPreview tbody tr').count()===1,'Valid rows saved, joined row remains for correction');
    await page.getByRole('button',{name:'保留草稿并关闭',exact:true}).first().click();
    await waitFor(async()=>await page.locator('.proxyName').count()===5,'Imported proxies read back into existing inventory');
    await openUS();
    await page.locator('.proxyDetail').getByRole('button',{name:'编辑',exact:true}).click();
    await page.locator('.proxyForm .proxySessionSection').waitFor();
    assert.match(await page.locator('.proxyForm .proxySessionSection').innerText(),/US/);
    await page.locator('#f-user').fill('ACCOUNT-zone-custom-region-SG-session-12345678-sessTime-10-sessAuto-1');
    await waitFor(async()=>/sessTime-10/.test(await page.locator('.proxyForm').innerText()),'Form recognizes current second-supplier input without a network probe');
    assert.match(await page.locator('.proxyForm .proxySessionSection').innerText(),/SG/);
    await page.locator('#f-user').fill('ORDINARY_ACCOUNT');
    await waitFor(async()=>await page.locator('.proxyForm .proxySessionSection').count()===0,'Old metadata disappears for ordinary credentials');
    await page.locator('#f-user').fill('ACCOUNT-region-US-sid-FORMSID1-t-5');
    await waitFor(async()=>await page.locator('.proxyForm .proxySessionSection').count()===1,'Form recognizes current SID input');
    await page.locator('.proxyForm').getByRole('button',{name:'取消',exact:true}).click();
    await page.locator('.askScrim #ask-confirm').click();
    await page.locator('.proxyForm').waitFor({state:'detached'});
    await page.locator('.proxyMoreFilters summary').click();
    await page.getByRole('combobox',{name:'会话类型',exact:true}).selectOption('fixed');
    assert.equal(await page.locator('.proxyName').count(),1);
    await page.getByRole('combobox',{name:'会话类型',exact:true}).selectOption('dynamic');
    assert.equal(await page.locator('.proxyName').count(),4);
    await page.locator('.proxyMoreFilters summary').click();
    await page.locator('#proxy-search').fill('NO_SUCH_RESOURCE');
    assert.equal(await page.locator('.proxyName').count(),0);
    await page.locator('#proxy-search').fill('');
    await openUS();
    const before=await page.locator('.proxySessionLabel').innerText();
    assert.match(await page.locator('.proxySessionSection').innerText(),/5 · 单位未确认/);
    assert.doesNotMatch(await page.locator('.proxySessionSection').innerText(),/ACCOUNT|PASSWORD|ABCDEFGH/);
    await page.getByRole('button',{name:'更换会话',exact:true}).click();
    await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
    assert.equal(await page.locator('.proxySessionLabel').innerText(),before);
    await page.getByRole('button',{name:'更换会话',exact:true}).click();
    assert.match(await page.locator('.askScrim').innerText(),/1 个环境/);
    await page.locator('.askScrim').getByRole('button',{name:'更换会话',exact:true}).click();
    await page.locator('.proxySessionFeedback').waitFor();
    assert.match(await page.locator('.proxySessionFeedback').innerText(),/绑定保持不变/);
    assert.notEqual(await page.locator('.proxySessionLabel').innerText(),before);
    await page.getByRole('button',{name:'关闭代理详情',exact:true}).click();
    await page.getByRole('button',{name:'刷新',exact:true}).click();
    await openUS();
    assert.notEqual(await page.locator('.proxySessionLabel').innerText(),before);
    assert.ok(proxyId,'Fixture proxy ID is required for a real concurrent-change recovery check');
    const current = await page.evaluate(async id=>{
      const api=window.__TAURI_INTERNALS__;
      const rows=await api.invoke('proxies');
      const proxy=rows.find(p=>p.id===id);
      return api.invoke('renew_proxy_session',{id,expectedRevision:proxy.session.revision,origin:'local'});
    },proxyId);
    await page.getByRole('button',{name:'更换会话',exact:true}).click();
    await page.locator('.askScrim').getByRole('button',{name:'更换会话',exact:true}).click();
    await waitFor(async()=>await page.locator('.proxySessionFeedback.error').count()===1,'Stale revision reports a recoverable error');
    assert.match(await page.locator('.proxySessionFeedback.error').innerText(),/会话已被其他操作更改/);
    await page.getByRole('button',{name:'刷新代理详情',exact:true}).click();
    await waitFor(async()=>await page.locator('.proxySessionLabel').innerText()===current.session.label,'Refresh reads the externally changed session');
    assert.equal(await page.locator('.proxySessionFeedback').count(),0);
    assert.equal(await page.getByRole('button',{name:'更换会话',exact:true}).evaluate(e=>e===document.activeElement),true,'Recovery restores focus to the next available action');
    await page.keyboard.press('Escape');
    await page.locator('.proxyDetail').waitFor({state:'detached'});
    for(const [theme,name] of [['light','浅色'],['dark','深色']]) {
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await page.getByRole('button',{name,exact:true}).click();
      await page.getByRole('button',{name:'完成',exact:true}).click();
      await openUS();
      await checkContrast();
      await page.screenshot({path:resolve(`dist-win/provider-session-${theme}.png`)});
      await page.getByRole('button',{name:'关闭代理详情',exact:true}).click();
    }
    console.log('PROVIDER_SESSION_NATIVE: PASS (real Tauri import/form/recognition, joined row recovery, session filter/search, cancel/confirm, binding impact, save/reopen, stale revision/error/refresh recovery, dark/light, errors=0)');
  } else {
    await waitFor(async()=>await page.evaluate(()=>Math.abs(innerWidth-900)<=2&&Math.abs(innerHeight-560)<=2),`Native window has 900x560 CSS client size (observed ${JSON.stringify(await page.evaluate(()=>({w:innerWidth,h:innerHeight,dpr:devicePixelRatio})))})`);
    for(const [theme,name] of [['light','浅色'],['dark','深色']]) {
      await page.getByRole('button',{name:'设置',exact:true}).click();
      await page.getByRole('button',{name,exact:true}).click();
      await page.getByRole('button',{name:'完成',exact:true}).click();
      await openUS();
      await checkContrast();
      const bounds=await page.locator('.proxyDetail').boundingBox();
      const size=await page.evaluate(()=>({w:innerWidth,h:innerHeight}));
      assert.ok(bounds.x>=0&&bounds.y>=0&&bounds.x+bounds.width<=size.w+1&&bounds.y+bounds.height<=size.h+1,`Drawer fits native viewport: ${JSON.stringify({bounds,size})}`);
      const button=page.getByRole('button',{name:'更换会话',exact:true});await button.scrollIntoViewIfNeeded();
      assert.equal(await button.isEnabled(),true);
      await button.focus();assert.equal(await button.evaluate(e=>e===document.activeElement),true);
      await page.screenshot({path:resolve(`dist-win/provider-session-minimum-${theme}.png`)});
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('.proxyDetail').count(),0);
      await openUS();
      await page.locator('.proxyDetail').getByRole('button',{name:'编辑',exact:true}).click();
      await page.locator('.proxyForm .proxySessionSection').waitFor();
      const save=page.locator('#proxy-form-save');
      await save.scrollIntoViewIfNeeded();
      assert.equal(await save.isEnabled(),true);
      await page.locator('#f-host').focus();
      await page.keyboard.press('Escape');
      await page.locator('.proxyForm').waitFor({state:'detached'});
    }
    console.log('PROVIDER_SESSION_MINIMUM: PASS (native 900x560 dark/light, no drawer overflow, keyboard focus/Escape, reachable change-session action)');
  }
  assert.deepEqual(errors,[]);
  assert.deepEqual(failedRequests,[]);
} finally {await browser.close();}
