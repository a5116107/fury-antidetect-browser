// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {verifyEntry} from './cookie-native.mjs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width,origin='local']=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const errors=[],failed=[];page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
const status=()=>invoke('profile_identity',{id,origin,action:'status',request:null});
const wait=async(test,label)=>{const end=Date.now()+15000;while(Date.now()<end){if(await test())return;await page.waitForTimeout(80)}assert.fail(label)};
async function resetNative(panel,applyChange){
 const before=await status();
 await panel.getByRole('radio',{name:'彻底清空浏览器数据并更换身份',exact:true}).check();
 await panel.getByRole('button',{name:'预览指纹变化',exact:true}).click();
 const apply=panel.getByRole('button',{name:'永久清空数据并更换身份',exact:true});await apply.waitFor();assert.equal(await apply.isDisabled(),true);
 assert.equal((await status()).seed,before.seed,'Reset preview is read-only');
 await panel.getByRole('button',{name:'返回修改选项',exact:true}).click();assert.equal((await status()).seed,before.seed,'Cancel preserves identity and browser data');
 await panel.getByRole('button',{name:'预览指纹变化',exact:true}).click();
 const consent=panel.getByRole('checkbox',{name:'我单独确认永久删除所列浏览器数据和待应用 Cookie，再更换此环境身份；此操作不保留数据恢复点。',exact:true});
 await consent.focus();await page.keyboard.press('Space');assert.equal(await consent.isChecked(),true);
 await page.screenshot({path:resolve(`dist-win/identity-reset-native-${width}.png`)});
 if(applyChange){
   await apply.click();await panel.getByText('浏览器数据已清空，身份已更换；未创建数据恢复点。',{exact:true}).waitFor();
   const after=await status();assert.notEqual(after.seed,before.seed);assert.equal(after.records[0].reset.phase,'applied');assert.equal(after.records[0].result.mode,'reset');
   await panel.getByRole('button',{name:'完成',exact:true}).click();
 }else await panel.getByRole('button',{name:'返回修改选项',exact:true}).click();
 console.log(`IDENTITY_RESET_NATIVE_${width}: PASS (normal preview/cancel/separate keyboard confirmation; ${applyChange?'actual applied receipt':'no destructive action at narrow size'}; exact retained scope)`);
}
try{
 await verifyEntry(page);
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
 const profile=(await invoke('profiles')).find(p=>p.id===id),original=await status();assert.ok(profile);
 await page.locator('#profile-search').fill(profile.name);
 const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 await row.getByRole('button',{name:'编辑',exact:true}).click();
 await page.getByRole('tab',{name:/^高级/}).click();const panel=page.getByRole('region',{name:'重新生成指纹',exact:true});
 await panel.getByRole('button',{name:'预览指纹变化',exact:true}).waitFor();
 assert.equal(await panel.getByRole('radio',{name:'创建新身份副本（推荐）',exact:true}).isChecked(),true);
 if(width==='900'){
   assert.equal(await page.evaluate(()=>innerWidth),900);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
   if(process.env.FURY_VERIFY_IDENTITY_RESET==='1')await resetNative(panel,false);
   await panel.getByRole('button',{name:'预览指纹变化',exact:true}).focus();await page.keyboard.press('Tab');
   assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true);
   await page.screenshot({path:resolve('dist-win/environment-identity-minimum.png')});await page.keyboard.press('Escape');
   console.log('IDENTITY_NATIVE_MINIMUM: PASS (900x560, no page overflow, actual keyboard/modal focus)');
 }else{
   await panel.locator('#identity-name').fill('Native identity copy');await panel.getByRole('button',{name:'预览指纹变化',exact:true}).click();
   const create=panel.getByRole('button',{name:'创建身份副本',exact:true});await create.waitFor();assert.equal(await create.isDisabled(),true);
   assert.equal((await status()).seed,original.seed,'Normal preview has not mutated the source');
   await panel.getByRole('checkbox',{name:'确认创建独立新身份，不携带登录数据。',exact:true}).check();
   let dropped=false;const intercept=await page.context().newCDPSession(page);
   await intercept.send('Fetch.enable',{patterns:[{urlPattern:'http://ipc.localhost/profile_identity',requestStage:'Response'}]});
   intercept.on('Fetch.requestPaused',async event=>{
     const body=JSON.parse(event.request.postData||'{}');
     if(body.action==='commit'&&!dropped){dropped=true;assert.equal(event.responseStatusCode,200);await intercept.send('Fetch.fulfillRequest',{requestId:event.requestId,responseCode:200,responseHeaders:[...event.responseHeaders.filter(h=>!['content-length','tauri-response'].includes(h.name.toLowerCase())),{name:'Tauri-Response',value:'error'}],body:Buffer.from(JSON.stringify({status:0,message:'Fixture reply lost after the actual commit'})).toString('base64')})}
     else await intercept.send('Fetch.continueRequest',{requestId:event.requestId});
   });
   await create.evaluate(el=>{el.click();el.click()});await panel.getByRole('button',{name:'核对操作结果',exact:true}).waitFor();
   await wait(async()=>await panel.getByRole('button',{name:'核对操作结果',exact:true}).isEnabled(),'Post-commit connection loss returns control');
   await intercept.send('Fetch.disable');await intercept.detach();
   assert.equal(dropped,true);assert.equal(failed.length,0,'Injected result uncertainty retains normal IPC request transport');
   // The runtime logs the same intentional IPC fetch failure; no other errors
   // are accepted by the final clean-console assertion.
   const expectedConsole=errors.splice(0);assert.ok(expectedConsole.every(text=>/fetch|failed|ipc|request/i.test(text)));
   await panel.getByRole('button',{name:'核对操作结果',exact:true}).click();await panel.getByText('新身份已创建，原环境保持不变。',{exact:true}).waitFor();
   const copies=(await invoke('profiles')).filter(p=>p.name==='Native identity copy');assert.equal(copies.length,1,'Repeated same-frame confirmation creates only one copy');
   assert.equal((await status()).seed,original.seed);assert.deepEqual(copies[0].tags,[]);assert.equal(copies[0].notes,'');
   await panel.getByRole('button',{name:'完成',exact:true}).click();
   await panel.getByRole('radio',{name:'替换当前环境指纹',exact:true}).check();await panel.getByRole('button',{name:'预览指纹变化',exact:true}).click();
   const replace=panel.getByRole('button',{name:'确认替换指纹',exact:true});await replace.waitFor();assert.equal(await replace.isDisabled(),true);
   assert.ok(await panel.locator('.identityDiff tbody tr').count()>=7);
   await page.screenshot({path:resolve('dist-win/environment-identity-dark.png')});
   await panel.getByRole('checkbox',{name:'已了解关联风险，确认替换当前环境指纹。',exact:true}).check();await replace.click();
   await panel.getByText('指纹已替换，配置恢复点已保存。',{exact:true}).waitFor();assert.notEqual((await status()).seed,original.seed);
   await panel.getByRole('button',{name:'完成',exact:true}).click();await panel.locator('summary').filter({hasText:'配置恢复点'}).click();
   await panel.getByRole('button',{name:'恢复指纹',exact:true}).filter({hasNot:page.locator(':disabled')}).first().click();
   await panel.getByRole('checkbox',{name:'确认恢复本次操作前的原指纹。',exact:true}).check();await panel.getByRole('button',{name:'恢复指纹',exact:true}).last().click();
   await panel.getByText('已恢复本次操作前的原指纹。',{exact:true}).waitFor();assert.equal((await status()).seed,original.seed);
   await panel.getByRole('button',{name:'完成',exact:true}).click();
   if(process.env.FURY_VERIFY_IDENTITY_RESET==='1')await resetNative(panel,true);
   await page.keyboard.press('Escape');
   await button('设置').click();await button('浅色').click();await button('完成').click();
   await row.getByRole('button',{name:'编辑',exact:true}).click();await page.getByRole('tab',{name:/^高级/}).click();await panel.getByRole('button',{name:'预览指纹变化',exact:true}).waitFor();
   await page.screenshot({path:resolve('dist-win/environment-identity-light.png')});await page.keyboard.press('Escape');
   console.log('IDENTITY_NATIVE: PASS (current packaged entry; actual controls and IPC; copy/replacement review and explicit ack; same-frame guard; independent readback; recovery; no source data loss; dark/light)');
 }
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
}catch(e){await page.screenshot({path:resolve('dist-win/environment-identity-failed.png')});throw e}finally{await browser.close()}
