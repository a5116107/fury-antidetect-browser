// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual packaged manager controls and independent running-browser readback.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width]=process.argv.slice(2),manager=await chromium.connectOverCDP(endpoint),page=manager.contexts()[0].pages()[0];
const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
const button=name=>page.getByRole('button',{name,exact:true});
const errors=[];page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
const gecko=process.env.FURY_SITE_DATA_ENGINE==='gecko';
function geckoPage(origin){return {async evaluate(fn,arg){
 const ws=new WebSocket(process.env.FURY_SITE_DATA_WS);let id=0;
 await new Promise((ok,no)=>{ws.onopen=ok;ws.onerror=()=>no(new Error('Gecko fixture connection'));});
 const call=(method,params={})=>new Promise((ok,no)=>{const own=++id;const timer=setTimeout(()=>{ws.removeEventListener('message',receive);no(new Error('Gecko fixture command timeout'));},15000);const receive=e=>{const v=JSON.parse(e.data);if(v.id!==own)return;clearTimeout(timer);ws.removeEventListener('message',receive);if(v.type==='error')no(new Error('Gecko fixture protocol '+v.error));else ok(v.result)};ws.addEventListener('message',receive);ws.send(JSON.stringify({id:own,method,params}));});
 try{await call('session.new',{capabilities:{}});const roots=(await call('browsingContext.getTree')).contexts;const context=roots.find(c=>c.userContext==='default'&&c.url.startsWith(origin+'/'))?.context;assert.ok(context,'Original Gecko fixture page retained');const r=await call('script.evaluate',{expression:`(async()=>JSON.stringify((await (${fn.toString()})(${JSON.stringify(arg)??'undefined'}))??null))()`,target:{context},awaitPromise:true,resultOwnership:'none'});assert.equal(r.type,'success');return JSON.parse(r.result.value)}finally{try{await call('session.end')}finally{ws.close()}}
 }};}
