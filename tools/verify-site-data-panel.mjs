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
let core;
try{
 await page.waitForLoadState('domcontentloaded');const entry=readFileSync(resolve('desktop/dist/index.html'),'utf8').match(/src="\/assets\/([^"]+)"/)[1];assert.ok((await page.locator('script[type=module]').getAttribute('src')).endsWith('/assets/'+entry));
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 core=await chromium.connectOverCDP(process.env.FURY_SITE_DATA_WS);const context=core.contexts()[0],target=context.pages().find(p=>p.url().startsWith(process.env.FURY_SITE_DATA_ORIGIN+'/')),peer=context.pages().find(p=>p.url().startsWith(process.env.FURY_SITE_DATA_PEER+'/'));
 assert.ok(target&&peer);await target.evaluate(()=>localStorage.setItem('native-cleanup','TARGET_NATIVE_SECRET'));await peer.evaluate(()=>localStorage.setItem('native-keep','PEER_NATIVE_SECRET'));
 const seedOffline=async(p,value)=>p.evaluate(async value=>{const db=await new Promise((ok,no)=>{const r=indexedDB.open('native_offline',1);r.onupgradeneeded=()=>r.result.createObjectStore('items');r.onerror=()=>no(r.error);r.onsuccess=()=>ok(r.result)});try{await new Promise((ok,no)=>{const t=db.transaction('items','readwrite');t.objectStore('items').put(value,'key');t.oncomplete=ok;t.onerror=no})}finally{db.close()}await(await caches.open('native_offline')).put('/native-offline',new Response(value));},value);
 const readOffline=async p=>p.evaluate(async()=>({databases:(await indexedDB.databases()).length,cache:await ((await caches.match('/native-offline',{cacheName:'native_offline'}))?.text()??Promise.resolve(null))}));
 await seedOffline(target,'TARGET_OFFLINE_SECRET');await seedOffline(peer,'PEER_OFFLINE_SECRET');const retainedOffline=await readOffline(peer);
 const expires=Math.floor(Date.now()/1000)+3600;await invoke('import_cookies',{id,origin:'local',cookies:[{name:'native_cleanup',value:'COOKIE_NATIVE_SECRET',domain:new URL(process.env.FURY_SITE_DATA_ORIGIN).hostname,path:'/',expires},{name:'native_peer',value:'COOKIE_PEER_SECRET',domain:new URL(process.env.FURY_SITE_DATA_PEER).hostname,path:'/',expires}]});
 const profile=(await invoke('profiles')).find(p=>p.id===id);await page.locator('#profile-search').fill(profile.name);const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});if(!(await row.getByRole('checkbox').isChecked()))await row.getByRole('checkbox').check();
 await button('网站与数据').click();const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});await modal.getByRole('tab',{name:'清理站点数据',exact:true}).click();
 await modal.getByLabel('站点源地址',{exact:true}).fill(process.env.FURY_SITE_DATA_ORIGIN);await modal.getByRole('checkbox',{name:/^IndexedDB 数据库/}).check();await modal.getByRole('checkbox',{name:/^离线缓存（CacheStorage）/}).check();
 const preview=async()=>{await modal.getByRole('button',{name:/^(预览清理范围|重新检测当前数据)$/}).click();await modal.getByText('LocalStorage 1 项',{exact:true}).waitFor();await modal.getByText('IndexedDB 1 个数据库',{exact:true}).waitFor();await modal.getByText('离线缓存 1 组',{exact:true}).waitFor();await mButton('预览清理范围').click({trial:true});};
 await preview();assert.equal(await mButton('清理已确认的数据').isDisabled(),true);assert.ok(!(await modal.innerText()).includes('NATIVE_SECRET'));
 await target.evaluate(()=>localStorage.setItem('native-cleanup','CONCURRENT_NATIVE_SECRET'));
 const consent=modal.getByRole('checkbox',{name:'确认此范围与不可撤销的删除，并保留所有已打开网页。',exact:true});await consent.check();await mButton('清理已确认的数据').click();await modal.getByRole('alert').filter({hasText:'操作者、环境、网页或站点数据已变化'}).waitFor();assert.equal(await target.evaluate(()=>localStorage.getItem('native-cleanup')),'CONCURRENT_NATIVE_SECRET');
 await preview();await consent.check();await mButton('清理已确认的数据').click();await modal.getByText('已从浏览器读回核对清理结果',{exact:true}).waitFor();assert.equal(await target.evaluate(()=>localStorage.length),0);assert.equal(await peer.evaluate(()=>localStorage.getItem('native-keep')),'PEER_NATIVE_SECRET');
 assert.deepEqual(await readOffline(target),{databases:0,cache:null});assert.deepEqual(await readOffline(peer),retainedOffline);
 await page.screenshot({path:resolve(`dist-win/site-storage-native-result-${width}.png`)});
 const cookies=(await invoke('export_cookies',{id,origin:'local'})).cookies;assert.ok(!cookies.some(c=>c.name==='native_cleanup'));assert.equal(cookies.find(c=>c.name==='native_peer')?.value,'COOKIE_PEER_SECRET');assert.ok(!target.isClosed()&&!peer.isClosed(),'All original fixture pages stay open');
 await mButton('重新检测当前数据').click();await modal.getByText('LocalStorage 0 项',{exact:true}).waitFor();await mButton('预览清理范围').click({trial:true});await mButton('预览清理范围').focus();await page.keyboard.press('Tab');assert.ok(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')));assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
 await page.screenshot({path:resolve(`dist-win/site-data-native-dark-${width}.png`)});await mButton('关闭').click();await button('设置').click();await button('浅色').click();await button('完成').click();await button('网站与数据').click();await modal.getByRole('tab',{name:'清理站点数据',exact:true}).click();assert.equal(await modal.getByLabel('站点源地址',{exact:true}).inputValue(),'');await page.screenshot({path:resolve(`dist-win/site-data-native-light-${width}.png`)});await mButton('关闭').click();assert.deepEqual(errors,[]);
 console.log(`SITE_CLEANUP_NATIVE_${width}: PASS (actual packaged controls; signed changed-plan rejection before writes; explicit irreversible consent; real Cookie/LocalStorage/IndexedDB/CacheStorage clear; peer data and original pages retained; independent readback; recheck no repeated write; themes/keyboard/compact/no overflow)`);
}catch(error){console.log('SITE_CLEANUP_NATIVE_ALERTS',await page.getByRole('alert').allTextContents());await page.screenshot({path:resolve('dist-win/site-data-native-failed.png')}).catch(()=>{});throw error}finally{if(core)await core.close();await manager.close()}
