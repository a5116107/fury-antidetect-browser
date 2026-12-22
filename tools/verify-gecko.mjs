// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {existsSync,mkdirSync,readFileSync,rmdirSync,unlinkSync,writeFileSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {chooseWindowsPath} from './native-file-picker.mjs';
import {verifyEntry} from './cookie-native.mjs';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,appId,archive]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
const button=name=>page.getByRole('button',{name,exact:true});
const until=async(check,label,timeout=60_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(120);}assert.fail(label);};
const row=()=>page.locator('.coreRow').filter({hasText:'Firefox · Camoufox 159.0-beta.43'});
async function endpointRecovery(width){
 const home=process.env.FURY_COOKIE_EXPORT_HOME;
 assert.ok(home,'Native harness supplies the exact disposable workspace');
 const {id}=JSON.parse(readFileSync(join(home,'gecko-endpoint.json'),'utf8'));
 assert.match(id,/^[0-9a-f-]{36}$/i);
 const marker=join(home,'profiles',id,'WebDriverBiDiServer.json'),owned=join(marker,'keep');
 if(existsSync(join(home,'embedded-index.html')))process.env.FURY_WORKSPACE_INDEX=join(home,'embedded-index.html');
 await verifyEntry(page);
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
 await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
 await button(width==='900'?'深色':'浅色').click();await button('完成').click();
 const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
 const profile=(await invoke('profiles')).find(p=>p.id===id);assert.ok(profile);
 await page.locator('#profile-search').fill(profile.name);
 const target=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 await target.getByRole('checkbox',{name:profile.name,exact:true}).check();
 const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')});
 if(existsSync(marker))unlinkSync(marker);
 mkdirSync(marker);writeFileSync(owned,'OWNED ENDPOINT PATH FIXTURE');
 try{
  await button('网站与数据').click();
  await modal.getByRole('button',{name:'刷新',exact:true}).click();
  await modal.getByRole('alert').filter({hasText:'Firefox 操作未完成，请检查页面后重试所选操作。'}).waitFor({timeout:45000});
  assert.equal(readFileSync(owned,'utf8'),'OWNED ENDPOINT PATH FIXTURE');
  await until(async()=>await modal.getAttribute('aria-busy')==='false'&&await target.getByRole('button',{name:'启动并切换',exact:true}).isVisible(),
    'Actual failed read settles and the stopped target row refreshes',15000);
  await modal.getByRole('alert').filter({hasText:'Firefox 操作未完成，请检查页面后重试所选操作。'}).waitFor();
  await page.screenshot({path:resolve(`dist-win/gecko-endpoint-native-error-${width}.png`)});
  unlinkSync(owned);rmdirSync(marker);
  const refresh=modal.getByRole('button',{name:'刷新',exact:true});
  await refresh.focus();await page.keyboard.press('Enter');
  await modal.getByText('endpoint_native',{exact:true}).waitFor({timeout:45000});
  assert.equal(await modal.getByRole('alert').count(),0);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
  await page.screenshot({path:resolve(`dist-win/gecko-endpoint-native-recovered-${width}.png`)});
  await modal.getByRole('button',{name:'关闭',exact:true}).click();
  console.log(`GECKO_ENDPOINT_NATIVE_${width}: PASS (actual packaged entry; normal Cookie controls; translated failure; target remains stopped; keyboard retry; real saved Cookie readback; theme/no overflow)`);
 }finally{
  if(existsSync(owned)){assert.equal(readFileSync(owned,'utf8'),'OWNED ENDPOINT PATH FIXTURE');unlinkSync(owned);rmdirSync(marker);}
 }
}
async function sessionRecovery(width){
 const home=process.env.FURY_COOKIE_EXPORT_HOME;
 assert.ok(home,'Native harness supplies the exact disposable workspace');
 const {id}=JSON.parse(readFileSync(join(home,'gecko-session.json'),'utf8'));
 assert.match(id,/^[0-9a-f-]{36}$/i);
 await verifyEntry(page);
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
 await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
 await button(width==='900'?'深色':'浅色').click();await button('完成').click();
 const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
 const profile=(await invoke('profiles')).find(p=>p.id===id);assert.ok(profile);
 await page.locator('#profile-search').fill(profile.name);
 const target=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 for(let attempt=0;attempt<2;attempt++){
  await target.getByRole('button',{name:'启动并切换',exact:true}).click();
  await target.getByRole('button',{name:'停止',exact:true}).waitFor({timeout:45000});
  assert.equal((await invoke('profiles')).find(p=>p.id===id)?.running,true);
  await target.getByRole('button',{name:'停止',exact:true}).click();
  await target.getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:45000});
  assert.equal((await invoke('profiles')).find(p=>p.id===id)?.running,false);
 }
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
 await page.screenshot({path:resolve(`dist-win/gecko-session-native-${width}.png`)});
 console.log(`GECKO_SESSION_NATIVE_${width}: PASS (actual desktop entry; ordinary start/switch and Stop twice; saved profile running readback; light/dark; no overflow)`);
}
async function resourceEditor(){
 const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
 const profiles=()=>invoke('profiles');
 const saved=async()=>(await profiles()).find(p=>p.name==='Target');
 const target=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:'Target',exact:true})});
 const advanced=()=>page.getByRole('tab',{name:'高级',exact:true}).click();
 const open=async()=>{await target.getByRole('button',{name:'编辑',exact:true}).click();await advanced();};
 const expected={block_images:true,block_video:true,allowed_origins:['https://example.test:8443']};
 await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 await open();
 const origins=page.locator('#pd-resource-origins'),images=page.locator('#pd-resource-block_images'),video=page.locator('#pd-resource-block_video');
 const original=(await saved()).overrides;
 for(const value of ['https://example.test/','https://*.example.test',Array(101).fill('https://example.test').join('\n')]){
  await origins.fill(value);await page.locator('#pd-resource-error').waitFor();
  assert.equal(await origins.getAttribute('aria-invalid'),'true');assert.equal(await button('保存').isDisabled(),true);
  assert.deepEqual((await saved()).overrides,original,'Invalid editing does not write a profile');
 }
 await origins.fill(expected.allowed_origins.join('\n'));
 for(const control of [images,video]){await control.focus();await page.keyboard.press('Home');await page.keyboard.press('ArrowDown');await page.keyboard.press('Tab');assert.equal(await control.inputValue(),'true');}
 await page.locator('#pd-fonts-hidden').fill('Fixture resource reset font');
 await page.getByRole('tab',{name:'机型设置',exact:true}).click();await button('全部重置为机型默认值').click();await advanced();
 assert.equal(await images.inputValue(),'true');assert.equal(await video.inputValue(),'true');assert.equal(await origins.inputValue(),expected.allowed_origins[0]);
 assert.equal(await page.locator('#pd-fonts-hidden').inputValue(),'','Machine reset really cleared the independent machine override');
 assert.equal(await page.locator('#pd-net-save').isDisabled(),true,'Gecko network-info hint remains independent');
 await until(()=>button('保存').isEnabled(),'Native resource form is valid');await button('保存').focus();await page.keyboard.press('Enter');await page.getByRole('dialog').waitFor({state:'detached'});
 assert.deepEqual((await saved()).overrides.resource_policy,expected,'Ordinary editor save independently read back through original IPC');
 for(const [theme,label] of [['dark','深色'],['light','浅色']]){
  await button('设置').click();await button(label).click();await button('完成').click();await open();
  for(const size of [{width:900,height:560},{width:1280,height:800}]){
   const view=await page.evaluate(()=>({width:innerWidth,height:innerHeight})),session=await browser.contexts()[0].newCDPSession(page);
   try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-view.width,height:bounds.height+size.height-view.height}});}finally{await session.detach();}
   assert.equal(await images.inputValue(),'true');assert.equal(await video.inputValue(),'true');assert.equal(await origins.inputValue(),expected.allowed_origins[0]);
   await images.focus();await page.keyboard.press('Tab');assert.equal(await video.evaluate(e=>e===document.activeElement),true,'Media keyboard order');
   await page.keyboard.press('Tab');assert.equal(await origins.evaluate(e=>e===document.activeElement),true);
   assert.equal(await page.getByRole('dialog').evaluate(e=>e.scrollWidth>e.clientWidth+1),false);
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
   await origins.scrollIntoViewIfNeeded();await page.screenshot({path:resolve(`dist-win/ag15-media-editor-windows-${theme}-${size.width}.png`)});
  }
  await button('取消').click();
 }
 await target.getByRole('button',{name:/^(启动并切换|打开)$/}).click();await target.getByRole('button',{name:/^(停止|关闭)$/}).waitFor({timeout:45000});
 await open();for(const control of [images,video,origins])assert.equal(await control.isDisabled(),true,'Running media settings are read-only');await button('取消').click();
 await target.getByRole('button',{name:/^(停止|关闭)$/}).click();await target.getByRole('button',{name:/^(启动并切换|打开)$/}).waitFor({timeout:45000});
 assert.deepEqual((await saved()).overrides.resource_policy,expected);
 await open();await images.selectOption('false');await video.selectOption('false');await origins.fill('');await button('保存').click();await page.getByRole('dialog').waitFor({state:'detached'});
 assert.deepEqual((await saved()).overrides.resource_policy,{block_images:false,block_video:false,allowed_origins:[]},'Native explicit off and clearing exceptions replaces the saved policy');
 await open();await images.selectOption('true');await video.selectOption('true');await origins.fill(expected.allowed_origins[0]);await until(()=>button('保存').isEnabled(),'Restored media policy validates');await button('保存').click();await page.getByRole('dialog').waitFor({state:'detached'});
 assert.deepEqual((await saved()).overrides.resource_policy,expected);
 console.log('GECKO_RESOURCE_EDITOR_WINDOWS: PASS (ordinary native edit/save/reopen/off/clear/restore; strict invalid inputs retain original; machine reset preserves resource settings; running read-only; IPC readback; keyboard; dark/light 900/1280; no overflow)');
}
try{
 if(mode==='endpoint')await endpointRecovery(appId);
 else if(mode==='session')await sessionRecovery(appId);
 else if(mode==='resource')await resourceEditor();
 else{
 await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
 await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();await row().waitFor();
 if(mode==='install'){
  await row().getByText('MPL-2.0',{exact:false}).waitFor();
  let pickerError;const picker=chooseWindowsPath(archive,appId).catch(e=>{pickerError=e;});await row().getByRole('button',{name:'导入安装包',exact:true}).click();await picker;if(pickerError)throw pickerError;
  await page.locator('#ask-confirm').click();await row().getByRole('button',{name:'已安装',exact:true}).waitFor({timeout:240_000});
  console.log('GECKO_NATIVE_INSTALL: PASS (ordinary Settings → browser engines; actual native ZIP chooser; confirm/progress/integrity/install readback)');
 }else{
  for(const [theme,label] of [['dark','深色'],['light','浅色']]){
   await page.getByRole('tab',{name:'常规',exact:true}).click();await button(label).click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
   for(const size of [{width:900,height:560},{width:1280,height:800}]){
    const view=await page.evaluate(()=>({width:innerWidth,height:innerHeight})),session=await browser.contexts()[0].newCDPSession(page);
    try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-view.width,height:bounds.height+size.height-view.height}});}finally{await session.detach();}
    assert.ok(await page.locator('.coreManager').evaluate(e=>e.scrollWidth<=e.clientWidth+1));
    await row().locator('summary').focus();await page.keyboard.press('Enter');assert.equal(await row().locator('details').getAttribute('open'),'');await page.keyboard.press('Enter');
    await page.screenshot({path:resolve(`dist-win/gecko-manager-${theme}-${size.width}.png`)});
   }
  }
 }
 await button('完成').click();
 if(mode!=='install'){
  await button('新建环境').click();const dialog=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'新建环境',exact:true})});
  await dialog.locator('#p-name').fill('Native Firefox environment');await dialog.locator('#p-urls').fill('http://check.invalid/native');
  const engine=dialog.locator('#p-core-version');await until(()=>engine.isEnabled(),'Engine choices load');await engine.selectOption('camoufox-159.0-beta.43');
  await dialog.getByRole('tab',{name:'代理',exact:true}).click();await dialog.getByRole('button',{name:'已保存',exact:true}).click();
  await dialog.locator('#p-proxy').click();await page.getByRole('option',{name:/Fixture exit/}).click();
  await dialog.getByRole('button',{name:'创建',exact:true}).click();await dialog.waitFor({state:'detached'});
  const profile=page.locator('tr[data-row]').filter({hasText:'Native Firefox environment'});
  for(let i=0;i<2;i++){
   await profile.getByRole('button',{name:'打开',exact:true}).click();await profile.getByRole('button',{name:'关闭',exact:true}).waitFor({timeout:45_000});
   await profile.getByRole('button',{name:'关闭',exact:true}).click();await profile.getByRole('button',{name:'打开',exact:true}).waitFor({timeout:45_000});
  }
  await profile.getByRole('button',{name:'编辑',exact:true}).click();const editing=page.getByRole('dialog');
  assert.equal(await editing.locator('#p-core-version').inputValue(),'camoufox-159.0-beta.43');
  assert.equal(await editing.locator('#p-core-version option[value=""]').isDisabled(),true);
  const options=await editing.locator('#p-core-version option').evaluateAll(items=>items.map(o=>({value:o.value,disabled:o.disabled})));
  assert.ok(options.filter(o=>!o.value.startsWith('camoufox-')).every(o=>o.disabled));
  await editing.getByRole('tab',{name:'机型设置',exact:true}).click();
  assert.equal(await editing.locator('#p-mem').isDisabled(),true);assert.equal(await editing.locator('#p-gpu').isDisabled(),true);
  await editing.locator('#p-geo').fill('1.25, 2.5');await editing.getByRole('button',{name:'全部重置为机型默认值',exact:true}).click();
  await editing.getByRole('tab',{name:'常规',exact:true}).click();assert.equal(await editing.locator('#p-core-version').inputValue(),'camoufox-159.0-beta.43');
  await editing.getByRole('button',{name:'取消',exact:true}).click();
  console.log('GECKO_NATIVE_PROFILE: PASS (ordinary create/select/save; real launch/close/reopen; persisted pin; cross-engine choices disabled; dark/light 900/1280, keyboard/integrity details, no horizontal overflow)');
 }
 }
 assert.deepEqual(errors,[]);
}catch(error){await page.screenshot({path:resolve('dist-win/gecko-native-failure.png')}).catch(()=>{});throw error;}
finally{await browser.close();}
