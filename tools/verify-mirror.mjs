// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {createConnection} from 'node:net';
import {createHash,randomUUID} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {homedir} from 'node:os';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
export {chromium};
export const wait=async(fn,message)=>{const end=Date.now()+10000;while(Date.now()<end){if(await fn())return;await new Promise(r=>setTimeout(r,80));}assert.fail(message);};
export function createFixture(path){
const fixture=JSON.parse(readFileSync(path,'utf8'));
const pipe='\\\\.\\pipe\\fury-'+createHash('sha256').update(fixture.home).digest('hex').slice(0,8);
const call=(method,params={})=>new Promise((resolve,reject)=>{
  const client=createConnection(pipe);let text='';
  client.setTimeout(60000,()=>client.destroy(new Error('Fixture IPC deadline')));
  client.on('connect',()=>client.write(JSON.stringify({id:1,method,params})+'\n'));
  client.on('data',chunk=>{text+=chunk;if(!text.includes('\n'))return;const result=JSON.parse(text.split('\n')[0]);client.end();if('ok'in result)resolve(result.ok);else reject(Object.assign(new Error('IPC operation did not complete'),{code:result.code}));});
  client.on('error',reject);
});
const control=async(action,extra={})=>{const state=await call('mirror.status');return call('mirror.configure',{action,revision:state.revision,...extra});};
const connect=async id=>{
  const [port,path]=readFileSync(join(fixture.home,'profiles',id,'DevToolsActivePort'),'utf8').trim().split(/\r?\n/);
  const browser=await chromium.connectOverCDP('ws://127.0.0.1:'+port+path);const page=browser.contexts()[0].pages().find(p=>p.url().startsWith('http://mirror.invalid'))??browser.contexts()[0].pages()[0];
  await page.waitForLoadState('domcontentloaded');return {browser,page};
};
return {fixture,call,control,connect};
}
if(process.argv[2]==='backend'){
  const {fixture,call,control,connect}=createFixture(process.argv[3]);
  let a,b;const browsers=[];
  try{
    a=await connect(fixture.ids[0]);b=await connect(fixture.ids[1]);browsers.push(a.browser,b.browser);
    await wait(async()=>{const s=await call('mirror.status');return s.members.length===2&&s.members.every(m=>m.state==='ready');},'Both actual Chromium pages attached');
    assert.equal((await call('mirror.status')).typing,false);
    await a.page.getByRole('button',{name:'Add click',exact:true}).click();
    await wait(async()=>await b.page.locator('#count').innerText()==='1','Trusted mouse action replayed in other browser');
    await new Promise(r=>setTimeout(r,700));
    await a.page.locator('#field').click();await new Promise(r=>setTimeout(r,700));
    await a.page.locator('#field').pressSequentially('ab');
    await new Promise(r=>setTimeout(r,200));assert.equal(await b.page.locator('#field').inputValue(),'');
    await control('typing',{on:true});await new Promise(r=>setTimeout(r,700));
    await a.page.locator('#field').pressSequentially('c');
    await wait(async()=>await b.page.locator('#field').inputValue()==='c','Enabled key input replayed exactly once');
    console.log('MIRROR_REAL_INPUT: PASS (trusted mouse replay, default typing off, explicit typing on, observed acknowledgments)');
    await control('pause',{on:true});
    await wait(async()=>!(await call('mirror.status')).members.some(m=>m.pending),'Pause drains or discards existing queue');
    await a.page.locator('#field').pressSequentially('d');await new Promise(r=>setTimeout(r,200));
    assert.equal(await b.page.locator('#field').inputValue(),'c');
    let state=await call('mirror.status');
    const params={revision:state.revision,selector:'#field',items:fixture.ids.map((profile_id,i)=>({profile_id,text:i?'WINDOW_B_SECRET':'WINDOW_A_SECRET'}))};
    const preview=await call('mirror.distribute',params);assert.ok(preview.results.every(r=>r.ok));
    assert.equal(await a.page.locator('#field').inputValue(),'abcd');assert.equal(await b.page.locator('#field').inputValue(),'c');
    const submit={...params,apply:true,request_id:randomUUID()};
    const applied=await call('mirror.distribute',submit);assert.ok(applied.results.every(r=>r.ok));assert.doesNotMatch(JSON.stringify(applied),/SECRET/);
    assert.equal(await a.page.locator('#field').inputValue(),'WINDOW_A_SECRET');assert.equal(await b.page.locator('#field').inputValue(),'WINDOW_B_SECRET');
    const changes=await Promise.all([a.page,b.page].map(p=>p.locator('#inputs').innerText()));
    assert.deepEqual(await call('mirror.distribute',submit),applied);
    assert.deepEqual(await Promise.all([a.page,b.page].map(p=>p.locator('#inputs').innerText())),changes,'Identical request ID causes no second input event');
    assert.deepEqual(await Promise.all([a.page,b.page].map(p=>p.locator('#submits').innerText())),['0','0']);
    await b.page.getByRole('button',{name:'Toggle field',exact:true}).click();
    state=await call('mirror.status');
    const partial=await call('mirror.distribute',{revision:state.revision,selector:'#field',items:params.items,apply:true,request_id:randomUUID()});
    assert.equal(partial.results.filter(r=>r.ok).length,1);assert.equal(partial.results.find(r=>!r.ok).code,'mir.fieldMissing');
    await b.page.getByRole('button',{name:'Toggle field',exact:true}).click();
    console.log('MIRROR_REAL_DISTRIBUTION: PASS (read-only preflight, distinct field values, no submit, partial failures, redaction, duplicate submission idempotency)');
    state=await call('mirror.status');
    const plan=await call('mirror.layout',{revision:state.revision,area:{left:0,top:0,width:1280,height:700},mode:'grid'});
    assert.equal(plan.items.length,2);
    const placed=await call('mirror.layout',{revision:plan.revision,area:{left:0,top:0,width:1280,height:700},mode:'grid',apply:true});
    if(!placed.results.every(r=>r.ok)){
      const observed=[];for(const browser of [a.browser,b.browser]){const cdp=await browser.newBrowserCDPSession();const value=await cdp.send('Browser.getWindowForTarget');observed.push(value.bounds);await cdp.detach();}
      console.error('LAYOUT_DIAGNOSTIC',JSON.stringify({planned:plan.items.map(i=>i.bounds),observed,results:placed.results}));
    }
    assert.ok(placed.results.every(r=>r.ok),'Every actual native browser confirms its requested bounds');
    const stale=await call('mirror.status');
    await a.page.goto('http://mirror.invalid/next');
    await wait(async()=>(await call('mirror.status')).revision!==stale.revision,'Real navigation invalidates preflight revision');
    await assert.rejects(call('mirror.distribute',{...params,revision:stale.revision,apply:true,request_id:randomUUID()}),e=>e.code==='mir.changed');
    const extra=await a.browser.contexts()[0].newPage();await extra.goto('http://mirror.invalid/');
    await wait(async()=>(await call('mirror.status')).members.find(m=>m.profile_id===fixture.ids[0]).pages===2,'New tab becomes an explicit target');
    const tabs=await call('mirror.status');const member=tabs.members.find(m=>m.profile_id===fixture.ids[0]);
    await call('mirror.configure',{action:'target',profile_id:member.profile_id,target:member.targets.find(t=>t.id!==member.target).id,revision:tabs.revision});
    await extra.close();await wait(async()=>(await call('mirror.status')).members.find(m=>m.profile_id===fixture.ids[0]).pages===1,'Closed tab is removed from target choices');
    console.log('MIRROR_REAL_LAYOUT: PASS (two native windows, CDP bounds readback, navigation revision conflict, new/closed page target lifecycle)');
    await call('profile.stop',{id:fixture.ids[1]});
    await wait(async()=>(await call('mirror.status')).members.some(m=>m.profile_id===fixture.ids[1]&&!m.connected),'Closed member remains observable, not silently dropped');
    const result=await call('mirror.start',{profile_ids:fixture.ids,typing:true,acknowledge_cdp:true});assert.equal(result.refused.length,0);
    b=await connect(fixture.ids[1]);browsers.push(b.browser);
    await wait(async()=>(await call('mirror.status')).members.every(m=>m.state==='ready'),'Explicit reconnect attaches new browser');
    assert.equal(await b.page.locator('#field').inputValue(),'','Reconnect never replays previous text');
    await call('mirror.stop');assert.equal((await call('mirror.status')).active,false);
    const before=await b.page.locator('#count').innerText();
    await a.page.getByRole('button',{name:'Add click',exact:true}).click();await new Promise(r=>setTimeout(r,300));
    assert.equal(await b.page.locator('#count').innerText(),before,'Stop disconnects the real CDP controllers');
    console.log('MIRROR_REAL_RECOVERY: PASS (disconnect retained, explicit re-open without text replay, stopped browsers stay open and no actions propagate)');
  }finally{
    await call('mirror.stop').catch(()=>{});
    await Promise.all(browsers.map(b=>b.close().catch(()=>{})));
  }
}
