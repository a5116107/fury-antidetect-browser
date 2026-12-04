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
let browser,server;
const errors=[],failures=[];
try{
 const moduleSource=[
  'import React,{useState} from "react";import{createRoot}from"react-dom/client";',
  'import{Cookies}from"./src/components/Cookies";import{api}from"./src/api";import"./src/styles.css";',
  'localStorage.setItem("fury.language","zh");',
  'let complete:((value:unknown)=>void)|null=null,reject:((value:unknown)=>void)|null=null,active=false,stage="starting",requested=false;',
  'api.exportCookies=async()=>{active=true;stage="starting";requested=false;return new Promise((res,rej)=>{complete=res;reject=rej}) as any};',
  'api.importCookies=async()=>{active=true;stage="exchanging";requested=false;return new Promise((res,rej)=>{complete=res;reject=rej}) as any};',
  'api.cookieOperation=async(_id,_request,cancel)=>{if(cancel&&stage==="starting"){requested=true;setTimeout(()=>{active=false;reject?.({code:"ck.cancelled"})},120)}return {active,operation:{stage,can_cancel:stage==="starting",cancel_requested:requested}}};',
  '(window as any).fixtureFinish=()=>{active=false;complete?.({imported:1,skipped:0,session_only:0,complete:false,scope:"default_partition",cookies:[{name:"fixture",value:"not-a-token",domain:"example.test"}]})};',
  'function App(){const[profile,setProfile]=useState<any>({id:"fixture",origin:"team",name:"团队测试环境",running:false,permissions:["view","launch","export_cookies"]});const[open,setOpen]=useState(true);return <><button onClick={()=>setProfile((p:any)=>({...p,permissions:[...p.permissions,"manage_site_data"]}))}>授予测试写权限</button><button onClick={()=>setProfile((p:any)=>({...p,permissions:["view","launch","manage_site_data"]}))}>撤销测试读取权限</button><button onClick={()=>setOpen(true)}>重新打开面板</button>{open&&<Cookies profile={profile} onStart={async()=>{setProfile((p:any)=>({...p,running:true}))}} onClose={()=>setOpen(false)}/>}</>};',
  'createRoot(document.getElementById("root")!).render(<App/>);',
 ].join('\n');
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
 const page=await browser.newPage({viewport:{width:900,height:560}});
 page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
 page.on('requestfailed',r=>failures.push(r.url()));
 await page.goto(base+'/cookie-panel-fixture/');
 // Resolve the existing language key via its actual selector only if the fixture
 // language differs. This is fixture setup, never evidence of a saved business edit.
 const dialog=page.getByRole('dialog'),button=(name,root=dialog)=>root.getByRole('button',{name,exact:true});
 await dialog.waitFor();
 assert.equal(await dialog.getAttribute('aria-labelledby'),'ck-title','The panel has an accessible name');
 assert.equal(await button('从环境读取').isDisabled(),true,'A closed team environment cannot silently start through raw Cookie IPC');
 await button('打开').click();assert.equal(await button('从环境读取').isEnabled(),true);
 await page.locator('#ck-text').fill('[{"name":"fixture","value":"x","domain":"example.test"}]');
 assert.equal(await button('写入环境').isDisabled(),true,'Import requires the explicit new write right');
 await button('从环境读取').click();await button('取消操作').waitFor();
 assert.match(await dialog.innerText(),/按原连接启动环境/);
 await button('取消操作').click();await dialog.getByText('已在 Cookie 交换前取消，现有数据未改动。',{exact:true}).waitFor();
 assert.equal(await button('从环境读取').isEnabled(),true,'Cancelled operation releases the panel');
 await button('关闭').click();await page.getByRole('button',{name:'授予测试写权限',exact:true}).click();
 await page.getByRole('button',{name:'重新打开面板',exact:true}).click();
 await page.locator('#ck-text').fill('[{"name":"fixture","value":"x","domain":"example.test"}]');
 assert.equal(await button('写入环境').isEnabled(),true);
 await button('写入环境').click();await dialog.getByText('正在交换 Cookie，等待确定结果…',{exact:true}).waitFor();
 assert.equal(await button('取消操作').count(),0,'Dispatched protocol writes cannot be presented as reversible cancellation');
 await page.evaluate(()=>window.fixtureFinish());
 await dialog.getByText(/已写入/).waitFor();
 await button('从环境读取').click();
 await button('取消操作').waitFor();
 await page.evaluate(()=>window.fixtureFinish());
 await dialog.getByText(/本次只读取默认用户上下文，非完整环境导出/).waitFor();
 for(const size of [{width:900,height:560},{width:1280,height:800}]){
  await page.setViewportSize(size);
  for(const theme of ['dark','light']){
   await page.evaluate(value=>{document.documentElement.dataset.theme=value;},theme);
   // Existing controls transition their backgrounds for 90 ms on theme change.
   // Capture the settled theme, not an intermediate dark/light blend.
   await page.waitForTimeout(150);
   assert.ok(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
   const close=button('关闭');await close.focus();await page.keyboard.press('Shift+Tab');
   assert.ok(await page.evaluate(()=>document.activeElement!==document.body));
   await page.screenshot({path:resolve('dist-win/environment-cookie-panel-'+theme+'-'+size.width+'.png')});
  }
 }
 await button('关闭').click();
 await page.getByRole('button',{name:'撤销测试读取权限',exact:true}).click();
 await page.getByRole('button',{name:'重新打开面板',exact:true}).click();
 await page.locator('#ck-text').fill('[{"name":"fixture","value":"x","domain":"example.test"}]');
 assert.equal(await button('从环境读取').isDisabled(),true,'Revoked export authority disables reading');
 assert.equal(await button('写入环境').isDisabled(),true,'Write authority never grants implicit value/CDP access');
 assert.deepEqual(errors,[]);assert.deepEqual(failures,[]);
 console.log('EW04_COOKIE_UI: PASS (real component; explicit team start; import right; observed phases/cancel; no fake mid-write rollback; retry; 2 themes/2 sizes; keyboard; console/page/network errors=0)');
}finally{
 if(browser)await browser.close();
 if(server)await server.close();
 // The virtual fixture allocates no host source tree; Vite's reusable cache remains.
}
