// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual Tauri controls, native save dialog and independent file/browser readback.
import assert from 'node:assert/strict';
import {evidence,verifyEntry,readCookieExport} from './cookie-native.mjs';
import {readFileSync,existsSync,readdirSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
const button=name=>page.getByRole('button',{name,exact:true});
const errors=[];page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
const picker=(path,cancel=false)=>execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',readFileSync(resolve('tools/verify-cookie-export-dialog.ps1'),'utf8')],{env:{...process.env,FURY_NATIVE_SAVE_PATH:path,FURY_NATIVE_SAVE_CANCEL:cancel?'1':'0'},windowsHide:true,timeout:25000,encoding:'utf8'});
try{
 await verifyEntry(page);
 await assert.rejects(invoke('export_cookies',{id,origin:'local'}),error=>String(error).includes('Command export_cookies not found'),'The retired desktop export command is absent from the real handler');
 console.log('COOKIE_RETIRED_EXPORT_COMMAND: PASS');
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 const expires=Math.floor(Date.now()/1000)+3600;
 const cookies=[{name:'export_shared',value:'SHARED_NATIVE_SECRET',domain:'.check.invalid',path:'/',expires,httpOnly:true},{name:'export_host',value:'HOST_NATIVE_SECRET',domain:'www.check.invalid',path:'/',expires,sameSite:'Lax'},{name:'export_third',value:'PARTITION_NATIVE_SECRET',domain:'cdn.third.invalid',path:'/',expires,secure:true,partitionKey:{topLevelSite:'https://check.invalid',hasCrossSiteAncestor:true}},{name:'export_unrelated',value:'UNRELATED_NATIVE_SECRET',domain:'unrelated.invalid',path:'/',expires}];
 const profileInfo=(await invoke('profiles')).find(p=>p.id===id),gecko=profileInfo.overrides?.core_version?.startsWith('camoufox-');
 const manage=operation=>invoke('manage_cookies',{id,origin:'local',requestId:crypto.randomUUID(),operation});
 if(gecko){
  const input={text:JSON.stringify(cookies),target:''};
  const plan=await manage({action:'import_preview',input});
  assert.equal((await manage({action:'import_apply',input,token:plan.token,selected:plan.ready})).state,'applied');
 }else await invoke('import_cookies',{id,origin:'local',cookies});
 const current=async()=>gecko?(await manage({action:'list',reveal:true})).records.map(row=>row.cookie):(await readCookieExport(invoke,{id,origin:'local'})).cookies;
 const original=await current();
 const profile=(await invoke('profiles')).find(p=>p.id===id);await page.locator('#profile-search').fill(profile.name);const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});if(await row.getByRole('checkbox').isChecked())await row.getByRole('checkbox').uncheck();
 const openCookies=async()=>{const entry=row.getByRole('button',{name:'Cookie',exact:true});assert.ok((await entry.getAttribute('title')).includes(profile.name));await entry.focus();await page.keyboard.press('Enter');assert.equal(await row.getByRole('checkbox').isChecked(),false,'Direct entry preserves unselected row');};
 await openCookies();const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});
 await mButton('刷新').click();const selected=modal.locator('tr[data-cookie-id]').filter({hasText:'export_shared'});await selected.getByRole('checkbox').check();await mButton('导出选中 1 条').click();
 const plan=async()=>{await mButton('预览导出').click();await mButton('预览导出').click({trial:true});},ack=()=>modal.getByRole('checkbox',{name:/^确认导出这 \d+ 条含登录数据的记录。$/}).check();
 await plan();await modal.getByText('1 条 Cookie',{exact:true}).waitFor();assert.ok(!(await modal.innerText()).includes('NATIVE_SECRET'));assert.equal(await mButton('保存文件…').isDisabled(),true);
 const cancelled=join(process.env.FURY_COOKIE_EXPORT_HOME,`cancelled-${width}.json`);await ack();await mButton('保存文件…').click();console.log(picker(cancelled,true).trim());await modal.getByText('已取消保存，未写入文件。',{exact:true}).waitFor();assert.equal(existsSync(cancelled),false);
 const target=join(process.env.FURY_COOKIE_EXPORT_HOME,`selected-${width}.json`);await ack();await mButton('保存文件…').click();console.log(picker(target).trim());await modal.getByText('已将 1 条 Cookie 保存到所选文件。',{exact:true}).waitFor();const file=JSON.parse(readFileSync(target,'utf8'));assert.equal(file.length,1);assert.equal(file[0].name,'export_shared');assert.equal(file[0].value,'SHARED_NATIVE_SECRET');assert.equal(await modal.getByRole('textbox',{name:'导出文件内容',exact:true}).count(),0,'Normal save never sends file contents to the WebView');
 await modal.getByLabel('导出范围',{exact:true}).selectOption('site');await modal.getByLabel('站点源地址',{exact:true}).fill('https://www.check.invalid/');await plan();await modal.getByText('3 条 Cookie',{exact:true}).waitFor();await modal.getByText('共享父域 1 条',{exact:true}).waitFor();await modal.getByText('第三方分区 1 条',{exact:true}).waitFor();await ack();await mButton('高级：显示文件内容').click();const visible=modal.getByRole('textbox',{name:'导出文件内容',exact:true});await visible.waitFor();const site=JSON.parse(await visible.inputValue());assert.equal(site.length,3);assert.ok(site.some(c=>c.partitionKey?.topLevelSite==='https://check.invalid'));assert.ok(!site.some(c=>c.name==='export_unrelated'));
 await modal.getByLabel('文件格式',{exact:true}).selectOption('netscape');assert.equal(await visible.count(),0,'Changing format clears plaintext and stale consent');await plan();await modal.getByText(/Netscape 不承载/).waitFor();assert.equal(await mButton('保存文件…').isDisabled(),true);
 await modal.getByLabel('文件格式',{exact:true}).selectOption('json');await plan();await mButton('预览导出').focus();await page.keyboard.press('Tab');assert.ok(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')));assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);await page.screenshot({path:evidence(`cookie-export-native-dark-${width}.png`)});
 await mButton('关闭').click();await button('设置').click();await button('浅色').click();await button('完成').click();await openCookies();await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();await modal.getByRole('group',{name:'导入 / 导出',exact:true}).getByRole('button',{name:'导出 Cookie',exact:true}).click();assert.equal(await modal.getByRole('textbox',{name:'导出文件内容',exact:true}).count(),0);await plan();await page.screenshot({path:evidence(`cookie-export-native-light-${width}.png`)});await mButton('关闭').click();
 const after=await current();const canon=rows=>rows.map(c=>JSON.stringify(c,(_key,value)=>value&&typeof value==='object'&&!Array.isArray(value)?Object.fromEntries(Object.entries(value).sort(([a],[b])=>a.localeCompare(b))):value)).sort();assert.deepEqual(canon(after),canon(original));await row.getByRole('checkbox').check();await button('网站与数据').click();await modal.getByRole('tab',{name:'Cookie 管理',exact:true}).waitFor();await mButton('关闭').click();await row.getByRole('checkbox').uncheck();console.log('COOKIE_DIRECT_ENTRY: PASS (unselected row keyboard entry; exact profile title; repeated entry; original single-selection toolbar retained)');assert.deepEqual(errors,[]);
 console.log(`COOKIE_EXPORT_NATIVE_${width}: PASS (actual native save/cancel controls and file readback; selected/site/shared/third-party scopes; lossless JSON and blocked Netscape; explicit sensitive confirmation; no ordinary WebView plaintext; advanced reveal and exit/format clearing; actual browser data unchanged; themes/keyboard)`);
}catch(error){console.log('COOKIE_EXPORT_ALERTS',await page.getByRole('alert').allTextContents());console.log('COOKIE_EXPORT_FIXTURE_FILES',readdirSync(process.env.FURY_COOKIE_EXPORT_HOME));console.log(execFileSync('powershell',['-NoProfile','-Command',"Get-CimInstance Win32_Process -Filter ('ParentProcessId='+$env:FURY_NATIVE_OWNER_PID) | Select-Object ProcessId,Name | ConvertTo-Json -Compress"],{env:process.env,windowsHide:true,encoding:'utf8'}));await page.screenshot({path:evidence('cookie-export-native-failed.png')}).catch(()=>{});throw error}finally{await browser.close()}
