// SPDX-License-Identifier: AGPL-3.0-or-later
// Real React Cookie panel, synthetic transport. Native/engine flows are tested separately.
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {existsSync,readdirSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';
const root=fileURLToPath(new URL('../desktop/',import.meta.url)),virtual=join(root,'__cookie_panel_fixture.tsx').replaceAll('\\','/');
const require=createRequire(join(root,'package.json'));
const {createServer}=await import(pathToFileURL(require.resolve('vite')));
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const cache=join(process.env.LOCALAPPDATA,'ms-playwright');
const executablePath=readdirSync(cache).filter(n=>/^chromium-\d+$/.test(n)).sort((a,b)=>Number(b.split('-')[1])-Number(a.split('-')[1]))
 .flatMap(n=>[join(cache,n,'chrome-win64/chrome.exe'),join(cache,n,'chrome-win/chrome.exe')]).find(existsSync);
let browser,server,page;
const errors=[],failures=[];
try{
 const moduleSource=String.raw`
 import React,{useState} from "react";import{createRoot}from"react-dom/client";
 import{Cookies}from"./src/components/Cookies";import{api}from"./src/api";import"./src/styles.css";
 localStorage.setItem("fury.language","zh");
 let httpReady=false;
 const site=window as any;
 site.capabilityReads=0;
 api.siteCleanupCapabilities=async()=>{
  site.capabilityReads++;
  const response={http_cache:httpReady,http_cache_code:httpReady?null:"sc.httpUnsupported"};
  if(site.holdCapability)await new Promise(resolve=>{site.releaseCapability=resolve});
  return response;
 };
 (window as any).httpSupport=(ready:boolean)=>{httpReady=ready;};
 let complete:any=null,reject:any=null,active=false,stage="starting",requested=false;
 let counter=0;
 let cookieEngine="chromium";
 (window as any).nativeCookieEngine=()=>{cookieEngine="gecko";for(const row of records){row.cookie={...row.cookie,hostOnly:!row.cookie.domain.startsWith('.'),partition:{type:"gecko",storeId:"firefox-container-7",firstPartyDomain:""}} as any;}};
 let records=[
  {id:"root",revision:"r1",editable:true,session:true,cookie:{name:"same-name",domain:"example.test",path:"/",value:"SECRET_ROOT",httpOnly:true}},
  {id:"nested",revision:"r2",editable:true,session:false,cookie:{name:"same-name",domain:"example.test",path:"/scope",value:"SECRET_NESTED",expires:2000000000,secure:true}},
  {id:"other",revision:"r3",editable:true,session:true,cookie:{name:"other-site",domain:"other.test",path:"/",value:"SECRET_OTHER"}}
 ];
 const copy=(row:any,reveal:boolean)=>{const result=structuredClone(row);if(!reveal)delete result.cookie.value;return result;};
 const manage=window as any;
 manage.pauseRead=(action:string)=>{manage.readAction=action;};
 manage.deleteCalls=0;
 api.manageCookies=async(_id,_origin,_request,op:any)=>{
  if(manage.readAction===op.action){
   manage.readAction=null;
   await new Promise<void>((resolve,reject)=>{manage.releaseRead=(fail:boolean)=>{
    manage.releaseRead=null;
    if(fail)reject({code:"ck.changed"});else resolve();
   };});
  }
  if(op.action==="delete")manage.deleteCalls++;
  if(op.action==="list"){
   const items=records.filter(row=>(!op.query||row.cookie.name.includes(op.query)||row.cookie.domain.includes(op.query))&&(!op.domain||row.cookie.domain===op.domain)&&(op.session==null||row.session===op.session));
   return {records:items.map(row=>copy(row,op.reveal)),total:items.length,environment_total:records.length,next_cursor:null,complete:true,engine:cookieEngine,can_modify:true,domains:{"example.test":2,"other.test":1}};
  }
  if(op.action==="get"){const row=records.find(row=>row.id===op.id&&row.revision===op.revision);if(!row)throw {code:"ck.changed"};return {record:copy(row,op.reveal)};}
  if(op.action==="delete"){records=records.filter(row=>!op.targets.some((target:any)=>target.id===row.id));return {state:"applied"};}
  if(op.cookie.name==="conflict")throw {code:"ck.changed"};
  if(op.action==="update")records=records.filter(row=>row.id!==op.id);
  const row={id:"saved-"+(++counter),revision:"v"+counter,editable:true,session:!op.cookie.expires,cookie:structuredClone(op.cookie)};
  records.push(row);return {state:"applied",record:copy(row,false)};
 };
 let exportComplete=true;
 (window as any).exportComplete=(value:boolean)=>{exportComplete=value;};
 api.previewCookieExport=async()=>({token:{expires_at:Math.floor(Date.now()/1000)+600,version:"fixture",signature:"fixture"},count:1,complete:exportComplete,shared:0,third_party:0,domains:[{domain:"example.test",count:1}],formats:Object.fromEntries(["json","netscape","header"].map(format=>[format,{allowed:exportComplete&&format==="json",reason:exportComplete?"ce.lossy":"ck.partitionUnknown"}]))}) as any;
 api.finishCookieExport=async()=>{active=true;stage="starting";requested=false;return new Promise((res,rej)=>{complete=res;reject=rej}) as any};
 api.previewCookieImport=async(_id,_origin,_request,input)=>({token:{expires_at:Math.floor(Date.now()/1000)+600,signature:"fixture"},total:3,counts:{ready:1,duplicate:1,invalid:1},rows:[
  {index:1,line:1,format:"json",state:"ready",code:null,superseded_by:null,cookie:{name:"import-fixture",domain:"example.test",path:"/"},effect:"add"},
  {index:2,line:2,format:"json",state:"duplicate",code:null,superseded_by:1,cookie:{name:"duplicate",domain:"example.test",path:"/"},effect:"update"},
  {index:3,line:3,format:"json",state:"invalid",code:"ci.invalid",superseded_by:null,cookie:{},effect:"add"}],ready:[1],capacity_ok:true,engine:"chromium",offset:0,next_offset:null});
 api.applyCookieImport=async()=>{active=true;stage="exchanging";requested=false;return new Promise((res,rej)=>{complete=res;reject=rej}) as any};
 let pending:any=null,pendingWrites=0,pendingFailure=false,pendingHold=false,pendingRead:any=null;
 api.pendingCookies=async()=>pendingHold?new Promise(res=>{pendingRead=res}) as any:{pending:structuredClone(pending)};
 api.previewPendingCookies=async(...args:any[])=>{const plan=await (api.previewCookieImport as any)(...args);return {...plan,rows:plan.rows.map((row:any)=>({...row,effect:"upsert"}))}};
 api.stagePendingCookies=async()=>{pendingWrites++;pending={version:"version-"+pendingWrites,created_at:1700000000,state:"queued",valid:true,total:1,rows:[{index:1,line:1,format:"json",cookie:{name:"pending-fixture",domain:"example.test",path:"/"}}],outcome:null,offset:0,next_offset:null};if(pendingFailure){pendingFailure=false;throw {code:"ck.outcomeUnknown"}}return {pending:structuredClone(pending)}};
 api.cancelPendingCookies=async(_id,_origin,_request,version)=>{
  if(version!==pending?.version)throw {code:"cp.changed"};
  pending.state="cancelled";
  const response={pending:structuredClone(pending)};
  if(manage.holdCancel)await new Promise<void>(resolve=>{manage.finishCancel=resolve;});
  return response;
 };
 manage.newOutcome=()=>{pending={...pending,version:"current-version",state:"needs_review",total:2,
  rows:[{index:4,cookie:{name:"unchanged",domain:"other.test"}},{index:9,cookie:{name:"checked",domain:"example.test"}}],
  outcome:{applied:1,failed:0,not_run:1,results:[{index:9,state:"applied"},{index:4,state:"not_run"}]}};};
 (window as any).pendingWrites=()=>pendingWrites;(window as any).pendingFail=()=>{pendingFailure=true};
 (window as any).pendingHold=()=>{pendingHold=true};(window as any).pendingReadWaiting=()=>!!pendingRead;(window as any).pendingRelease=(late=true)=>{pendingHold=false;const finish=pendingRead;pendingRead=null;finish?.({pending:late?{...pending,rows:[{index:1,cookie:{name:"late-other-workspace",domain:"private.invalid"}}]}:structuredClone(pending)})};
 (window as any).importFinish=()=>{active=false;complete?.({state:"applied",reason:null,applied:1,failed:0,not_run:0,results:[{index:1,state:"applied"}]})};
 api.cookieOperation=async(_id,_request,cancel)=>{if(cancel&&stage==="starting"){requested=true;setTimeout(()=>{active=false;reject?.({code:"ck.cancelled"})},120)}return {active,operation:{stage,can_cancel:stage==="starting",cancel_requested:requested}}};
 let siteDone:any=null,siteInput:any=null;(window as any).siteWrites=0;
 api.planSiteCleanup=async(_id,_origin,_request,input)=>{siteInput=input;active=true;stage="authorizing";return new Promise((res,fail)=>{siteDone=res;site.planError=()=>{active=false;fail({code:"sc.changed"})}}) as any};
 api.applySiteCleanup=async()=>{(window as any).siteWrites++;active=true;stage="exchanging";return new Promise(res=>{siteDone=res}) as any};
 (window as any).sitePlanFinish=(available=true)=>{active=false;siteDone?.({token:{expires_at:Math.floor(Date.now()/1000)+600,version:"fixture",signature:"fixture"},origin:siteInput.origin,cookies:2,shared:0,partitioned:0,local_storage:available?2:null,indexed_db:siteInput.indexed_db?1:null,cache_storage:siteInput.cache_storage?1:null,indexed_db_code:null,cache_storage_code:null,http_cache:siteInput.http_cache?httpReady:null,http_cache_code:null,open_tabs:available?1:null,local_code:available?null:"sc.pageRequired",can_apply:available})};
 (window as any).siteHttpFinish=()=>{active=false;siteDone?.({state:"applied",reason:null,results:[{kind:"http_cache",state:"submitted",before:null,remaining:null}]})};
 (window as any).siteApplyFinish=()=>{active=false;siteDone?.({state:"needs_review",reason:"cancelled",results:[{kind:"cookies",state:"partial",before:2,remaining:1,cleared:1,not_run:1},{kind:"local_storage",state:"not_run",before:2,remaining:null}]})};
 (window as any).fixtureFinish=()=>{active=false;complete?.({count:1,text:'[{"name":"fixture","value":"fixture-text","domain":"example.test"}]'})};
 (window as any).exportCancel=()=>{active=false;complete?.({cancelled:true})};
 const activityResult={expires_in_seconds:120,engine:"chromium",source:"native_retained_history",observed_at_ms:Date.now(),days:30,history_state:"retained_snapshot",tabs_state:"observed",tabs_observed_at_ms:Date.now(),kind:"sites",offset:0,total:1,items:[{key:"activity.example.test",registrable_domain:"example.test",origins:["https://activity.example.test"],retained_visits:101,last_visit_ms:Date.now(),current_tabs:1}],next_offset:null,retained_visits:101,current_tabs:1};
 const activity=window as any;
 activity.activityReleased=[];activity.activityPages=[];activity.activityCancelled=[];
 api.siteActivity=(async(_id,_origin,op:any)=>{
  if(op.action==="close"){activity.activityReleased.push(op.snapshot);return {closed:true};}
  if(op.action==="cancel"){
   activity.activityCancelled.push(op.request_id);
   if(!activity.ignoreCancel)activity.activityError("activity.cancelled");
   return {active:true,cancel_requested:true};
  }
  return new Promise((resolve,reject)=>{
   activity.activityError=(code:string)=>reject({code});
   if(op.action==="read"){
    activity.activityFinish=(busy=false,snapshot="first")=>resolve({...activityResult,snapshot,...busy?{history_state:"busy",retained_visits:null,items:activityResult.items.map(row=>({...row,retained_visits:null}))}:{}});
    return;
   }
   activity.activityPages.push(op);
   activity.activityPage=(seconds=120)=>{
    const {kind,full_url,offset,snapshot,limit}=op,host=activityResult.items[0].key;
    const total=kind==="visits"?activityResult.retained_visits:activityResult.current_tabs;
    const items=Array.from({length:Math.min(limit,total-offset)},(_,i)=>({
     id:String(offset+i),site_key:host,origin:'https://'+host,
     url:'https://'+host+'/path%3F'+(offset+i)+(full_url?'?fixture=visible#fragment':''),
     ...(kind==="visits"?{at_ms:Date.now()-i}:{})
    }));
    resolve({...activityResult,snapshot,kind,offset,expires_in_seconds:seconds,total,items,next_offset:offset+limit<total?offset+limit:null});
   };
  });
 }) as any;
 function App(){const[profile,setProfile]=useState<any>({id:"fixture",origin:"team",name:"团队测试环境",running:false,permissions:["view","launch","export_cookies"]});const[open,setOpen]=useState(true);(window as any).pendingProfile=(local:boolean,running=false,authorized=false)=>setProfile((p:any)=>({...p,origin:local?"local":"team",running,overrides:{},permissions:local?[]:authorized?["view","launch","export_cookies","manage_site_data"]:["view","launch"]}));(window as any).pendingLock=(active:boolean)=>setProfile((p:any)=>({...p,lock:active?{user_id:"other-member"}:null}));site.cleanupProfile=(patch:Partial<typeof profile>)=>setProfile((p:any)=>({...p,...patch}));(window as any).cleanupGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","manage_site_data"]:["view","launch","export_cookies"]}));(window as any).activityGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","read_site_activity"]:["view","launch"]}));(window as any).exportGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","export_cookies","manage_site_data"]:["view","launch"]}));return <><button onClick={()=>setProfile((p:any)=>({...p,permissions:[...p.permissions,"manage_site_data"]}))}>授予测试写权限</button><button onClick={()=>setProfile((p:any)=>({...p,permissions:["view","launch","manage_site_data"]}))}>撤销测试读取权限</button><button onClick={()=>setOpen(true)}>重新打开面板</button>{open&&<Cookies profile={profile} onStart={async()=>{setProfile((p:any)=>({...p,running:true}))}} onClose={()=>setOpen(false)}/>}</>};
 const root=createRoot(document.getElementById("root")!);
 root.render(<App/>);
 manage.mountShell=async()=>{
  const {App:Shell}=await import("./src/App");
  const shell=await api.shell();
  api.shell=async()=>({...shell,mode:"local",agent_ready:true});
  api.projects=api.personas=api.proxies=api.proxyPools=async()=>[];
  const profile={id:"fixture",origin:"local",name:"Scope fixture",tags:[],persona_id:"test",project_id:null,
   project_name:null,languages:null,timezone:null,proxy:null,lock:null,running:true,permissions:[],last_opened_at:null};
  api.profiles=async()=>manage.omitProfile?[]:[profile] as any;
  api.profileGroups=async()=>({revision:1,groups:[],members:manage.omitProfile?[]:[{profile_id:profile.id,group_id:null,rank:0}]});
  root.render(<Shell/>);
 };
 `;
 server=await createServer({root,server:{host:'127.0.0.1',port:0,strictPort:false},logLevel:'error',plugins:[{
  name:'cookie-panel-isolated-fixture',
  resolveId(id){if(id==='/__cookie_panel_fixture.tsx')return virtual;},
  load(id){if(id===virtual)return moduleSource;},
  configureServer(server){server.middlewares.use(async(req,res,next)=>{
   if(req.url!=='/cookie-panel-fixture/')return next();
   const html=await server.transformIndexHtml(req.url,'<!doctype html><html><head><meta charset="utf-8"><link rel="icon" href="data:,"></head><body><div id="root"></div><script type="module" src="/__cookie_panel_fixture.tsx"></script></body></html>');
   res.setHeader('Content-Type','text/html; charset=utf-8');res.end(html);
  });}
 }]});
 await server.listen();
 const address=server.httpServer.address(),base='http://127.0.0.1:'+address.port;
 browser=await chromium.launch({executablePath,headless:true});
 page=await browser.newPage({viewport:{width:900,height:560}});
 page.setDefaultTimeout(10000);
 page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
 page.on('requestfailed',r=>failures.push(r.url()));
 await page.goto(base+'/cookie-panel-fixture/');
 // Resolve the existing language key via its actual selector only if the fixture
 // language differs. This is fixture setup, never evidence of a saved business edit.
 const dialog=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),button=name=>dialog.getByRole('button',{name,exact:true});
 await dialog.waitFor();
 assert.equal(await dialog.getAttribute('aria-labelledby'),'ck-title');
 assert.equal(await button('刷新').isDisabled(),true);
 await button('打开').click();
 await dialog.getByText('3 条 Cookie',{exact:true}).waitFor();
 assert.ok(!(await dialog.innerText()).includes('SECRET_'),'Metadata table never receives or renders Cookie values');
 assert.equal(await button('新增 Cookie').isDisabled(),true,'Write right is explicit');
 const rootRow=dialog.locator('tr[data-cookie-id="root"]');
 await rootRow.getByRole('button',{name:'显示值',exact:true}).click();
 await rootRow.getByText('SECRET_ROOT',{exact:true}).waitFor();
 await rootRow.getByRole('button',{name:'隐藏值',exact:true}).click();
 assert.ok(!(await dialog.innerText()).includes('SECRET_ROOT'));
 await dialog.getByLabel('搜索名称或域名',{exact:true}).fill('other-site');
 await dialog.getByText('1 条 Cookie',{exact:true}).waitFor();
 assert.equal(await dialog.locator('tr[data-cookie-id]').count(),1);
 await dialog.getByLabel('搜索名称或域名',{exact:true}).fill('');
 await dialog.getByText('3 条 Cookie',{exact:true}).waitFor();
 await button('关闭').click();
 await page.getByRole('button',{name:'授予测试写权限',exact:true}).click();
 await page.getByRole('button',{name:'重新打开面板',exact:true}).click();
 await dialog.getByText('3 条 Cookie',{exact:true}).waitFor();
 // Hold the old reply across a real React permission transition, without timers.
 const holdRead=async(action,control)=>{
  await page.evaluate(action=>window.pauseRead(action),action);
  await control.click();await page.waitForFunction(()=>!!window.releaseRead);
 };
 const grantManagement=async()=>{
  await page.evaluate(()=>window.exportGrant(true));
  await dialog.getByText('3 条 Cookie',{exact:true}).waitFor();
  await page.waitForFunction(()=>document.querySelector('.cookieToolbar .primary:enabled'));
 };
 const releaseRead=async(fail=false)=>{
  await page.evaluate(fail=>window.releaseRead(fail),fail);
  await page.waitForFunction(()=>!!document.querySelector('.cookieToolbar input:enabled,.cookieEditor input:enabled'));
 };
 await holdRead('get',rootRow.getByRole('button',{name:'显示值',exact:true}));
 await page.evaluate(()=>window.activityGrant(true));
 await page.locator('.cookieToolbar .primary:disabled').waitFor();
 await releaseRead();
 assert.ok(!(await dialog.innerText()).includes('SECRET_ROOT'),'A late value stays masked after downgrade to metadata');
 assert.equal(await rootRow.getByRole('button',{name:'显示值',exact:true}).isDisabled(),true);
 await grantManagement();
 await holdRead('get',rootRow.getByRole('button',{name:'显示值',exact:true}));
 await page.evaluate(()=>window.activityGrant(true));
 await page.locator('.cookieToolbar .primary:disabled').waitFor();
 await releaseRead(true);
 assert.equal(await dialog.locator('.cookieNotices [role=alert]').count(),0,'An old error must not survive a grant change');
 await grantManagement();
 await holdRead('get',rootRow.getByRole('button',{name:'编辑',exact:true}));
 await page.evaluate(()=>window.exportGrant(false));await rootRow.waitFor({state:'detached'});
 await page.evaluate(()=>window.exportGrant(true));
 await dialog.locator('.cookieNotices .hint').waitFor({state:'detached'});
 await releaseRead();
 assert.equal(await dialog.locator('.cookieEditor').count(),0,'An earlier editor request stays discarded after regrant');
 await rootRow.waitFor();
 await holdRead('list',button('刷新'));
 await page.evaluate(()=>window.exportGrant(false));await rootRow.waitFor({state:'detached'});
 await releaseRead();
 assert.equal(await dialog.locator('tr[data-cookie-id]').count(),0,'Nothing from a revoked list request reappears');
 await grantManagement();
 await rootRow.getByRole('button',{name:'删除',exact:true}).click();
 await page.locator('#ask-title').waitFor();
 await page.evaluate(()=>window.cleanupGrant(false));
 await page.locator('#ask-title').waitFor({state:'detached'});
 assert.equal(await page.evaluate(()=>window.deleteCalls),0,'Loss of write permission cancels the confirmation');
 await grantManagement();
 await rootRow.getByRole('button',{name:'显示值',exact:true}).click();
 await rootRow.getByText('SECRET_ROOT',{exact:true}).waitFor();
 await page.evaluate(()=>window.pendingProfile(false,false,true));
 await button('打开').waitFor();
 assert.equal(await dialog.locator('tr[data-cookie-id]').count(),0,'Closing a team profile clears the previous list and values');
 await grantManagement();
 console.log('COOKIE_MANAGEMENT_PRIVACY_UI: PASS (metadata downgrade, late list/value/editor, regrant, cancelled confirmation, closed team)');
 await button('新增 Cookie').click();
 await dialog.getByLabel('名称',{exact:true}).fill('ui-created');
 await dialog.getByLabel('域名',{exact:true}).fill('example.test');
 await dialog.getByLabel('值',{exact:true}).fill('SECRET_CREATED');
 await button('保存').click();
 await dialog.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
 await dialog.getByText('4 条 Cookie',{exact:true}).waitFor();
 assert.ok(!(await dialog.innerText()).includes('SECRET_CREATED'));
 const added=dialog.getByRole('row').filter({hasText:'ui-created'});
 await added.getByRole('button',{name:'编辑',exact:true}).click();
 assert.equal(await dialog.getByLabel('值',{exact:true}).inputValue(),'SECRET_CREATED');
 await dialog.getByLabel('名称',{exact:true}).fill('conflict');
 await button('保存').click();
 const confirm=page.getByRole('dialog').filter({hasText:'更改这条 Cookie 的身份键？'});
 await confirm.getByRole('button',{name:'保存',exact:true}).click();
 await dialog.getByText('Cookie 已被网页或其他操作修改，或列表已过期；请刷新后再保存。',{exact:true}).waitFor();
 assert.equal(await dialog.getByLabel('名称',{exact:true}).inputValue(),'conflict','Conflict preserves the draft');
 await dialog.getByLabel('名称',{exact:true}).fill('ui-created');
 await dialog.getByLabel('值',{exact:true}).fill('SECRET_EDITED');
 await button('保存').click();
 await dialog.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
 await added.getByRole('button',{name:'编辑',exact:true}).click();
 assert.equal(await dialog.getByLabel('值',{exact:true}).inputValue(),'SECRET_EDITED','Reopening the form reads the saved transport state');
 await button('取消').click();
 await added.getByRole('checkbox').check();
 await button('删除所选（1）').click();
 const deletion=page.getByRole('dialog').filter({hasText:'删除这 1 条 Cookie？'});
 assert.match(await deletion.innerText(),/共享父域 Cookie/);
 await holdRead('list',deletion.getByRole('button',{name:'删除',exact:true}));
 await page.evaluate(()=>window.exportGrant(false));await rootRow.waitFor({state:'detached'});
 await releaseRead();
 assert.equal(await dialog.getByText('已执行并从内核读回确认。',{exact:true}).count(),0,'An old post-delete refresh must not publish a success notice');
 await grantManagement();
 assert.equal(await dialog.locator('tr[data-cookie-id="nested"]').count(),1);
 assert.equal(await dialog.locator('tr[data-cookie-id="other"]').count(),1);
 for(const size of [{width:900,height:560},{width:1280,height:800}]){
  await page.setViewportSize(size);
  for(const theme of ['dark','light']){
   await page.evaluate(value=>{document.documentElement.dataset.theme=value;},theme);
   await page.waitForTimeout(150);
   assert.ok(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
   await button('刷新').focus();
   for(let n=0;n<25;n++){await page.keyboard.press('Tab');assert.ok(await dialog.evaluate(e=>e.contains(document.activeElement)));}
   await page.screenshot({path:resolve('dist-win/environment-cookie-panel-'+theme+'-'+size.width+'.png')});
  }
 }
 await dialog.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 await page.locator('#cookie-import-input').fill('Cookie: discarded=DISCARDED_SECRET');
 await dialog.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'取消',exact:true}).click();
 assert.equal(await page.locator('#cookie-import-input').inputValue(),'Cookie: discarded=DISCARDED_SECRET','Cancel tab change keeps the draft');
 await dialog.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'丢弃草稿',exact:true}).click();
 await dialog.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 assert.equal(await page.locator('#cookie-import-input').inputValue(),'','Confirmed discard removes the input rather than keeping a hidden secret draft');
 await page.locator('#cookie-import-input').fill('[{"name":"fixture","value":"SECRET_RAW_INPUT","domain":"example.test"}]');
 await button('预览导入').click();await dialog.getByText('共识别 3 条记录',{exact:true}).waitFor();
 assert.equal(await button('导入 1 条').isDisabled(),true);
 assert.ok(!(await dialog.locator('.cookieImportTable').innerText()).includes('SECRET_RAW_INPUT'));
 await dialog.getByRole('checkbox',{name:'确认导入所选 1 条，并更新其中匹配的已有记录。',exact:true}).check();
 await button('导入 1 条').click();await dialog.getByText('正在交换 Cookie，等待确定结果…',{exact:true}).waitFor();
 await page.evaluate(()=>window.importFinish());await dialog.getByText('导入已核对',{exact:true}).waitFor();
 await page.evaluate(()=>window.cleanupGrant(false));
 await dialog.locator('#cookie-import-input:disabled').waitFor();
 assert.equal(await dialog.locator('.cookieImport .verdict').count(),0,'Old import results must clear on loss of write permission');
 await page.evaluate(()=>window.exportGrant(true));
 await dialog.locator('#cookie-import-input:enabled').waitFor();
 assert.equal(await dialog.locator('.cookieImport .verdict').count(),0,'Regrant does not restore old results');
 await dialog.getByRole('group',{name:'导入 / 导出',exact:true}).getByRole('button',{name:'导出 Cookie',exact:true}).click();
 await page.evaluate(()=>window.exportComplete(false));await button('预览导出').click();
 assert.equal(await button('高级：显示文件内容').isDisabled(),true,'Unknown full-partition provenance is not presented as a full environment export');
 await page.evaluate(()=>window.exportComplete(true));await button('预览导出').click();
 await dialog.getByRole('checkbox',{name:'确认导出这 1 条含登录数据的记录。',exact:true}).check();
 await button('保存文件…').click();await page.evaluate(()=>window.exportCancel());await dialog.getByText('已取消保存，未写入文件。',{exact:true}).waitFor();
 await dialog.getByRole('checkbox',{name:'确认导出这 1 条含登录数据的记录。',exact:true}).check();
 await button('高级：显示文件内容').click();await button('取消操作').waitFor();await button('取消操作').click();
 await dialog.getByText('已在 Cookie 交换前取消，现有数据未改动。',{exact:true}).waitFor();
 await dialog.getByRole('checkbox',{name:'确认导出这 1 条含登录数据的记录。',exact:true}).check();
 await button('高级：显示文件内容').click();await page.evaluate(()=>window.fixtureFinish());
 assert.ok((await dialog.getByRole('textbox',{name:'导出文件内容',exact:true}).inputValue()).includes('fixture-text'));
 await page.evaluate(()=>window.exportGrant(false));await dialog.getByRole('textbox',{name:'导出文件内容',exact:true}).waitFor({state:'detached'});
 assert.equal(await button('预览导出').isDisabled(),true,'Revocation clears visible export text');
 await page.evaluate(()=>window.exportGrant(true));await button('预览导出').click();
 await dialog.getByRole('checkbox',{name:'确认导出这 1 条含登录数据的记录。',exact:true}).check();
 await button('高级：显示文件内容').click();await page.evaluate(()=>{window.exportGrant(false);window.fixtureFinish();});
 await page.waitForTimeout(50);assert.equal(await dialog.getByRole('textbox',{name:'导出文件内容',exact:true}).count(),0,'Late export results never repopulate a revoked view');
 console.log('COOKIE_EXPORT_UI: PASS (actual component with synthetic transport; explicit preview/consent; cancel; advanced reveal; incomplete scope guards; visible-text and late-result revocation isolation)');
 await button('关闭').click();
 await page.getByRole('button',{name:'撤销测试读取权限',exact:true}).click();await page.getByRole('button',{name:'重新打开面板',exact:true}).click();
 await dialog.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 assert.equal(await page.locator('#cookie-import-input').isDisabled(),true);
 await dialog.getByRole('tab',{name:'访问网站',exact:true}).click();
 assert.equal(await button('读取网站记录').isDisabled(),true,'Cookie export does not silently grant activity');
 await page.evaluate(()=>window.activityGrant(true));await button('读取网站记录').click();
 await dialog.getByText('正在读取浏览器实际保留的记录…',{exact:true}).waitFor();
 await page.evaluate(()=>window.activityFinish());await dialog.getByText('activity.example.test',{exact:true}).waitFor();
 assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true,'Async read restores focus after its initiating button was disabled');
 const activity=dialog.locator('.siteActivity'),addressCell=activity.locator('code').first();
 const visits=activity.getByRole('group',{name:'网站记录视图'}).getByRole('button',{name:'保留访问记录',exact:true});
 const shown='https://activity.example.test/path%3F0?fixture=visible#fragment';
 const masked='https://activity.example.test/path%3F0';
 const finishPage=async(seconds=120)=>{
  await page.evaluate(ttl=>window.activityPage(ttl),seconds);
  await dialog.locator('.siteActivity[aria-busy=false]').waitFor();
 };
 const reveal=async()=>{await button('显示完整地址').click();await finishPage();assert.equal(await addressCell.textContent(),shown)};
 await visits.click();await finishPage();assert.equal(await addressCell.textContent(),masked);
 await reveal();
 const beforeHide=await page.evaluate(()=>window.activityPages.length);
 await button('隐藏完整地址').press('Enter');
 assert.equal(await addressCell.textContent(),masked,'Hide must immediately restore the masked address while the service is unavailable');
 assert.equal(await page.evaluate(()=>window.activityPages.length),beforeHide,'No request is needed to hide addresses');
 assert.ok(await button('显示完整地址').evaluate(el=>el===document.activeElement));
 await reveal();await button('下一页').click();
 assert.equal(await addressCell.textContent(),masked,'Pending navigation clears the revealed address');
 assert.equal(await page.evaluate(()=>window.activityPages.at(-1).full_url),false);
 await page.evaluate(()=>window.activityError('activity.historyUnavailable'));
 await activity.getByRole('alert').waitFor();assert.equal(await addressCell.textContent(),masked);
 await reveal();
 await activity.getByRole('group').getByRole('button',{name:'当前网页',exact:true}).click();
 await finishPage();assert.equal(await addressCell.textContent(),masked,'Switching views requires a fresh reveal');
 const reread=async snapshot=>{
  await activity.getByRole('button',{name:/^(重新读取|读取网站记录)$/}).click();
  await page.evaluate(id=>window.activityFinish(false,id),snapshot);
  await activity.getByText('activity.example.test',{exact:true}).waitFor();
 };
 const released=async snapshot=>assert.equal(await page.evaluate(id=>window.activityReleased.filter(value=>value===id).length,snapshot),1,`Release ${snapshot} exactly once`);
 const expired=activity.getByText('临时结果已到期，或来源／运行环境已变化，请重新读取。',{exact:true});
 await visits.click();await finishPage(1);await reveal();await button('隐藏完整地址').focus();
 await expired.waitFor();
 assert.equal(await addressCell.textContent(),masked,'Expiry masks every address, even after a reveal with a longer TTL');
 assert.ok(await button('显示完整地址').isDisabled());await released('first');
 assert.ok(await button('重新读取').evaluate(el=>el===document.activeElement),'Expiry returns keyboard focus to reread');
 await reread('pending');await visits.click();await finishPage(1);
 await button('显示完整地址').click();await button('关闭').focus();await expired.waitFor();await finishPage();
 assert.ok(await button('关闭').evaluate(el=>el===document.activeElement),'Expiry respects the focus the user moved elsewhere');
 assert.equal(await addressCell.textContent(),masked,'A delayed reveal cannot repopulate expired data');
 await released('pending');
 await reread('last-second');await visits.click();await finishPage();
 await button('显示完整地址').click();await finishPage(0);
 assert.equal(await addressCell.textContent(),masked,'A reveal with no remaining lifetime must stay masked');
 await expired.waitFor();await released('last-second');
 const invalidated=['activity.accessChanged','activity.snapshotExpired','activity.missing','activity.startTeam','ck.accessChanged','ck.accessUnavailable'];
 for(const code of invalidated){
  await reread(code);await visits.click();await finishPage();await reveal();
  await button('下一页').click();await page.evaluate(message=>window.activityError(message),code);
  await activity.getByRole('alert').waitFor();
  assert.equal(await activity.locator('table').count(),0,`Clear the old page on ${code}`);await released(code);
 }
 await reread('revoked');await visits.click();await finishPage();await reveal();
 await page.evaluate(()=>window.activityGrant(false));await button('读取网站记录').waitFor();
 assert.ok(!(await activity.innerText()).includes('activity.example.test'),'Revocation clears the entire projection');
 await released('revoked');
 await page.evaluate(()=>window.activityGrant(true));await button('读取网站记录').click();
 await page.evaluate(()=>{window.ignoreCancel=true;window.lateRead=window.activityFinish;window.activityGrant(false)});
 await page.waitForFunction(()=>window.activityCancelled.length===1);
 await page.evaluate(()=>{window.ignoreCancel=false;window.activityGrant(true)});
 await reread('current');await visits.click();await finishPage();
 await page.evaluate(()=>window.lateRead(true,'abandoned'));await released('abandoned');
 assert.equal(await addressCell.textContent(),masked,'A stale read after regrant cannot replace the new page');
 assert.ok(!(await page.evaluate(()=>window.activityReleased.includes('current'))));
 await button('重新读取').click();await released('current');await button('取消').click();
 await dialog.getByText('已停止读取，浏览器和原数据保持不变。',{exact:true}).waitFor();
 await page.evaluate(()=>{window.ignoreCancel=true});
 await button('读取网站记录').click();await button('取消').press('Enter');
 await page.evaluate(()=>window.activityFinish(false,'cancelled'));await released('cancelled');
 assert.equal(await activity.locator('table').count(),0,'A cancelled read never fills the table, including when the service finishes late');
 assert.equal(await page.evaluate(()=>window.activityCancelled.length),3);
 await button('读取网站记录').click();await page.evaluate(()=>window.activityFinish(true,'busy'));
 await dialog.getByText('浏览器正在占用历史库。当前网页仍单独展示；正常停止环境后可重新读取保留的历史。',{exact:true}).waitFor();
 assert.ok((await dialog.locator('.siteActivitySummary').innerText()).includes('待核对'));
 assert.equal(await dialog.getByRole('group',{name:'网站记录视图'}).getByRole('button',{name:'保留访问记录',exact:true}).isDisabled(),true);
 await dialog.getByRole('tab',{name:'清理站点数据',exact:true}).click();
 await released('busy');
 assert.equal(await page.evaluate(()=>window.activityReleased.length),8+invalidated.length);
 console.log('ACTIVITY_PRIVACY_UI: PASS (synthetic transport; keyboard hide offline, failed paging, view change, active and pending expiry, access loss, stale read after regrant, cancel race, one release per snapshot)');
 assert.equal(await dialog.getByLabel('站点源地址',{exact:true}).isDisabled(),true,'Export rights alone never authorize site cleanup');
 await page.evaluate(()=>window.cleanupGrant(true));await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 assert.equal(await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).isDisabled(),true,'Unknown/old kernels never offer a destructive cache checkbox');
 const localStorageOption=dialog.getByRole('checkbox',{name:/^LocalStorage/});assert.ok(!(await localStorageOption.isChecked()));await localStorageOption.check();
 await button('预览清理范围').click();assert.equal(await button('关闭').isDisabled(),true);
 await page.evaluate(()=>window.sitePlanFinish(false));await dialog.getByText(/站点存储需此来源/).waitFor();assert.equal(await button('清理已确认的数据').isDisabled(),true);
 await dialog.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).check();await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();await dialog.getByText('离线缓存 1 组',{exact:true}).waitFor();await dialog.getByText('Cookie 2 条',{exact:true}).waitFor();assert.equal(await button('清理已确认的数据').isDisabled(),true);
 await dialog.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true}).check();await button('清理已确认的数据').click();await page.evaluate(()=>window.siteApplyFinish());
 await dialog.getByText('清理已停止／结果需核对',{exact:true}).waitFor();await dialog.getByText('未派发 1 条',{exact:true}).waitFor();assert.equal(await page.evaluate(()=>window.siteWrites),1);
 const siteOrigin=dialog.getByLabel('站点源地址',{exact:true}),previewSite=button('预览清理范围'),applySite=button('清理已确认的数据');
 const confirmSite=dialog.getByRole('checkbox',{name:/^确认此范围与不可撤销的删除/});
 const siteIdle=()=>page.locator('.cookieWorkspace[aria-busy=false]').waitFor();
 await button('重新检测当前数据').click();await page.evaluate(()=>{window.cleanupGrant(false);window.sitePlanFinish();});await siteIdle();
 assert.equal(await dialog.getByText('Cookie 2 条',{exact:true}).count(),0,'Late plan and old results are hidden after current rights revoke');assert.equal(await page.evaluate(()=>window.siteWrites),1,'Rechecking data never repeats cleanup');
 await page.evaluate(()=>{window.cleanupGrant(true);window.httpSupport(true)});await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).check();assert.equal(await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).isChecked(),true);
 await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText(/网络缓存没有精确的逐站点数量或读回接口/).waitFor();
 await dialog.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true}).check();await button('清理已确认的数据').click();await page.evaluate(()=>window.siteHttpFinish());
 await dialog.getByText('所选清理请求已完成',{exact:true}).waitFor();await dialog.getByText('清理请求已完成',{exact:true}).waitFor();assert.equal(await dialog.getByText('清理已读回核对完成',{exact:true}).count(),0);
 const cacheResult=dialog.getByRole('cell',{name:'HTTP 网络缓存',exact:true}).locator('..');assert.deepEqual(await cacheResult.locator('td').allTextContents(),['HTTP 网络缓存','清理请求已完成','—','—']);
 assert.equal(await page.evaluate(()=>window.siteWrites),2);
 await page.evaluate(()=>{window.cleanupGrant(true);window.cleanupProfile({overrides:{core_version:"camoufox-159.0-beta.43"}})});await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 const geckoCookies=dialog.getByRole('checkbox',{name:/^Cookie.*默认容器/});assert.ok(await geckoCookies.isEnabled());assert.equal(await geckoCookies.isChecked(),false);assert.ok(await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).isDisabled());assert.equal(await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).isChecked(),false);
 await dialog.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();assert.equal(await dialog.getByText('Cookie 2 条',{exact:true}).count(),0);assert.equal(await page.evaluate(()=>window.siteWrites),2);
 await geckoCookies.focus();await page.keyboard.press('Space');assert.ok(await geckoCookies.isChecked());
 assert.equal(await button('清理已确认的数据').count(),0,'Changing the cookie scope invalidates the previous plan');
 await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('Cookie 2 条',{exact:true}).waitFor();
 assert.ok(await button('清理已确认的数据').isDisabled());assert.equal(await page.evaluate(()=>window.siteWrites),2);
 assert.equal(await dialog.locator('.siteCleanup .cookieImportSummary').getAttribute('aria-label'),['https://shop.example.test/','Cookie 2 条','IndexedDB 1 个数据库'].join(' · '),'Cleanup status exposes the same selected counts to assistive technology');
 const httpOption=dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/});
 const setSite=async patch=>{
  await page.evaluate(p=>window.cleanupProfile(p),patch);
  await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
 };
 const checkFresh=async reason=>{
  assert.equal(await applySite.count(),0,reason+' discards consent');
  assert.equal(await siteOrigin.inputValue(),'',reason+' discards the address');
  assert.equal(await dialog.locator('.siteCleanup fieldset input:checked').count(),1,reason+' resets all opt-in types');
  assert.equal(await dialog.locator('.siteCleanup fieldset input').first().isChecked(),true);
  assert.ok(await previewSite.isDisabled());
 };
 const prepareSite=async()=>{
  await siteOrigin.fill('https://shop.example.test/');await localStorageOption.check();
  await previewSite.click();await page.evaluate(()=>window.sitePlanFinish());await confirmSite.check();
  assert.ok(await applySite.isEnabled());
 };
 await confirmSite.check();await setSite({running:false});
 assert.equal(await applySite.count(),0,'Stopping a team environment discards the checked deletion plan');
 assert.ok(await siteOrigin.isDisabled());assert.ok(await previewSite.isDisabled());
 const reads=await page.evaluate(()=>window.capabilityReads);
 await setSite({overrides:{core_version:'158.0.0.0'}});await checkFresh('Closed team');
 assert.equal(await page.evaluate(()=>window.capabilityReads),reads,'A closed team environment must not start a capability request');
 await dialog.locator('.cookieStart button').click();await siteIdle();await checkFresh('Team restart');
 await prepareSite();await httpOption.check();await dialog.locator('.siteCleanup summary').click();
 await dialog.getByRole('checkbox',{name:/^包含适用的共享父域/}).check();
 await dialog.getByRole('checkbox',{name:/^包含此协议站点/}).check();
 await previewSite.click();await page.evaluate(()=>window.sitePlanFinish());await confirmSite.check();
 await page.evaluate(()=>window.httpSupport(false));await setSite({overrides:{core_version:'157.0.0.0'}});
 await checkFresh('Chromium version change');assert.ok(await httpOption.isDisabled(),'A different version must recheck HTTP support');
 await page.evaluate(()=>{window.holdCapability=true;window.httpSupport(true)});
 await setSite({overrides:{core_version:'158.0.0.0'}});await page.waitForFunction(()=>!!window.releaseCapability);
 await page.evaluate(()=>{window.holdCapability=false;window.httpSupport(false)});
 await setSite({overrides:{core_version:'157.0.0.0'}});await page.evaluate(()=>window.releaseCapability());
 await setSite({});assert.ok(await httpOption.isDisabled(),'Late capability reply from an old version stays hidden');
 await prepareSite();await setSite({permissions:['view','launch']});assert.ok(await siteOrigin.isDisabled());
 const cleanupRights=['view','launch','manage_site_data'];
 await setSite({permissions:cleanupRights});await checkFresh('Regrant without export');
 await siteOrigin.fill('https://shop.example.test/');await previewSite.click();
 await setSite({permissions:['view','launch']});await setSite({permissions:cleanupRights});
 await page.evaluate(()=>window.planError());await siteIdle();
 assert.equal(await dialog.locator('.cookieNotices [role=alert]').count(),0,'Late errors must not appear after cleanup-only regrant');
 await prepareSite();await setSite({id:'other'});await checkFresh('Environment change');
 await prepareSite();await setSite({origin:'local',running:false});await checkFresh('Source change');
 assert.ok(await siteOrigin.isEnabled(),'Closed local environments retain on-demand preview');
 await prepareSite();await setSite({id:'fixture',origin:'team',running:true});await checkFresh('Back to team');
 await siteOrigin.fill('https://shop.example.test/');await previewSite.click();
 await setSite({running:false});await setSite({running:true});await page.evaluate(()=>window.sitePlanFinish());await siteIdle();
 await checkFresh('Late plan after restart');assert.equal(await page.evaluate(()=>window.siteWrites),2);
 await prepareSite();await applySite.click();await setSite({running:false});await setSite({running:true});
 await page.evaluate(()=>window.siteApplyFinish());await siteIdle();await checkFresh('Late receipt after restart');
 assert.equal(await dialog.locator('.siteCleanup .verdict').count(),0);assert.equal(await page.evaluate(()=>window.siteWrites),3,'Only the newly confirmed action was submitted');
 await setSite({permissions:[...cleanupRights,'read_site_activity']});
 await dialog.getByRole('tab',{name:'访问网站',exact:true}).click();await button('读取网站记录').click();
 await page.evaluate(()=>window.activityFinish(false,'cleanup-source'));await button('清理 https://activity.example.test 的数据').click();
 assert.equal(await siteOrigin.inputValue(),'https://activity.example.test');
 await setSite({permissions:cleanupRights});await checkFresh('Activity permission loss');
 await dialog.getByRole('tab',{name:'访问网站',exact:true}).click();await dialog.getByRole('tab',{name:'清理站点数据',exact:true}).click();
 await checkFresh('Reopening cleanup without history access');
 console.log('SITE_CLEANUP_SCOPE_UI: PASS (team stop, restart, scope changes, delayed capabilities, plans, errors and receipts, history prefill, closed local preview)');
 console.log('SITE_CLEANUP_UI: PASS (real components with synthetic transport; manage without export; export-only denial; missing-page recovery; explicit irreversible consent; real partial counts; recheck is read-only; current-right and late-result isolation)');
 console.log('ACTIVITY_UI_FAILURES: PASS (real components with synthetic transport; explicit permission grant/revoke and late-result isolation; loading/cancel; native-history busy uses unknown rather than zero; retained snapshots released)');
 await page.evaluate(()=>{window.pendingHold();window.pendingProfile(true)});
 await dialog.getByRole('tab',{name:'导入 / 导出',exact:true}).click();await button('导入 Cookie').click();
 await page.waitForFunction(()=>window.pendingReadWaiting());
 assert.equal(await button('选择文件').isDisabled(),true,'Reading the saved queue owns the same operation as preview; new imports wait for that read');
 assert.equal(await button('预览导入').isDisabled(),true);
 await page.evaluate(()=>window.pendingRelease(false));
 await page.waitForFunction(()=>!document.querySelector('#cookie-import-input').disabled);
 await button('下次启动时应用').click();
 await page.locator('#cookie-import-input').fill('Cookie: pending-fixture=PRIVATE_PENDING_DRAFT');
 await button('预览导入').click();await dialog.getByText('共识别 3 条记录',{exact:true}).waitFor();
 assert.equal(await button('保存 1 条，待下次启动').isDisabled(),true);
 await dialog.getByRole('checkbox',{name:'确认将所选 1 条保存到下次正常启动时导入，并在当时更新匹配的已有键。',exact:true}).check();
 await button('保存 1 条，待下次启动').click();await dialog.getByText('等待正常启动',{exact:true}).waitFor();
 assert.equal(await page.locator('#cookie-import-input').inputValue(),'');assert.equal(await page.evaluate(()=>window.pendingWrites()),1);
 assert.ok(!(await dialog.innerText()).includes('PRIVATE_PENDING_DRAFT'));
 await button('清除待应用记录').click();
 await page.getByRole('dialog').filter({hasText:'清除此版本的 Cookie 待应用记录？'}).last().getByRole('button',{name:'取消',exact:true}).click();
 await dialog.getByText('等待正常启动',{exact:true}).waitFor();
 await button('清除待应用记录').click();
 await page.getByRole('dialog').filter({hasText:'清除此版本的 Cookie 待应用记录？'}).last().getByRole('button',{name:'清除待应用记录',exact:true}).click();
 await dialog.getByText('已清除待应用记录，不再执行',{exact:true}).waitFor();
 await page.locator('#cookie-import-input').fill('Cookie: pending-fixture=PRIVATE_FAILED_DRAFT');await button('预览导入').click();
 await dialog.getByRole('checkbox',{name:'确认将所选 1 条保存到下次正常启动时导入，并在当时更新匹配的已有键。',exact:true}).check();
 await page.evaluate(()=>window.pendingFail());await button('保存 1 条，待下次启动').click();
 await dialog.getByText('请先刷新核对已保存版本，再决定是否重新提交。本次保存结果尚未确认。',{exact:true}).waitFor();
 assert.equal(await page.evaluate(()=>window.pendingWrites()),2);assert.equal(await button('保存 1 条，待下次启动').isDisabled(),true);
 await page.evaluate(()=>{window.pendingHold();window.pendingProfile(true,true)});
 await page.waitForFunction(()=>window.pendingReadWaiting());
 await page.evaluate(()=>window.pendingProfile(false));await page.evaluate(()=>window.pendingRelease());
 assert.equal(await page.locator('#cookie-import-input').inputValue(),'');
 assert.equal(await dialog.getByText('late-other-workspace',{exact:false}).count(),0);
 assert.equal(await dialog.getByRole('group',{name:'导入时机'}).count(),0);

 await page.evaluate(()=>window.pendingProfile(false,false,true));
 await dialog.getByText('所选内容加密保存，并与有权限的团队成员共享。正常启动仍会核对当前导入权限；撤权或租约变化将停止执行。',{exact:true}).waitFor();
 assert.equal(await button('立即导入').isDisabled(),true,'Closed team imports use the explicit next-start path, not a hidden browser launch');
 await button('清除待应用记录').click();
 await page.locator('#ask-title').waitFor();
 await page.evaluate(()=>window.pendingLock(true));
 await page.locator('#ask-title').waitFor({state:'detached'});
 assert.equal(await dialog.getByText('等待正常启动',{exact:true}).count(),1,'A changed lease invalidates consent without clearing the queue');
 assert.equal(await button('下次启动时应用').isDisabled(),true,'Another member lease never looks like a closed profile');
 await page.evaluate(()=>window.pendingLock(false));
 assert.equal(await button('下次启动时应用').isDisabled(),false);

 await button('清除待应用记录').click();
 await page.getByRole('dialog').filter({hasText:'清除此版本的 Cookie 待应用记录？'}).last().getByRole('button',{name:'清除待应用记录',exact:true}).click();
 await page.locator('#cookie-import-input').fill('Cookie: team_pending=PRIVATE_TEAM_DRAFT');
 await button('预览导入').click();
 await dialog.getByRole('checkbox',{name:'确认将所选 1 条保存到下次正常启动时导入，并在当时更新匹配的已有键。',exact:true}).check();
 await button('保存 1 条，待下次启动').click();await dialog.getByText('等待正常启动',{exact:true}).waitFor();
 assert.equal(await page.evaluate(()=>window.pendingWrites()),3);assert.equal(await page.locator('#cookie-import-input').inputValue(),'');
 await button('清除待应用记录').click();
 await page.locator('#ask-title').waitFor();
 await page.evaluate(()=>window.pendingProfile(false,false,false));
 assert.equal(await dialog.getByRole('group',{name:'导入时机'}).count(),0,'Revoked team import rights hide all mutation controls and saved scope');
 assert.equal(await page.locator('#ask-title').count(),0,'A pending cancellation must not survive revocation');
 await page.evaluate(()=>window.pendingProfile(false,false,true));
 await dialog.getByText('等待正常启动',{exact:true}).waitFor();
 assert.equal(await page.locator('#ask-title').count(),0,'Regrant requires fresh confirmation');
 // Changing delivery affects new imports only. An authorized user can still clear a saved version.
 await page.evaluate(()=>window.pendingProfile(false,true,true));
 await dialog.locator('.chips button:enabled').filter({hasText:'立即导入'}).click();
 await page.evaluate(()=>window.pendingProfile(false,false,true));
 await dialog.locator('.chips button:disabled').filter({hasText:'立即导入'}).waitFor();
 await page.evaluate(()=>{window.holdCancel=true});
 await button('清除待应用记录').click();
 await page.locator('.askScrim').getByRole('button',{name:'清除待应用记录',exact:true}).click();
 await page.waitForFunction(()=>!!window.finishCancel,null,{timeout:3000});
 await page.evaluate(()=>window.pendingProfile(false,false,false));
 await dialog.locator('.cookieScope').waitFor({state:'detached'});
 await page.evaluate(()=>{window.newOutcome();window.pendingProfile(false,false,true)});
 await dialog.getByText('current-version',{exact:true}).waitFor();
 await page.evaluate(()=>window.finishCancel());
 await page.waitForFunction(()=>document.querySelector('.cookieScope .cookieImportHeader button:enabled'));
 await dialog.locator('.cookieScope summary').click();
 assert.match(await dialog.locator('.cookieScope details').innerText(),/4 · unchanged.*未执行[\s\S]*9 · checked.*已从浏览器读回/);
 assert.equal(await dialog.getByText('current-version',{exact:true}).count(),1,'An old cancel reply cannot overwrite a newer version');
 console.log('COOKIE_PENDING_UI: PASS (actual component; explicit next-start consent; secret release; cancel and confirm; uncertain save reconciles metadata without replay; authorized closed team uses the same selection/confirm flow; revoked workspace/late-read isolation)');
 await page.evaluate(()=>{window.pendingProfile(true,true,true);window.nativeCookieEngine()});
 await dialog.getByRole('tab').first().click();
 await button('刷新').click();
 const nativeRow=dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'});
 assert.ok((await nativeRow.innerText()).includes('firefox-container-7'));
 assert.ok((await nativeRow.getByRole('checkbox').getAttribute('aria-label')).includes('firefox-container-7'));
 await nativeRow.getByRole('button',{name:'编辑',exact:true}).click();
 assert.ok((await dialog.locator('.cookieEditor').innerText()).includes('firefox-container-7'));
 await dialog.getByLabel('值',{exact:true}).fill('NATIVE_GECKO_EDIT_SECRET');
 await button('保存').click();await dialog.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
 assert.ok(!(await dialog.innerText()).includes('NATIVE_GECKO_EDIT_SECRET'));
 await dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'}).getByRole('button',{name:'编辑',exact:true}).click();
 assert.equal(await dialog.getByLabel('值',{exact:true}).inputValue(),'NATIVE_GECKO_EDIT_SECRET');
 await button('取消').click();
 await dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'}).getByRole('button',{name:'删除',exact:true}).click();
 const nativeConfirm=page.getByRole('dialog').filter({hasText:'other-site · other.test'}).last();
 assert.ok((await nativeConfirm.innerText()).includes('firefox-container-7'));
 assert.ok(!(await nativeConfirm.innerText()).includes('NATIVE_GECKO_EDIT_SECRET'));
 await nativeConfirm.getByRole('button',{name:'取消',exact:true}).click();
 assert.equal(await dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'}).count(),1);
 console.log('GECKO_COOKIE_COMPONENT: PASS (existing editor preserves native container provenance through masked save and explicit reopen)');
 // A successful profile refresh can remove a row while its detail dialog is open.
 await page.route('**/v1/**',route=>route.abort());
 await page.evaluate(()=>window.mountShell());
 const profile=page.getByRole('checkbox',{name:'Scope fixture',exact:true});
 const profileRow=page.locator('tr[data-row]').filter({has:profile});
 const cookieEntry=profileRow.getByRole('button',{name:'Cookie',exact:true});
 assert.equal(await profile.isChecked(),false);
 assert.ok((await cookieEntry.getAttribute('title')).includes('Scope fixture'));
 await cookieEntry.focus();await page.keyboard.press('Enter');
 await rootRow.waitFor();
 assert.equal(await profile.isChecked(),false,'Row Cookie entry does not select the profile');
 await dialog.getByRole('button',{name:'关闭',exact:true}).click();
 console.log('COOKIE_ROW_ENTRY_UI: PASS (actual App/ProfileTable; unselected exact row; keyboard; no selection side effect)');
 await profile.check();
 await page.getByRole('button',{name:'网站与数据',exact:true}).click();
 await rootRow.waitFor();
 await page.evaluate(()=>{window.omitProfile=true});
 await profile.waitFor({state:'detached'});
 assert.equal(await dialog.count(),0,'A removed profile must close the data dialog');
 await page.evaluate(()=>{window.omitProfile=false});
 await profile.waitFor();
 assert.equal(await dialog.count(),0,'The previous dialog stays closed after the profile returns');
 console.log('COOKIE_PROFILE_REMOVAL_UI: PASS (App list refresh drops the removed profile and does not reopen it)');
 assert.deepEqual(errors,[]);assert.deepEqual(failures,[]);
 console.log('EW05_COOKIE_UI: PASS (real component; metadata masking; on-demand reveal; create/edit/reopen/conflict/delete; peer preservation; search; phases/cancel; draft guard; revoked rights; 2 themes/2 sizes; keyboard; console/page/network errors=0)');
}catch(error){
 if(page){console.log('UI_FAILURE_ERRORS',errors); await page.screenshot({path:resolve('dist-win/environment-cookie-manage-ui-failure.png')});
  console.log('UI_FAILURE_ALERTS',await page.getByRole('alert').allTextContents());}
 throw error;
}finally{
 if(browser)await browser.close();
 if(server)await server.close();
 // The virtual fixture allocates no host source tree; Vite's reusable cache remains.
}
