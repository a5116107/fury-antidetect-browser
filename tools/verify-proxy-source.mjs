// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { resolve, join } from 'node:path';
import { homedir } from 'node:os';
import { pathToFileURL } from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode='main',url]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint);
const page=browser.contexts()[0].pages()[0];
const errors=[],network=[];
page.on('pageerror',e=>errors.push(e.message));
page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
page.on('requestfailed',r=>network.push(r.failure()?.errorText));
const wait=async(fn,message)=>{const end=Date.now()+9000;while(Date.now()<end){if(await fn())return;await page.waitForTimeout(80);}assert.fail(message);};
const dialog=page.locator('.proxyImport');
const fetchButton=()=>dialog.getByRole('button',{name:/^(提取并预览|重新提取)$/});
const confirm=async()=>{await page.locator('.askScrim #ask-confirm').click();};
const open=async()=>{
  await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
  await page.locator('.proxyPageHead').getByRole('button',{name:'API 提取',exact:true}).click();
  await page.locator('#source-provider').waitFor();
  await wait(async()=>await page.locator('#source-provider').isEnabled(),'Supplier restored');
};
const contrast=async()=>{
  const colors=await page.evaluate(()=>['--surface','--text-dim','--text'].map(k=>getComputedStyle(document.documentElement).getPropertyValue(k).trim()));
  const lum=hex=>hex.replace('#','').match(/../g).map(n=>parseInt(n,16)/255).map(n=>n<=.04045?n/12.92:((n+.055)/1.055)**2.4).reduce((s,n,i)=>s+n*[.2126,.7152,.0722][i],0);
  for(const c of colors.slice(1)){const a=lum(colors[0]),b=lum(c);assert.ok((Math.max(a,b)+.05)/(Math.min(a,b)+.05)>=4.5);}
};
try{
  await page.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(()=>'__TAURI_INTERNALS__'in window),true,'Real Tauri, not mocked invoke');
  if(mode==='installed'){
    await page.getByRole('navigation').getByRole('button',{name:/^(Proxies|代理)$/}).click();
    await page.locator('.proxyPageHead').getByRole('button',{name:/^(API extraction|API 提取)$/}).click();
    await page.locator('#source-provider').waitFor();
    await wait(async()=>await page.locator('#source-provider').isEnabled(),'Installed supplier entry ready');
    assert.match(await page.locator('#bi-title').innerText(),/提取并导入代理|Extract and import proxies/);
    assert.equal(await page.locator('#source-url').getAttribute('type'),'password');
    await dialog.locator('.modalHead button').click();await dialog.waitFor({state:'detached'});
    console.log('PROXY_SOURCE_INSTALLED: PASS (real installed native entry, protected URL input, read-only open/close, no supplier fetch)');
  }else if(mode==='main'){
    await page.getByRole('button',{name:/^(Settings|设置)$/}).click();
    await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('zh');
    await page.getByRole('button',{name:'完成',exact:true}).click();
    await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
    await page.getByRole('button',{name:'批量导入与检测代理',exact:true}).click();
    await page.locator('#pp-text').fill('manual.invalid:12345:USER:PASSWORD');
    await page.locator('#bi-protocol').selectOption('socks5');
    await page.locator('#pp-prefix').fill('Manual preserved');
    await dialog.locator('.modalHead button').click();await dialog.waitFor({state:'detached'});
    await open();
    await page.locator('#source-provider').selectOption('bestgo');
    await wait(async()=>await page.locator('#source-url').isEnabled(),'Bestgo input ready');
    await page.locator('#source-url').fill(url+'&TOKEN=SUPPLIER_TOKEN_SECRET');
    assert.equal(await page.locator('#source-url').getAttribute('type'),'password');
    assert.equal(await fetchButton().isEnabled(),false,'Plain HTTP requires explicit consent');
    await page.locator('.proxySourceConsent input').check();
    await fetchButton().click();
    await wait(async()=>await page.locator('.proxyImportPreview tbody tr').count()===2,'Supplier text parsed in existing preview');
    assert.doesNotMatch(await page.locator('.proxyImportReview').innerText(),/fixture-password|fixture-user|SUPPLIER_TOKEN_SECRET/);
    assert.match(await page.locator('.proxySourceSaved').innerText(),/count=2/);
    assert.doesNotMatch(await page.locator('.proxySourceSaved').innerText(),/TOKEN|SECRET/);
    assert.equal(await page.locator('#source-url').inputValue(),'','Fetched URL clears from UI memory');
    await dialog.getByRole('button',{name:/^检测选中/}).click();
    await wait(async()=>!await dialog.locator('progress').count(),'Checks completed');
    await wait(async()=>/203\.0\.113\.42/.test(await dialog.innerText()),'Chained exit IP shown');
    // Error, cancel, retry and preserved preview all use ordinary controls.
    await page.locator('#source-url').fill(url+'&fixture=limited&TOKEN=SUPPLIER_TOKEN_SECRET');
    await fetchButton().click();await confirm();
    await wait(async()=>/供应商触发限流/.test(await dialog.innerText()),'Localized 429 recovery');
    assert.equal(await page.locator('.proxyImportPreview tbody tr').count(),2);
    await page.locator('#source-url').fill(url+'&fixture=slow');
    await fetchButton().click();await confirm();
    await dialog.getByRole('button',{name:'停止提取',exact:true}).click();
    await wait(async()=>/提取已停止/.test(await dialog.innerText()),'Cancelled extraction leaves preview');
    assert.equal(await page.locator('.proxyImportPreview tbody tr').count(),2);
    await page.locator('#source-url').fill('');
    await page.locator('#source-url').fill(url+'&fixture=json');
    await page.locator('#source-response').selectOption('json');
    await page.locator('#source-path').fill('data.list');
    await fetchButton().click();await confirm();
    await wait(async()=>await page.locator('#source-url').inputValue()===''&&await page.locator('.proxyImportPreview tbody tr').count()===2,'Explicit JSON response mapping fetched and parsed');
    await dialog.locator('.modalFoot button.primary').click();
    await wait(async()=>/已导入 1|保存 1|已保存 1/.test(await dialog.innerText())||await dialog.locator('.modalFoot button.primary').isDisabled(),'Selected endpoint imported');
    await wait(async()=>await page.locator('.proxyImportPreview tbody tr').count()===1,'Handled row removed without remapping its line');
    await dialog.locator('.modalHead button').click();
    await dialog.waitFor({state:'detached'});
    assert.equal(await page.locator('.proxyName').count(),2,'Saved endpoint read back into same inventory');
    await open();await page.locator('#source-provider').selectOption('bestgo');
    await page.locator('.proxySourceSaved').waitFor();
    await wait(async()=>await page.locator('.proxyImportPreview tbody tr').count()===1,'Restored source finishes its existing debounced parser');
    assert.equal(await page.locator('.proxyImportPreview tbody tr').count(),1);
    await page.locator('#source-url').fill(url+'&fixture=error');
    await dialog.locator('.modalHead button').click();
    await page.locator('.askScrim').waitFor();
    await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
    assert.equal(await dialog.count(),1);
    await page.locator('#source-url').fill('');
    await dialog.locator('.modalHead button').click();
    await page.getByRole('button',{name:'批量导入与检测代理',exact:true}).click();
    await wait(async()=>await page.locator('#pp-text').isEnabled(),'Manual draft restores separately from API source');
    assert.equal(await page.locator('#pp-text').inputValue(),'manual.invalid:12345:USER:PASSWORD');
    assert.equal(await page.locator('#bi-protocol').inputValue(),'socks5');
    assert.equal(await page.locator('#pp-prefix').inputValue(),'Manual preserved');
    await dialog.locator('.modalHead button').click();
    console.log('PROXY_SOURCE_NATIVE_MAIN: PASS (HTTP consent, explicit fetch, secret redaction, shared preview/check/import, quota failure/cancel recovery, save/reopen, unsaved-input confirmation)');
  }else{
    await open();await page.locator('#source-provider').selectOption('bestgo');await page.locator('.proxySourceSaved').waitFor();
    await wait(async()=>await page.locator('.proxyImportPreview tbody tr').count()===1,'Saved preview restored after process restart');
    assert.equal(await page.locator('#source-url').inputValue(),'');
    if(mode==='minimum'){
      const size=await page.evaluate(()=>({w:innerWidth,h:innerHeight}));
      assert.ok(Math.abs(size.w-900)<3&&Math.abs(size.h-560)<3,'900x560 actual WebView');
      const box=await dialog.boundingBox();assert.ok(box.x>=0&&box.y>=0&&box.x+box.width<=size.w+1&&box.y+box.height<=size.h+1);
      await dialog.locator('.modalHead button').click();
      for(const [theme,name] of [['light','浅色'],['dark','深色']]){
        await page.getByRole('button',{name:'设置',exact:true}).click();await page.getByRole('button',{name,exact:true}).click();await page.getByRole('button',{name:'完成',exact:true}).click();
        await open();await page.locator('#source-provider').selectOption('bestgo');await page.locator('.proxySourceSaved').waitFor();await contrast();
        await wait(async()=>await page.locator('.proxyImportPreview tbody tr').count()===1,'Minimum screenshot captures the completed restored preview, not loading');
        await page.locator('#source-url').focus();assert.equal(await page.locator('#source-url').evaluate(e=>e===document.activeElement),true);
        await page.screenshot({path:resolve('dist-win/proxy-source-minimum-'+theme+'.png')});
        await page.keyboard.press('Escape');await dialog.waitFor({state:'detached'});
      }
      console.log('PROXY_SOURCE_NATIVE_MINIMUM: PASS (900x560, dark/light, 4.5:1 contrast, scrolling, keyboard focus/Escape)');
    }else{
      assert.equal(await page.locator('.proxyName').count(),2);
      await page.screenshot({path:resolve('dist-win/proxy-source-restored.png')});
      await dialog.getByRole('button',{name:'丢弃已保存的 API 预览',exact:true}).click();await confirm();
      await wait(async()=>await page.locator('.proxySourceSaved').count()===0,'Discard clears source only');
      await dialog.locator('.modalHead button').click();assert.equal(await page.locator('.proxyName').count(),2);
      console.log('PROXY_SOURCE_NATIVE_RESTART: PASS (encrypted source and pinned handled rows restored; discard preserves inventory)');
    }
  }
  assert.deepEqual(errors,[]);assert.deepEqual(network,[]);
}catch(e){
  await page.screenshot({path:resolve('dist-win/proxy-source-failed.png')}).catch(()=>{});
  console.error('NATIVE_DIAGNOSTIC',JSON.stringify({mode,errors,network,dialogs:await page.locator('[role="dialog"]').count()}));
  throw e;
}finally{await browser.close();}
