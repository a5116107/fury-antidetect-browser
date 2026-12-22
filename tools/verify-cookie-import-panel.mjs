// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual packaged Cookie import controls and independent browser readback.
import assert from 'node:assert/strict';
import {evidence,verifyEntry,readCookieExport,assertCookieRecords} from './cookie-native.mjs';
import {readFileSync,writeFileSync,existsSync} from 'node:fs';
import {createHash,randomUUID} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width,origin="local"]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const timingFile=process.env.FURY_COOKIE_PREVIEW_FILE;
const previewRequests=[];
const largePendingRequests=[];
if(process.env.FURY_VERIFY_COOKIE_PENDING==='1')page.on('request',r=>{
 if(r.url().endsWith('/pending_cookies')){
  const body=JSON.parse(r.postData()||'{}');
  if(body.operation?.input?.text?.length>=300*1024)largePendingRequests.push(body.operation.action);
 }
});
// Timing must not copy, parse and hash the max-size input through CDP on every request.
if(!timingFile)page.on('request',r=>{if(r.url().endsWith('/manage_cookies')){try{const b=JSON.parse(r.postData()||'{}'),op=b.operation;if(op?.action==='import_preview')previewRequests.push({offset:op.offset??0,hasToken:!!op.token,expires:op.token?.expires_at,hash:createHash('sha256').update(JSON.stringify(op.input)).digest('hex')});}catch{}}});
const errors=[],failed=[];page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
const button=name=>page.getByRole('button',{name,exact:true});
const samplePrefix='Fury Cookie sample ';
try{
 if(process.env.FURY_NATIVE_OWNER_PID){
  execFileSync('python',['-c',"import runpy,sys;runpy.run_path('tools/verify-proxy-session.py')['window_size'](int(sys.argv[1]),int(sys.argv[2]),int(sys.argv[3]))",process.env.FURY_NATIVE_OWNER_PID,width,width==='900'?'560':'800'],{stdio:'inherit',windowsHide:true,timeout:20000});
 }
 if(origin==='team')await page.reload();
 await verifyEntry(page);
 const theme=timingFile&&width==='900'?'light':'dark';
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(theme==='dark'?'深色':'浅色').click();await button('完成').click();
 assert.equal(await page.evaluate(()=>document.documentElement.dataset.theme),theme);
 await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
 const profile=(await invoke('profiles')).find(p=>p.id===id);assert.ok(profile);
 const gecko=profile.overrides?.core_version?.startsWith('camoufox-');
 if(timingFile)assert.equal(profile.running,true,'Running-environment timing excludes browser process startup');
 await page.locator('#profile-search').fill(profile.name);
 const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 if(await row.getByRole('checkbox').isChecked())await row.getByRole('checkbox').uncheck();
 const openCookies=async()=>{const entry=row.getByRole('button',{name:'Cookie',exact:true});assert.ok((await entry.getAttribute('title')).includes(profile.name));await entry.focus();await page.keyboard.press('Enter');assert.equal(await row.getByRole('checkbox').isChecked(),false,'Direct entry preserves unselected row');};
 await openCookies();
 const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});
 await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 const input=page.locator('#cookie-import-input');
 if(process.env.FURY_VERIFY_COOKIE_PENDING==='1'){
  const fixture=process.env.FURY_COOKIE_PENDING_INPUT?JSON.parse(process.env.FURY_COOKIE_PENDING_INPUT):null;
  if(fixture){assert.ok(gecko);assert.equal(fixture.cookies.length,6);assert.equal(fixture.selected.length,3);}
  await mButton('下次启动时应用').click();
  await input.fill('Cookie: native_pending_a=NATIVE_PENDING_SECRET; native_pending_b=SECOND_PENDING_SECRET');
  await page.locator('#cookie-import-target').fill('https://check.invalid/');
  await mButton('预览导入').click();await modal.getByText('共识别 2 条记录',{exact:true}).waitFor();
  assert.equal(await mButton('保存 2 条，待下次启动').isDisabled(),true);
  assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('PENDING_SECRET'));
  const inputCookies=fixture?.cookies??[
   {name:'native_pending_a',value:'NATIVE_PENDING_SECRET',domain:'check.invalid',path:'/'},
   {name:'native_pending_b',value:'SECOND_PENDING_SECRET',domain:'check.invalid',path:'/',...(gecko?{partition:{type:'gecko',storeId:'firefox-default',firstPartyDomain:'first.invalid'}}:{})}
  ];
  const largePending=JSON.stringify(inputCookies)+' '.repeat(300*1024),count=fixture?.selected.length??2;
  await modal.locator('input[type=file]').setInputFiles({name:'pending.json',mimeType:'application/json',buffer:Buffer.from(largePending)});
  await mButton('预览导入').click();await modal.getByText(`共识别 ${inputCookies.length} 条记录`,{exact:true}).waitFor();
  if(fixture){
   for(let index=1;index<=inputCookies.length;index++)await modal.getByRole('checkbox',{name:`选择第 ${index} 条`,exact:true}).setChecked(fixture.selected.includes(index));
   const previewText=await modal.locator('.cookieImportTable').innerText();
   for(const cookie of inputCookies){assert.ok(previewText.includes(cookie.partition.storeId));if(cookie.partitionKey)assert.ok(previewText.includes(cookie.partitionKey.topLevelSite));assert.ok(!previewText.includes(cookie.value));}
  }else if(gecko)assert.ok((await modal.locator('.cookieImportTable').innerText()).includes('firefox-default / first.invalid'));
  const consent=modal.getByRole('checkbox',{name:`确认将所选 ${count} 条保存到下次正常启动时导入，并在当时更新匹配的已有键。`,exact:true});
  await consent.focus();await page.keyboard.press('Space');assert.equal(await consent.isChecked(),true);
  await mButton(`保存 ${count} 条，待下次启动`).click();await modal.getByText('等待正常启动',{exact:true}).waitFor();
  assert.equal(await input.inputValue(),'','Saved secret input is released');
  const saved=(await invoke('pending_cookies',{id,origin,requestId:randomUUID(),operation:{action:'inspect'}})).pending;
  assert.equal(saved.state,'queued');assert.equal(saved.total,count);assert.ok(!JSON.stringify(saved).includes('PENDING_SECRET'));
  assert.deepEqual(largePendingRequests,['preview','stage'],'Both pending commands receive the large original input');
  assert.equal((await invoke('profiles')).find(p=>p.id===id).running,false,'Save never starts a browser');
  await modal.getByText(`查看所选范围与逐条结果（${count}）`,{exact:true}).click();
  if(fixture){
   assert.deepEqual(saved.rows.map(row=>row.index),fixture.selected);
   const scopeText=await modal.innerText();
   for(const index of fixture.selected){const cookie=inputCookies[index-1];assert.ok(scopeText.includes(cookie.partition.storeId));if(cookie.partitionKey)assert.ok(scopeText.includes(cookie.partitionKey.topLevelSite));}
   for(const cookie of inputCookies)assert.ok(!scopeText.includes(cookie.value));
  }else{
   assert.ok((await modal.innerText()).includes('native_pending_a'));assert.ok(!(await modal.innerText()).includes('NATIVE_PENDING_SECRET'));
   if(gecko)assert.ok((await modal.innerText()).includes('firefox-default / first.invalid'));
  }
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
  await page.screenshot({path:evidence(`cookie-pending-native-${origin}${fixture?'-partitions':''}-dark-${width}.png`)});
  await mButton('清除待应用记录').click();
  await page.getByRole('dialog').filter({hasText:'清除此版本的 Cookie 待应用记录？'}).last().getByRole('button',{name:'取消',exact:true}).click();
  assert.equal((await invoke('pending_cookies',{id,origin,requestId:randomUUID(),operation:{action:'inspect'}})).pending.version,saved.version);
  await mButton('关闭').click();await row.getByRole('button',{name:'启动并切换',exact:true}).click();
  await row.getByRole('button',{name:'切换',exact:true}).waitFor({timeout:25000});
  const current=(await invoke('pending_cookies',{id,origin,requestId:randomUUID(),operation:{action:'inspect'}})).pending;
  assert.equal(current?.state,'applied');assert.equal(current.version,saved.version);
  const cookies=gecko?(await invoke('manage_cookies',{id,origin,requestId:randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie):(await readCookieExport(invoke,{id,origin})).cookies;
  if(fixture)assertCookieRecords(cookies.filter(cookie=>cookie.name==='native_partition'),fixture.expected);
  else{
   assert.equal(cookies.find(c=>c.name==='native_pending_a')?.value,'NATIVE_PENDING_SECRET');
   if(gecko)assert.equal(cookies.find(c=>c.name==='native_pending_b')?.partition?.firstPartyDomain,'first.invalid');
  }
  await button('设置').click();await button('浅色').click();await button('完成').click();
  await openCookies();await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
  await modal.getByText('已应用并核对，不会重复执行',{exact:true}).waitFor();
  assert.equal(await mButton('下次启动时应用').isDisabled(),true,'Running profiles keep next-start mode unavailable');
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
  await page.screenshot({path:evidence(`cookie-pending-native-${origin}${fixture?'-partitions':''}-light-${width}.png`)});
  await mButton('关闭').click();
  await invoke('stop',{profileId:id,origin});
  console.log(`COOKIE_PENDING_NATIVE_${origin}_${width}${fixture?'_PARTITIONS':''}: PASS (300 KiB preview/stage; actual saved version/scope; no pre-start launch; keyboard confirmation; cancelled clear preserves version; ordinary Start and switch applies; independent browser readback; 2 themes; no overflow)`);
 }else{
 await input.fill('Cookie: discarded=NATIVE_DISCARDED_SECRET');
 await modal.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'取消',exact:true}).click();
 assert.ok((await input.inputValue()).includes('NATIVE_DISCARDED_SECRET'));
 await modal.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'丢弃草稿',exact:true}).click();
 await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();assert.equal(await input.inputValue(),'','Discarding a tab draft releases the secret input');
 await input.fill('Cookie: native_import_a=NATIVE_SECRET; native_import_b=SECOND_SECRET');
 await mButton('预览导入').click();await modal.getByText('共识别 2 条记录',{exact:true}).waitFor();
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isDisabled(),true);
 await page.locator('#cookie-import-target').fill('https://www.check.invalid/');await mButton('预览导入').click();
 await modal.getByRole('checkbox',{name:'确认导入所选 2 条，并更新其中匹配的已有记录。',exact:true}).waitFor();
 assert.equal(await mButton('导入 2 条').isDisabled(),true);assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('NATIVE_SECRET'));
 await modal.getByRole('checkbox',{name:'确认导入所选 2 条，并更新其中匹配的已有记录。',exact:true}).check();await mButton('导入 2 条').click();
 await modal.getByText('导入已核对',{exact:true}).waitFor();
 const exported=gecko?{cookies:(await invoke('manage_cookies',{id,origin,requestId:randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie)}:await readCookieExport(invoke,{id,origin});
 assert.equal(exported.cookies.find(c=>c.name==='native_import_a')?.value,'NATIVE_SECRET');
 const nativeRecord=exported.cookies.find(c=>c.name==='native_import_a');assert.equal(nativeRecord?.domain,'www.check.invalid');
 assert.equal(nativeRecord?.session??(nativeRecord?.expires===undefined),true);
 assert.equal(await input.inputValue(),'','Successful input secrets are released from the editor');assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true,'Async import keeps keyboard focus in the panel');
 // Content detection wins over extension. Upload a fixture through the actual
 // browser file input, not an invented file read API or a DOM data mutation.
 const text=JSON.stringify([{name:'native_file',value:'FILE_SECRET_FIRST',domain:'check.invalid',path:'/'},{name:'native_file',value:'FILE_SECRET_LAST',domain:'check.invalid',path:'/'},{name:'bad',value:'BAD_SECRET',domain:'.com'}]);
 await modal.locator('input[type=file]').setInputFiles({name:'cookies.txt',mimeType:'text/plain',buffer:Buffer.from(text)});
 await mButton('预览导入').click();await modal.getByText('共识别 3 条记录',{exact:true}).waitFor();
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isDisabled(),true);
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 2 条',exact:true}).isChecked(),true);
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 3 条',exact:true}).isDisabled(),true);
 assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('FILE_SECRET'));
 await mButton('关闭').click();const confirm=page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'});
 await confirm.getByRole('button',{name:'取消',exact:true}).click();assert.ok((await input.inputValue()).includes('FILE_SECRET_LAST'),'Cancel close preserves draft');
 await page.screenshot({path:evidence(`cookie-import-native-preview-${width}.png`)});
 await modal.getByRole('checkbox',{name:'确认导入所选 1 条，并更新其中匹配的已有记录。',exact:true}).check();
 await mButton('导入 1 条').click();await modal.getByText('导入已核对',{exact:true}).waitFor();
 const second=gecko?{cookies:(await invoke('manage_cookies',{id,origin,requestId:randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie)}:await readCookieExport(invoke,{id,origin});assert.equal(second.cookies.find(c=>c.name==='native_file')?.value,'FILE_SECRET_LAST');
 assert.equal(second.cookies.find(c=>c.name==='native_import_a')?.value,'NATIVE_SECRET','Unrelated keys retained');
 if(profile.overrides?.core_version?.startsWith('camoufox-')){
  await modal.getByRole('tab').first().click();await mButton('刷新').click();
  let managed=modal.locator('tr[data-cookie-id]').filter({hasText:'native_file'});
  await managed.getByRole('button',{name:'编辑',exact:true}).click();
  await modal.getByLabel('值',{exact:true}).fill('NATIVE_GECKO_EDIT');await mButton('保存').click();
  await modal.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
  assert.ok(!(await modal.innerText()).includes('NATIVE_GECKO_EDIT'));
  const read=async()=>await invoke('manage_cookies',{id,origin,requestId:randomUUID(),operation:{action:'list',reveal:true}});
  let actual=await read();assert.equal(actual.records.find(row=>row.cookie.name==='native_file')?.cookie.value,'NATIVE_GECKO_EDIT');
  assert.equal(actual.records.find(row=>row.cookie.name==='native_file')?.cookie.partition.type,'gecko');
  const original=actual.records.find(row=>row.cookie.name==='native_file');
  const alternate=await invoke('manage_cookies',{id,origin,requestId:randomUUID(),operation:{action:'create',cookie:{...original.cookie,value:'NATIVE_FPI_PEER_SECRET',partition:{...original.cookie.partition,firstPartyDomain:'first.invalid'}}}});
  assert.equal(alternate.state,'applied');
  await mButton('刷新').click();
  const scoped=modal.locator(`tr[data-cookie-id="${alternate.record.id}"]`);
  await scoped.waitFor();
  assert.ok((await scoped.innerText()).includes('firefox-default / first.invalid'));
  assert.ok((await scoped.getByRole('checkbox').getAttribute('aria-label')).includes('firefox-default / first.invalid'));
  assert.ok(!(await modal.locator(`tr[data-cookie-id="${original.id}"]`).innerText()).includes('first.invalid'));
  await scoped.getByRole('button',{name:'编辑',exact:true}).click();
  assert.ok((await modal.locator('.cookieEditor').innerText()).includes('firefox-default / first.invalid'));
  await modal.getByLabel('值',{exact:true}).fill('NATIVE_FPI_EDIT_SECRET');await mButton('保存').click();
  await modal.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
  actual=await read();
  assert.equal(actual.records.find(row=>row.id===original.id)?.cookie.value,'NATIVE_GECKO_EDIT');
  assert.equal(actual.records.find(row=>row.id===alternate.record.id)?.cookie.value,'NATIVE_FPI_EDIT_SECRET');
  const scopedDelete=async()=>{
   await modal.locator(`tr[data-cookie-id="${alternate.record.id}"]`).getByRole('button',{name:'删除',exact:true}).click();
   const confirm=page.getByRole('dialog').filter({hasText:'native_file · check.invalid'}).last();
   assert.ok((await confirm.innerText()).includes('firefox-default / first.invalid'));
   assert.ok(!(await confirm.innerText()).includes('NATIVE_FPI_EDIT_SECRET'));
   return confirm;
  };
  await (await scopedDelete()).getByRole('button',{name:'取消',exact:true}).click();
  assert.equal((await read()).records.filter(row=>row.cookie.name==='native_file').length,2);
  await (await scopedDelete()).getByRole('button',{name:'删除',exact:true}).click();
  await modal.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
  actual=await read();
  assert.equal(actual.records.filter(row=>row.cookie.name==='native_file').length,1);
  assert.equal(actual.records.find(row=>row.id===original.id)?.cookie.value,'NATIVE_GECKO_EDIT');
  console.log(`GECKO_COOKIE_SCOPE_NATIVE_${width}: PASS (same-name/domain/path FPI peers; list/editor/delete show exact identity; cancel writes nothing; selected edit/delete preserve the default peer)`);
  managed=modal.locator('tr[data-cookie-id]').filter({hasText:'native_file'});
  await managed.getByRole('button',{name:'删除',exact:true}).click();
  const confirm=page.getByRole('dialog').filter({hasText:'native_file · check.invalid'}).last();
  await confirm.getByRole('button',{name:'删除',exact:true}).click();
  await modal.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();actual=await read();
  assert.ok(!actual.records.some(row=>row.cookie.name==='native_file'));
  assert.equal(actual.records.find(row=>row.cookie.name==='native_import_a')?.cookie.value,'NATIVE_SECRET');
  console.log(`GECKO_COOKIE_CRUD_NATIVE_${width}: PASS (actual edit/delete controls; masked result; native provenance and untouched peer independently read back)`);
  await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 }
 // 10k input stays off the React parsing path and renders a single 100-row page.
 if(timingFile){
  assert.equal(Buffer.byteLength(readFileSync(timingFile)),10*1024*1024);
  if(!await page.evaluate(()=>!!window.__furyCookiePreviewTiming)){
   await page.evaluate(`(()=>{${readFileSync(new URL('cookie-preview-timing.mjs',import.meta.url),'utf8')}\n})()`);
  }
  await modal.locator('input[type=file]').setInputFiles(timingFile);
 }else{
  const large=JSON.stringify(Array.from({length:10000},(_,i)=>({name:'native_bulk_'+i,value:'BULK_SECRET',domain:'host'+i+'.invalid',path:'/'})));
  await input.fill(large);
 }
 let lastSample=0;const samples=[];
 if(timingFile){const title=await page.title();if(title.startsWith(samplePrefix))lastSample=JSON.parse(title.slice(samplePrefix.length)).seq;}
 const readSample=async()=>{
  await page.waitForFunction(({last,prefix})=>document.title.startsWith(prefix)&&JSON.parse(document.title.slice(prefix.length)).seq>last,{last:lastSample,prefix:samplePrefix},{timeout:20000});
  const sample=JSON.parse((await page.title()).slice(samplePrefix.length));
  assert.equal(sample.seq,lastSample+1);assert.ok(0<sample.reply&&sample.reply<=sample.ready&&sample.ready<=sample.frame);
  assert.ok(sample.bytes>10*1024*1024,'The real command sent the full original max-size input');
  lastSample=sample.seq;samples.push(sample);
 };
 const start=Date.now();await mButton('预览导入').click();await modal.getByText('共识别 10000 条记录',{exact:true}).waitFor();
 const elapsed=Date.now()-start;assert.equal(await modal.locator('.cookieImportTable tbody tr').count(),100);
 if(timingFile){
  await readSample();
  for(let i=0;i<9;i++){
   await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).uncheck();
   await mButton('重新预览').click();await readSample();
   assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isChecked(),true);
  }
  assert.equal(await modal.getByRole('checkbox',{name:'选择第 2 条',exact:true}).isDisabled(),true);
  const output=evidence('cookie-preview-samples.json');
  const previous=existsSync(output)?JSON.parse(readFileSync(output,'utf8')):[];
  const all=[...previous,...samples];writeFileSync(output,JSON.stringify(all));
  console.log(`COOKIE_PREVIEW_INITIAL windows ${width}:`,JSON.stringify(samples[0]));
  if(all.length===20){
   for(const key of ['sent','headers','reply','ready','frame']){
    const values=all.map(s=>s[key]),sorted=[...values].sort((a,b)=>a-b);
    console.log(`COOKIE_PREVIEW_TIMING windows ${key}: n=20 p50=${(sorted[9]+sorted[10])/2}ms p95=${sorted[18]}ms max=${sorted[19]}ms samples=${JSON.stringify(values)}`);
   }
   const p95=all.map(s=>s.frame).sort((a,b)=>a-b)[18];
   console.log(`COOKIE_PREVIEW_2S windows: ${p95<=2000?'MET':'OVER'}`);assert.ok(p95<=2000,`Preview p95 ${p95}ms exceeds 2000ms`);
  }else assert.equal(all.length,10);
 }
 await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).uncheck();
 await mButton('下一页').click();await modal.getByRole('checkbox',{name:'选择第 101 条',exact:true}).waitFor();
 await mButton('上一页').click();assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isChecked(),false,'Pagination retains explicit exclusions');
 assert.equal(await mButton(`导入 ${timingFile?9997:9999} 条`).isDisabled(),true);
 assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('BULK_SECRET'));
 if(width==='900'){assert.equal(await page.evaluate(()=>innerWidth),900);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);}
 await mButton('重新预览').focus();await page.keyboard.press('Tab');assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true);
 await page.screenshot({path:evidence(`cookie-import-native-large-${width}.png`)});
 await mButton('关闭').click();await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'丢弃草稿',exact:true}).click();
 await button('设置').click();await button('浅色').click();await button('完成').click();
 assert.equal(await page.evaluate(()=>document.documentElement.dataset.theme),'light');
 await openCookies();await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();assert.equal(await input.inputValue(),'');
 await page.screenshot({path:evidence(`cookie-import-native-light-${width}.png`)});await mButton('关闭').click();
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
 console.log(`COOKIE_IMPORT_NATIVE_${width}: PASS (current packaged entry; actual header/file recognition; missing target; duplicate/invalid states; explicit selection/confirmation; independent browser readback; no expiry invention; draft cancel/discard; 10k ${elapsed}ms with 100 rows and retained pagination selection; theme/keyboard/no overflow)`);
 }
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
}catch(error){console.log('COOKIE_IMPORT_PREVIEW_REQUEST_IDENTITIES',JSON.stringify(previewRequests));await page.screenshot({path:evidence('cookie-import-native-failed.png')});throw error}finally{await browser.close()}
