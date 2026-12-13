// SPDX-License-Identifier: AGPL-3.0-or-later
// Real React Cookie panel, synthetic transport. Native/engine flows are tested separately.
import assert from 'node:assert/strict';
import {createRequire} from 'node:module';
import {existsSync,readdirSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const root=resolve('desktop'),virtual=join(root,'__cookie_panel_fixture.tsx').replaceAll('\\','/');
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
 api.siteCleanupCapabilities=async()=>({http_cache:httpReady,http_cache_code:httpReady?null:"sc.httpUnsupported"});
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
 api.manageCookies=async(_id,_origin,_request,op:any)=>{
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
 api.cancelPendingCookies=async(_id,_origin,_request,version)=>{if(version!==pending?.version)throw {code:"cp.changed"};pending.state="cancelled";return {pending:structuredClone(pending)}};
 (window as any).pendingWrites=()=>pendingWrites;(window as any).pendingFail=()=>{pendingFailure=true};
 (window as any).pendingHold=()=>{pendingHold=true};(window as any).pendingReadWaiting=()=>!!pendingRead;(window as any).pendingRelease=()=>{pendingHold=false;pendingRead?.({pending:{...pending,rows:[{index:1,cookie:{name:"late-other-workspace",domain:"private.invalid"}}]}})};
 (window as any).importFinish=()=>{active=false;complete?.({state:"applied",reason:null,applied:1,failed:0,not_run:0,results:[{index:1,state:"applied"}]})};
 api.cookieOperation=async(_id,_request,cancel)=>{if(cancel&&stage==="starting"){requested=true;setTimeout(()=>{active=false;reject?.({code:"ck.cancelled"})},120)}return {active,operation:{stage,can_cancel:stage==="starting",cancel_requested:requested}}};
 let siteDone:any=null,siteInput:any=null;(window as any).siteWrites=0;
 api.planSiteCleanup=async(_id,_origin,_request,input)=>{siteInput=input;active=true;stage="authorizing";return new Promise(res=>{siteDone=res}) as any};
 api.applySiteCleanup=async()=>{(window as any).siteWrites++;active=true;stage="exchanging";return new Promise(res=>{siteDone=res}) as any};
 (window as any).sitePlanFinish=(available=true)=>{active=false;siteDone?.({token:{expires_at:Math.floor(Date.now()/1000)+600,version:"fixture",signature:"fixture"},origin:siteInput.origin,cookies:2,shared:0,partitioned:0,local_storage:available?2:null,indexed_db:siteInput.indexed_db?1:null,cache_storage:siteInput.cache_storage?1:null,indexed_db_code:null,cache_storage_code:null,http_cache:siteInput.http_cache?httpReady:null,http_cache_code:null,open_tabs:available?1:null,local_code:available?null:"sc.pageRequired",can_apply:available})};
 (window as any).siteHttpFinish=()=>{active=false;siteDone?.({state:"applied",reason:null,results:[{kind:"http_cache",state:"submitted",before:null,remaining:null}]})};
 (window as any).siteApplyFinish=()=>{active=false;siteDone?.({state:"needs_review",reason:"cancelled",results:[{kind:"cookies",state:"partial",before:2,remaining:1,cleared:1,not_run:1},{kind:"local_storage",state:"not_run",before:2,remaining:null}]})};
 (window as any).fixtureFinish=()=>{active=false;complete?.({count:1,text:'[{"name":"fixture","value":"fixture-text","domain":"example.test"}]'})};
 (window as any).exportCancel=()=>{active=false;complete?.({cancelled:true})};
 let activityDone:any=null,activityReject:any=null;
 const activityResult={snapshot:"activity-fixture",expires_in_seconds:120,engine:"chromium",source:"native_retained_history",observed_at_ms:Date.now(),days:30,history_state:"retained_snapshot",tabs_state:"not_running",tabs_observed_at_ms:null,kind:"sites",offset:0,total:1,items:[{key:"activity.example.test",registrable_domain:"example.test",origins:["https://activity.example.test"],retained_visits:2,last_visit_ms:Date.now(),current_tabs:0}],next_offset:null,retained_visits:2,current_tabs:0};
 (window as any).activityReleased=0;
 api.siteActivity=(async(_id,_origin,op:any)=>{
  if(op.action==="close"){(window as any).activityReleased++;return {closed:true};}
  if(op.action==="cancel"){activityReject?.({code:"activity.cancelled"});return {active:true,cancel_requested:true};}
  return new Promise((res,rej)=>{activityDone=res;activityReject=rej;});
 }) as any;
 (window as any).activityFinish=(busy=false)=>activityDone?.({...activityResult,...busy?{history_state:"busy",retained_visits:null,items:activityResult.items.map(row=>({...row,retained_visits:null}))}:{}});
 function App(){const[profile,setProfile]=useState<any>({id:"fixture",origin:"team",name:"团队测试环境",running:false,permissions:["view","launch","export_cookies"]});const[open,setOpen]=useState(true);(window as any).pendingProfile=(local:boolean,running=false,authorized=false)=>setProfile((p:any)=>({...p,origin:local?"local":"team",running,overrides:{},permissions:local?[]:authorized?["view","launch","export_cookies","manage_site_data"]:["view","launch"]}));(window as any).pendingLock=(active:boolean)=>setProfile((p:any)=>({...p,lock:active?{user_id:"other-member"}:null}));(window as any).cleanupEngine=(gecko:boolean)=>setProfile((p:any)=>({...p,overrides:gecko?{core_version:"camoufox-159.0-beta.43"}:{}}));(window as any).cleanupGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","manage_site_data"]:["view","launch","export_cookies"]}));(window as any).activityGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","read_site_activity"]:["view","launch"]}));(window as any).exportGrant=(grant:boolean)=>setProfile((p:any)=>({...p,running:true,permissions:grant?["view","launch","export_cookies","manage_site_data"]:["view","launch"]}));return <><button onClick={()=>setProfile((p:any)=>({...p,permissions:[...p.permissions,"manage_site_data"]}))}>授予测试写权限</button><button onClick={()=>setProfile((p:any)=>({...p,permissions:["view","launch","manage_site_data"]}))}>撤销测试读取权限</button><button onClick={()=>setOpen(true)}>重新打开面板</button>{open&&<Cookies profile={profile} onStart={async()=>{setProfile((p:any)=>({...p,running:true}))}} onClose={()=>setOpen(false)}/>}</>};
 createRoot(document.getElementById("root")!).render(<App/>);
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
 await deletion.getByRole('button',{name:'删除',exact:true}).click();
 await dialog.getByText('3 条 Cookie',{exact:true}).waitFor();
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
 await page.evaluate(()=>window.activityGrant(false));await page.waitForTimeout(30);
 assert.equal(await dialog.getByText('activity.example.test',{exact:true}).count(),0,'Known revoked rights immediately hide retained projection');
 await page.evaluate(()=>window.activityGrant(true));await button('读取网站记录').click();
 await page.evaluate(()=>{window.activityGrant(false);window.activityFinish();});await page.waitForTimeout(40);
 assert.equal(await dialog.getByText('activity.example.test',{exact:true}).count(),0,'Late result after revoke stays hidden');
 await page.evaluate(()=>window.activityGrant(true));await button('读取网站记录').click();await button('取消').click();
 await dialog.getByText('已停止读取，浏览器和原数据保持不变。',{exact:true}).waitFor();
 await button('读取网站记录').click();await page.evaluate(()=>window.activityFinish(true));
 await dialog.getByText('浏览器正在占用历史库。当前网页仍单独展示；正常停止环境后可重新读取保留的历史。',{exact:true}).waitFor();
 assert.ok((await dialog.locator('.siteActivitySummary').innerText()).includes('待核对'));
 assert.equal(await dialog.getByRole('group',{name:'网站记录视图'}).getByRole('button',{name:'保留访问记录',exact:true}).isDisabled(),true);
 await dialog.getByRole('tab',{name:'清理站点数据',exact:true}).click();
 assert.equal(await dialog.getByLabel('站点源地址',{exact:true}).isDisabled(),true,'Export rights alone never authorize site cleanup');
 await page.evaluate(()=>window.cleanupGrant(true));await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 assert.equal(await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).isDisabled(),true,'Unknown/old kernels never offer a destructive cache checkbox');
 const localStorageOption=dialog.getByRole('checkbox',{name:/^LocalStorage/});assert.ok(!(await localStorageOption.isChecked()));await localStorageOption.check();
 await button('预览清理范围').click();assert.equal(await button('关闭').isDisabled(),true);
 await page.evaluate(()=>window.sitePlanFinish(false));await dialog.getByText(/站点存储需此来源/).waitFor();assert.equal(await button('清理已确认的数据').isDisabled(),true);
 await dialog.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).check();await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();await dialog.getByText('离线缓存 1 组',{exact:true}).waitFor();await dialog.getByText('Cookie 2 条',{exact:true}).waitFor();assert.equal(await button('清理已确认的数据').isDisabled(),true);
 await dialog.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true}).check();await button('清理已确认的数据').click();await page.evaluate(()=>window.siteApplyFinish());
 await dialog.getByText('清理已停止／结果需核对',{exact:true}).waitFor();await dialog.getByText('未派发 1 条',{exact:true}).waitFor();assert.equal(await page.evaluate(()=>window.siteWrites),1);
 await button('重新检测当前数据').click();await page.evaluate(()=>{window.cleanupGrant(false);window.sitePlanFinish();});await page.waitForTimeout(60);assert.equal(await dialog.getByText('Cookie 2 条',{exact:true}).count(),0,'Late plan and old results are hidden after current rights revoke');assert.equal(await page.evaluate(()=>window.siteWrites),1,'Rechecking data never repeats cleanup');
 await page.evaluate(()=>{window.cleanupGrant(true);window.httpSupport(true)});await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).check();assert.equal(await dialog.getByRole('checkbox',{name:/^HTTP 网络缓存/}).isChecked(),true);
 await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText(/网络缓存没有精确的逐站点数量或读回接口/).waitFor();
 await dialog.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true}).check();await button('清理已确认的数据').click();await page.evaluate(()=>window.siteHttpFinish());
 await dialog.getByText('所选清理请求已完成',{exact:true}).waitFor();await dialog.getByText('清理请求已完成',{exact:true}).waitFor();assert.equal(await dialog.getByText('清理已读回核对完成',{exact:true}).count(),0);
 const cacheResult=dialog.getByRole('cell',{name:'HTTP 网络缓存',exact:true}).locator('..');assert.deepEqual(await cacheResult.locator('td').allTextContents(),['HTTP 网络缓存','清理请求已完成','—','—']);
 assert.equal(await page.evaluate(()=>window.siteWrites),2);
 await page.evaluate(()=>{window.cleanupGrant(true);window.cleanupEngine(true)});await dialog.getByLabel('站点源地址',{exact:true}).fill('https://shop.example.test/');
 const geckoCookies=dialog.getByRole('checkbox',{name:/^Cookie.*默认容器/});assert.ok(await geckoCookies.isEnabled());assert.equal(await geckoCookies.isChecked(),false);assert.ok(await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).isDisabled());assert.equal(await dialog.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).isChecked(),false);
 await dialog.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();assert.equal(await dialog.getByText('Cookie 2 条',{exact:true}).count(),0);assert.equal(await page.evaluate(()=>window.siteWrites),2);
 await geckoCookies.focus();await page.keyboard.press('Space');assert.ok(await geckoCookies.isChecked());
 assert.equal(await button('清理已确认的数据').count(),0,'Changing the cookie scope invalidates the previous plan');
 await button('预览清理范围').click();await page.evaluate(()=>window.sitePlanFinish());await dialog.getByText('Cookie 2 条',{exact:true}).waitFor();
 assert.ok(await button('清理已确认的数据').isDisabled());assert.equal(await page.evaluate(()=>window.siteWrites),2);
 console.log('SITE_CLEANUP_UI: PASS (real components with synthetic transport; manage without export; export-only denial; missing-page recovery; explicit irreversible consent; real partial counts; recheck is read-only; current-right and late-result isolation)');
 console.log('ACTIVITY_UI_FAILURES: PASS (real components with synthetic transport; explicit permission grant/revoke and late-result isolation; loading/cancel; native-history busy uses unknown rather than zero; retained snapshots released)');
 await page.evaluate(()=>window.pendingProfile(true));
 await dialog.getByRole('tab',{name:'导入 / 导出',exact:true}).click();await button('导入 Cookie').click();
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
 await page.evaluate(()=>window.pendingLock(true));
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
 await page.evaluate(()=>window.pendingProfile(false,false,false));
 assert.equal(await dialog.getByRole('group',{name:'导入时机'}).count(),0,'Revoked team import rights hide all mutation controls and saved scope');
 console.log('COOKIE_PENDING_UI: PASS (actual component; explicit next-start consent; secret release; cancel and confirm; uncertain save reconciles metadata without replay; authorized closed team uses the same selection/confirm flow; revoked workspace/late-read isolation)');
 await page.evaluate(()=>{window.pendingProfile(true,true,true);window.nativeCookieEngine()});
 await dialog.getByRole('tab').first().click();
 await button('刷新').click();
 const nativeRow=dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'});
 await nativeRow.getByRole('button',{name:'编辑',exact:true}).click();
 await dialog.getByLabel('值',{exact:true}).fill('NATIVE_GECKO_EDIT_SECRET');
 await button('保存').click();await dialog.getByText('已执行并从内核读回确认。',{exact:true}).waitFor();
 assert.ok(!(await dialog.innerText()).includes('NATIVE_GECKO_EDIT_SECRET'));
 await dialog.locator('tr[data-cookie-id]').filter({hasText:'other-site'}).getByRole('button',{name:'编辑',exact:true}).click();
 assert.equal(await dialog.getByLabel('值',{exact:true}).inputValue(),'NATIVE_GECKO_EDIT_SECRET');
 await button('取消').click();
 console.log('GECKO_COOKIE_COMPONENT: PASS (existing editor preserves native container provenance through masked save and explicit reopen)');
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
