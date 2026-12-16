// SPDX-License-Identifier: AGPL-3.0-or-later
// Native Tauri/Agent UI. The retained-only fixture seeds SQLite before launch.
import assert from 'node:assert/strict';
import {inspectWorkspaceControl} from './workspace-visual.mjs';
import {readFileSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width,mode]=process.argv.slice(2);
const retainedOnly=mode==='--retained-only';
const browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
const button=name=>page.getByRole('button',{name,exact:true});
try{
 await page.waitForLoadState('domcontentloaded');
 await page.waitForFunction(()=>!!window.__TAURI_INTERNALS__);
 const entry=readFileSync(process.env.FURY_WORKSPACE_INDEX||new URL('../desktop/dist/index.html',import.meta.url),'utf8').match(/src="\/assets\/([^"]+\.js)"/)[1];
 assert.ok((await page.locator('script[type=module]').getAttribute('src')).endsWith('/assets/'+entry));
 console.log(`ACTIVITY_LOADED_ENTRY: PASS ${entry}`);
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
 await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 const profile=(await invoke('profiles')).find(p=>p.id===id);assert.ok(profile);
 await page.locator('#profile-search').fill(profile.name);
 const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 if(!(await row.getByRole('checkbox').isChecked()))await row.getByRole('checkbox').check();
 const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});
 const activityTab=modal.getByRole('tab',{name:'访问网站',exact:true});
 const view=name=>modal.getByRole('group',{name:'网站记录视图'}).getByRole('button',{name,exact:true});
 const addresses=modal.locator('.siteActivityTable code');
 const masked=async count=>{
   await mButton('显示完整地址').waitFor();
   assert.equal(await addresses.count(),count);
   assert.doesNotMatch(await modal.locator('.siteActivityTable').innerText(),/PRIVATE|SECRET/);
 };
 async function verifyKeyboardZoom(theme){
   const close=mButton('关闭'), table=modal.locator('.siteActivityTableWrap');
   const next=mButton('下一页'), previous=mButton('上一页');
   const isFocused=control=>control.evaluate(el=>el===document.activeElement);
   let minText,minBoundary,minFocus;
   const hit=async control=>{
     const state=await control.evaluate(inspectWorkspaceControl,'activity');
     assert.deepEqual(state.viewport,[Number(width),width==='900'?560:800]);
     assert.equal(state.theme,theme);
     minText=Math.min(minText,state.textContrast);
     minBoundary=Math.min(minBoundary,state.boundaryContrast);
     minFocus=Math.min(minFocus,state.focusContrast);
     return state;
   };
   const reach=async(control,name,key='Tab')=>{
     for(let step=0;step<16;step++){
       if(await isFocused(control))return hit(control);
       await page.keyboard.press(key);
     }
     assert.fail(`${name}: ${key} never focused the control`);
   };
   try {
     for(const zoom of [1.5,2,1]){
       minText=minBoundary=minFocus=Infinity;
       await page.evaluate(z=>document.documentElement.style.zoom=String(z),zoom);
       await button('网站与数据').click();
       assert.equal((await reach(activityTab,'Visited websites')).zoom,zoom);
       await page.keyboard.press('Enter');
       await reach(modal.getByRole('combobox',{name:'时间范围'}),'Time range');
       await reach(mButton('读取网站记录'),'Read');
       await page.keyboard.press('Enter');
       await mButton('重新读取').waitFor();
       await hit(mButton('重新读取'));
       await reach(view('保留访问记录'),'Retained visits');
       await page.keyboard.press('Enter');
       await modal.getByText(/第 1–100/).waitFor();await masked(100);
       await reach(mButton('显示完整地址'),'Show');
       await page.keyboard.press('Enter');
       await addresses.filter({hasText:'PRIVATE'}).last().waitFor();
       await hit(mButton('隐藏完整地址'));
       await page.keyboard.press('Enter');await masked(100);
       await reach(table,'Table');
       for(const key of ['End','Home','End']){
         await page.keyboard.press(key);
         const seen=await table.evaluate(async (el,key)=>{
           let state;
           const end=performance.now()+2000;
           do {
             await new Promise(done=>requestAnimationFrame(done));
             const remaining=key==='End'?el.scrollHeight-el.scrollTop-el.clientHeight:el.scrollTop;
             state={key,remaining,scrollTop:el.scrollTop,focused:el===document.activeElement};
             if(state.focused&&remaining<=2)return state;
           } while(performance.now()<end);
           return state;
         },key);
         assert.ok(seen.focused&&seen.remaining<=2,JSON.stringify(seen));
       }
       await reach(next,'Next page');
       await page.keyboard.press('Enter');
       await modal.getByText(/第 101–140/).waitFor();await masked(40);
       await hit(previous);
       assert.equal(await table.evaluate(el=>el.scrollTop),0,'Next page starts at its first record');
       await page.keyboard.press('Enter');
       await modal.getByText(/第 1–100/).waitFor();await masked(100);
       await hit(next);
       await page.keyboard.press('Tab');await hit(close);
       await page.keyboard.press('Shift+Tab');await hit(next);
       await page.keyboard.press('Tab');await page.keyboard.press('Enter');
       await modal.waitFor({state:'hidden'});
       assert.ok(await isFocused(button('网站与数据')),'Closing restores focus to the opener');
       console.log(`ACTIVITY_KEYBOARD_ZOOM: PASS ${width} ${theme} ${zoom*100}% contrast text=${minText.toFixed(2)} boundary=${minBoundary.toFixed(2)} focus=${minFocus.toFixed(2)}`);
     }
   } finally {await page.evaluate(()=>document.documentElement.style.zoom='')}
 }
 if(retainedOnly)await verifyKeyboardZoom('dark');
 await button('网站与数据').click();
 await activityTab.click();
 await modal.getByText('尚未读取网站记录',{exact:true}).waitFor();
 await mButton('读取网站记录').click();await mButton('重新读取').waitFor();
 const independent=await invoke('site_activity',{id,origin:'local',request:{action:'read',request_id:crypto.randomUUID(),days:30}});
 assert.ok(independent.retained_visits>=140);assert.equal(independent.current_tabs,0);
 if(retainedOnly)assert.equal(independent.retained_visits,140);
 await invoke('site_activity',{id,origin:'local',request:{action:'close',snapshot:independent.snapshot}});
 assert.equal(await modal.getByText('check.invalid',{exact:true}).count(),1);
 const reveal=async()=>{
   await mButton('显示完整地址').click();
   await addresses.filter({hasText:'PRIVATE'}).first().waitFor();
   if(retainedOnly)assert.equal(await addresses.filter({hasText:'?q=PRIVATE#SECRET'}).count(),await addresses.count());
 };
 const visits=async()=>{
   await view('保留访问记录').click();await modal.getByText(/第 1–100/).waitFor();await masked(100);
 };
 await visits();await reveal();
 await mButton('隐藏完整地址').press('Enter');await masked(100);
 assert.ok(await mButton('显示完整地址').evaluate(el=>document.activeElement===el));
 await reveal();await mButton('下一页').click();await modal.getByText(/第 101–/).waitFor();
 await masked(independent.retained_visits-100);
 await reveal();await mButton('上一页').click();await modal.getByText(/第 1–100/).waitFor();await masked(100);
 await reveal();await view('当前网页').click();await modal.getByText('未观测到匹配的当前网页',{exact:true}).waitFor();
 await masked(0);await visits();
 await view('访问网站').click();
 await mButton('check.invalid').click();await modal.locator('.siteActivityContext').getByText('check.invalid',{exact:true}).waitFor();
 assert.ok((await modal.locator('tbody').innerText()).includes('check.invalid'));
 await mButton('在 Cookie 中搜索此主机').click();await modal.getByRole('tab',{name:'Cookie 管理',exact:true}).waitFor();assert.equal(await modal.getByRole('textbox',{name:'搜索名称或域名'}).inputValue(),'check.invalid');
 await modal.getByRole('tab',{name:'访问网站',exact:true}).click();await mButton('读取网站记录').click();await mButton('重新读取').waitFor();
 await view('当前网页').click();
 await modal.getByText('未观测到匹配的当前网页',{exact:true}).waitFor();
 if(width==='900'){
   assert.equal(await page.evaluate(()=>innerWidth),900);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
   await mButton('重新读取').focus();await page.keyboard.press('Tab');assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true);
   await page.screenshot({path:resolve('dist-win/environment-activity-minimum.png')});
 }else{
   await page.screenshot({path:resolve('dist-win/environment-activity-dark.png')});
 }
 if(width!=='900'){
   await visits();await reveal();
   console.log('ACTIVITY_NATIVE_PAGING: PASS hidden on both page changes and across views, waiting for snapshot expiry');
   await modal.getByText('临时结果已到期，或来源／运行环境已变化，请重新读取。',{exact:true}).waitFor({timeout:130000});
   await masked(100);assert.ok(await mButton('显示完整地址').isDisabled());
   assert.ok(await view('访问网站').isDisabled());assert.ok(await mButton('下一页').isDisabled());
   await page.waitForFunction(()=>document.activeElement===document.querySelector('.siteActivityToolbar .primary'));
   await mButton('重新读取').click();await modal.getByRole('button',{name:'check.invalid',exact:true}).waitFor();
   await visits();
   console.log('ACTIVITY_NATIVE_EXPIRY: PASS (two-minute UI expiry clears revealed addresses, disables paging and reveal, explicit reread recovers masked records)');
 }
 await page.keyboard.press('Escape');await modal.waitFor({state:'hidden'});
 if(width!=='900'&&!retainedOnly){
   await row.getByRole('button',{name:'启动并切换',exact:true}).click();await row.getByRole('button',{name:'停止',exact:true}).waitFor();
   await button('网站与数据').click();await modal.getByRole('tab',{name:'访问网站',exact:true}).click();await mButton('读取网站记录').click();await mButton('重新读取').waitFor();
   await modal.getByText('当前网页需要已运行的浏览器和既有受控连接；此面板不会自行开放调试端口。',{exact:true}).waitFor();
   assert.ok((await modal.locator('.siteActivitySummary').innerText()).includes('待核对'));
   await mButton('关闭').click();await row.getByRole('button',{name:'停止',exact:true}).click();await row.getByRole('button',{name:'启动并切换',exact:true}).waitFor();
   // Exercise the separately authorized diagnostic launch through real Tauri,
   // not by opening a port in the read-only activity feature itself.
   await invoke('launch',{profileId:id,origin:'local',force:false,diagnostics:true});await row.getByRole('button',{name:'停止',exact:true}).waitFor();
   await button('网站与数据').click();await modal.getByRole('tab',{name:'访问网站',exact:true}).click();await mButton('读取网站记录').click();await mButton('重新读取').waitFor();
   const live=await invoke('site_activity',{id,origin:'local',request:{action:'read',request_id:crypto.randomUUID(),days:30}});
   assert.equal(live.tabs_state,'observed');assert.ok(live.current_tabs>=1);
   await invoke('site_activity',{id,origin:'local',request:{action:'close',snapshot:live.snapshot}});
   if(live.history_state==='busy'){
     await modal.getByText('浏览器正在占用历史库。当前网页仍单独展示；正常停止环境后可重新读取保留的历史。',{exact:true}).waitFor();
     assert.equal(live.retained_visits,null);
   }
   await modal.getByRole('group',{name:'网站记录视图'}).getByRole('button',{name:'当前网页',exact:true}).click();await modal.locator('tbody tr').first().waitFor();
   await mButton('关闭').click();await row.getByRole('button',{name:'停止',exact:true}).click();await row.getByRole('button',{name:'启动并切换',exact:true}).waitFor();
   console.log('ACTIVITY_NATIVE_LIVE: PASS (normal start keeps diagnostic port closed and truthfully shows unknown tabs; actual separately authorized Tauri diagnostic launch shows real tabs; history lock state agrees with independent service; normal stop)');
 }

 await button('设置').click();await button('浅色').click();await button('完成').click();
 if(retainedOnly)await verifyKeyboardZoom('light');
 await button('网站与数据').click();await modal.getByRole('tab',{name:'访问网站',exact:true}).click();await mButton('读取网站记录').click();await mButton('重新读取').waitFor();
 await page.screenshot({path:resolve('dist-win/environment-activity-light.png')});await mButton('关闭').click();
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
 console.log(`ACTIVITY_NATIVE_${width}: PASS (current native entry; ordinary controls; independent Agent readback; true site/history/tab views; 100-row pagination; explicit URL reveal/hide; precise host and Cookie link; normal close/reopen; themes/keyboard/no overflow)`);
}catch(error){await page.screenshot({path:resolve('dist-win/environment-activity-native-failed.png')});throw error}finally{await browser.close()}