let core;
try{
 await page.waitForLoadState('domcontentloaded');const entry=readFileSync(resolve('desktop/dist/index.html'),'utf8').match(/src="\/assets\/([^"]+)"/)[1];assert.ok((await page.locator('script[type=module]').getAttribute('src')).endsWith('/assets/'+entry));
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 if(!gecko)core=await chromium.connectOverCDP(process.env.FURY_SITE_DATA_WS);
 const context=core?.contexts()[0],target=gecko?geckoPage(process.env.FURY_SITE_DATA_ORIGIN):context.pages().find(p=>p.url().startsWith(process.env.FURY_SITE_DATA_ORIGIN+'/')),peer=gecko?geckoPage(process.env.FURY_SITE_DATA_PEER):context.pages().find(p=>p.url().startsWith(process.env.FURY_SITE_DATA_PEER+'/'));
 assert.ok(target&&peer);await target.evaluate(()=>localStorage.setItem('native-cleanup','TARGET_NATIVE_SECRET'));await peer.evaluate(()=>localStorage.setItem('native-keep','PEER_NATIVE_SECRET'));
 const seedOffline=async(p,value)=>p.evaluate(async value=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('native_offline',1);r.onupgradeneeded=()=>r.result.createObjectStore('items');r.onerror=()=>no(r.error);r.onsuccess=()=>ok(r.result)});try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite');t.objectStore('items').put(value,'key');t.oncomplete=ok;t.onerror=no})}finally{db.close()}await(await caches.open('native_offline')).put('/native-offline',new Response(value));},value);
 const readOffline=async p=>p.evaluate(async()=>({databases:(await indexedDB.databases()).length,cache:await ((await caches.match('/native-offline',{cacheName:'native_offline'}))?.text()??Promise.resolve(null))}));
 await seedOffline(target,'TARGET_OFFLINE_SECRET');await seedOffline(peer,'PEER_OFFLINE_SECRET');const retainedOffline=await readOffline(peer);
 const expires=Math.floor(Date.now()/1000)+3600;await invoke('import_cookies',{id,origin:'local',cookies:[{name:'native_cleanup',value:'COOKIE_NATIVE_SECRET',domain:new URL(process.env.FURY_SITE_DATA_ORIGIN).hostname,path:'/',expires},{name:'native_peer',value:'COOKIE_PEER_SECRET',domain:new URL(process.env.FURY_SITE_DATA_PEER).hostname,path:'/',expires}]});
 const profile=(await invoke('profiles')).find(p=>p.id===id);await page.locator('#profile-search').fill(profile.name);const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});if(!(await row.getByRole('checkbox').isChecked()))await row.getByRole('checkbox').check();
 await button('网站与数据').click();const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});await modal.getByRole('tab',{name:'清理站点数据',exact:true}).click();
 await modal.getByLabel('站点源地址',{exact:true}).fill(process.env.FURY_SITE_DATA_ORIGIN);
 const storageOption=modal.getByRole('checkbox',{name:/^LocalStorage/});
 assert.equal(await storageOption.isChecked(),false);
 assert.equal(await modal.getByRole('checkbox',{name:/^IndexedDB 数据库/}).isChecked(),false);
 await storageOption.check();
 await modal.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();if(!gecko)await modal.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).check();else{const option=modal.getByRole('checkbox',{name:/^Cookie.*默认容器/});assert.ok(await option.isEnabled());assert.ok(!(await option.isChecked()));await option.check();assert.ok(await modal.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).isDisabled());}
 const preview=async()=>{await modal.getByRole('button',{name:/^(预览清理范围|重新检测当前数据)$/}).click();await modal.getByText('LocalStorage 1 项',{exact:true}).waitFor();if(gecko)await modal.getByText('Cookie 1 条',{exact:true}).waitFor();await modal.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();if(!gecko)await modal.getByText('离线缓存 1 组',{exact:true}).waitFor();await mButton('预览清理范围').click({trial:true});};
 await preview();assert.equal(await mButton('清理已确认的数据').isDisabled(),true);assert.ok(!(await modal.innerText()).includes('NATIVE_SECRET'));
 await target.evaluate(()=>localStorage.setItem('native-cleanup','CONCURRENT_NATIVE_SECRET'));
 const consent=modal.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true});await consent.check();await mButton('清理已确认的数据').click();await modal.getByRole('alert').filter({hasText:'操作者、环境、网页或站点数据已变化'}).waitFor();assert.equal(await target.evaluate(()=>localStorage.getItem('native-cleanup')),'CONCURRENT_NATIVE_SECRET');
 await preview();await consent.check();await mButton('清理已确认的数据').click();await modal.getByText('已从浏览器读回核对清理结果',{exact:true}).waitFor();assert.equal(await target.evaluate(()=>localStorage.length),0);assert.equal(await peer.evaluate(()=>localStorage.getItem('native-keep')),'PEER_NATIVE_SECRET');
 assert.deepEqual(await readOffline(target),{databases:0,cache:gecko?'TARGET_OFFLINE_SECRET':null});assert.deepEqual(await readOffline(peer),retainedOffline);
 await page.screenshot({path:resolve(`dist-win/site-storage-native-result-${width}.png`)});
 const cookies=(await invoke('export_cookies',{id,origin:'local'})).cookies;assert.equal(cookies.some(c=>c.name==='native_cleanup'),false);assert.equal(cookies.find(c=>c.name==='native_peer')?.value,'COOKIE_PEER_SECRET');assert.ok((await target.evaluate(()=>location.href)).startsWith(process.env.FURY_SITE_DATA_ORIGIN+'/'));assert.ok((await peer.evaluate(()=>location.href)).startsWith(process.env.FURY_SITE_DATA_PEER+'/'));
 await mButton('重新检测当前数据').click();await modal.getByText('LocalStorage 0 项',{exact:true}).waitFor();await mButton('预览清理范围').click({trial:true});await mButton('预览清理范围').focus();await page.keyboard.press('Tab');assert.ok(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')));assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
 await storageOption.uncheck();
 await modal.getByRole('checkbox',{name:/^IndexedDB 数据库/}).uncheck();
 if(!gecko)await modal.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).uncheck();
 await target.evaluate(()=>{localStorage.setItem('draft','preserve');document.cookie='draft_scope=marker; Path=/'});
 await mButton('预览清理范围').click();await modal.getByText('Cookie 1 条',{exact:true}).waitFor();
 await consent.check();await mButton('清理已确认的数据').click();
 await modal.getByText('已从浏览器读回核对清理结果',{exact:true}).waitFor();
 assert.deepEqual(await target.evaluate(()=>[localStorage.getItem('draft'),document.cookie.includes('draft_scope=')]),['preserve',false]);
 await target.evaluate(()=>localStorage.removeItem('draft'));
 console.log(`SITE_COOKIE_ONLY_${gecko?'GECKO':'CHROMIUM'}_${width}: PASS (checked Cookie only, draft retained)`);
 await page.screenshot({path:resolve(`dist-win/site-data-native-dark-${width}.png`)});await mButton('关闭').click();await button('设置').click();await button('浅色').click();await button('完成').click();await button('网站与数据').click();await modal.getByRole('tab',{name:'清理站点数据',exact:true}).click();assert.equal(await modal.getByLabel('站点源地址',{exact:true}).inputValue(),'');await page.screenshot({path:resolve(`dist-win/site-data-native-light-${width}.png`)});await mButton('关闭').click();assert.deepEqual(errors,[]);
 if(process.env.FURY_SITE_HTTP_FIXTURE==='1'){
   await button('网站与数据').click();await modal.getByRole('tab',{name:'清理站点数据',exact:true}).click();
   const option=modal.getByRole('checkbox',{name:/^HTTP 网络缓存/});
   await modal.getByText('正在核对精准网络缓存能力…',{exact:true}).waitFor({state:'hidden'});
   const supported=process.env.FURY_SITE_HTTP_EXPECTED==='1';
   assert.equal(await option.isDisabled(),!supported);assert.equal(await option.isChecked(),false,'Network cache is never selected by default');
   if(!supported){await modal.getByText(/此内核尚未提供已验证的第一方 HTTP 缓存清理能力/).waitFor();assert.equal(await modal.getByRole('checkbox',{name:/^LocalStorage/}).isEnabled(),true);}
   else{
     await modal.getByLabel('站点源地址',{exact:true}).fill(process.env.FURY_SITE_DATA_ORIGIN);
     for(const name of [/^Cookie/,/^LocalStorage/,/^IndexedDB 数据库/,/^离线缓存（CacheStorage）/])await modal.getByRole('checkbox',{name}).uncheck();
     await option.check();
     const stats=async()=>target.evaluate(()=>fetch('/http-cache-status').then(r=>r.json()));
     const warm=async()=>{await target.evaluate(()=>fetch('/http-cache-fixture').then(r=>r.text()));await peer.evaluate(()=>fetch('/http-cache-fixture').then(r=>r.text()));};
     await warm();const before=await stats();await warm();assert.deepEqual(await stats(),before,'Native UI fixture is actually cached before cleanup');
     await mButton('预览清理范围').click();await modal.getByText(/网络缓存没有精确的逐站点数量或读回接口/).waitFor();
     await modal.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true}).check();await mButton('清理已确认的数据').click();
     await modal.getByText('所选清理请求已完成',{exact:true}).waitFor();await modal.getByRole('cell',{name:'清理请求已完成',exact:true}).waitFor();
     const row=modal.getByRole('cell',{name:'HTTP 网络缓存',exact:true}).locator('..');assert.deepEqual(await row.locator('td').allTextContents(),['HTTP 网络缓存','清理请求已完成','—','—']);
     await warm();const after=await stats(),host=new URL(process.env.FURY_SITE_DATA_ORIGIN).host;assert.equal(after[host],before[host]+1);for(const key of Object.keys(before).filter(k=>k!==host))assert.equal(after[key],before[key]);
     await mButton('重新检测当前数据').click();await modal.getByText(/网络缓存没有精确的逐站点数量或读回接口/).waitFor();assert.deepEqual(await stats(),after,'Recheck never repeats cache deletion');
   }
   await option.scrollIntoViewIfNeeded();await page.screenshot({path:resolve(`dist-win/site-http-cache-native-${width}.png`)});await mButton('关闭').click();
   console.log(`SITE_HTTP_CACHE_NATIVE_${width}: PASS (actual native capability state; optional exact network cache; ${supported?'explicit preview/consent; real target-refetch and peer retention; no invented count or readback':'old kernel disabled with explanation; other storage still available'}; current packaged UI)`);
 }
 console.log(`SITE_CLEANUP_NATIVE_${gecko?'GECKO_':''}${width}: PASS (actual packaged controls; signed changed-plan rejection before writes; explicit irreversible consent; ${gecko?'Cookie/LocalStorage/IndexedDB clear; CacheStorage disabled and retained':'Cookie/LocalStorage/IndexedDB/CacheStorage clear'}; peer data and original pages retained; independent readback; recheck no repeated write; themes/keyboard/compact/no overflow)`);
}catch(error){console.log('SITE_CLEANUP_NATIVE_ALERTS',await page.getByRole('alert').allTextContents());await page.screenshot({path:resolve('dist-win/site-data-native-failed.png')}).catch(()=>{});throw error}finally{if(core)await core.close();await manager.close()}
