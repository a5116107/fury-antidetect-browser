// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync,readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {resolve} from 'node:path';
import {readCookieExport,assertCookieRecords} from './cookie-native.mjs';

export async function verifyGeckoTeamNative({page,memberPage,invoke,memberInvoke,rest,project,member,endpoint,extensionsOnly=false}){
 const version='camoufox-159.0-beta.43',name='Native shared Firefox';
 const previousRights=(await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id).permissions;
 const fullRights=[...new Set([...previousRights,'reveal_secrets','create_profile','edit_profile','export_cookies','manage_site_data'])];
 const grant=permissions=>rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions,expires_at:null});
 let id,retainedForRotation=false;
 const selectProject=async target=>{
  await target.reload();await target.getByRole('navigation').waitFor();
  await target.locator('.sidebar').getByRole('button',{name:/^Native health project/}).click();
  await target.getByRole('region',{name:'业务分组',exact:true}).getByRole('button',{name:/^全部分组/}).click();
 };
 const row=target=>target.locator('tr[data-row]').filter({has:target.getByRole('checkbox',{name,exact:true})});
 const stopUi=async target=>{
  const control=row(target).getByRole('button',{name:'停止',exact:true});
  await control.waitFor({timeout:45000});await control.click();
  await row(target).getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:45000});
 };
 const read=async target=>(await readCookieExport(target,{id,origin:'team'})).cookies;
 try{
  await grant(fullRights);await selectProject(page);
  await page.getByRole('button',{name:'新建环境',exact:true}).click();
  const editor=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'新建环境',exact:true})});
  await editor.locator('#p-name').fill(name);await editor.locator('#p-urls').fill('http://check.invalid/business');
  const engine=editor.locator('#p-core-version');await engine.waitFor();
  await page.waitForFunction(()=>document.querySelector('#p-core-version option[value="camoufox-159.0-beta.43"]'));
  assert.equal(await engine.locator(`option[value="${version}"]`).isDisabled(),false,'An owner can choose the actual installed Firefox core');
  await engine.selectOption(version);
  await editor.getByRole('tab',{name:'代理',exact:true}).click();await editor.getByRole('button',{name:'已保存',exact:true}).click();
  await editor.locator('#p-proxy').click();await page.getByRole('option',{name:/Team health/}).click();
  await editor.getByRole('button',{name:'创建',exact:true}).click();await editor.waitFor({state:'hidden'});
  const saved=(await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.name===name);
  assert.ok(saved);id=saved.id;assert.equal(saved.overrides.core_version,version);
  await page.locator('#profile-search').fill(name);
  await row(page).getByRole('button',{name:'启动并切换',exact:true}).click();
  await stopUi(page);
  const launch={profileId:id,origin:'team',force:false,diagnostics:true};
  await invoke('launch',launch);
  const cookies=[{name:'native_gecko_owner',value:'NATIVE_GECKO_OWNER_AUTH',domain:'check.invalid',path:'/',expires:Math.floor(Date.now()/1000)+3600,httpOnly:true}];
  assert.equal((await invoke('import_cookies',{id,origin:'team',cookies})).imported,1);
  await stopUi(page);
  await selectProject(memberPage);await memberPage.locator('#profile-search').fill(name);
  await memberInvoke('launch',launch);
  assert.equal((await read(memberInvoke)).find(c=>c.name==='native_gecko_owner')?.value,'NATIVE_GECKO_OWNER_AUTH','The independent native client opens the organisation-wrapped Firefox data');
  await memberInvoke('import_cookies',{id,origin:'team',cookies:[{...cookies[0],name:'native_gecko_member',value:'NATIVE_GECKO_MEMBER_AUTH'}]});
  await stopUi(memberPage);
  await invoke('launch',launch);
  const returned=await read(invoke);
  assert.equal(returned.find(c=>c.name==='native_gecko_owner')?.value,'NATIVE_GECKO_OWNER_AUTH');
  assert.equal(returned.find(c=>c.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
  await stopUi(page);

  assert.match(process.env.FURY_NATIVE_OWNER_PID,/^\d+$/);
  for(const width of [1280,900]){
   execFileSync('python',['-B','-c',"import ctypes,runpy,sys;from ctypes import wintypes;h=runpy.run_path(sys.argv[1]);u=ctypes.windll.user32;u.SetThreadDpiAwarenessContext.argtypes=[wintypes.HANDLE];u.SetThreadDpiAwarenessContext.restype=wintypes.HANDLE;p=u.SetThreadDpiAwarenessContext(wintypes.HANDLE(-4));assert p;h['window_size'](int(sys.argv[2]),int(sys.argv[3]),800 if sys.argv[3]=='1280' else 560);u.SetThreadDpiAwarenessContext(p)",resolve('tools/verify-proxy-session.py'),process.env.FURY_NATIVE_OWNER_PID,String(width)],{windowsHide:true});
   await page.waitForFunction(w=>innerWidth===w,width);
   await page.getByRole('button',{name:'设置',exact:true}).click();await page.getByRole('button',{name:width===900?'深色':'浅色',exact:true}).click();await page.getByRole('button',{name:'完成',exact:true}).click();
   await row(page).getByRole('button',{name:'编辑',exact:true}).click();
   const editing=page.getByRole('dialog').filter({has:page.locator('#p-core-version')});
   assert.equal(await editing.locator('#p-core-version').inputValue(),version);
   const notes=editing.locator('#p-notes');await notes.fill(`Verified Firefox team ${width}`);
   const save=editing.getByRole('button',{name:'保存',exact:true});await save.press('Enter');await editing.waitFor({state:'hidden'});
   assert.equal((await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.id===id).notes,`Verified Firefox team ${width}`);
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
   await page.screenshot({path:resolve(`dist-win/gecko-team-native-${width}.png`)});
   if(extensionsOnly){
    const path=process.env.FURY_GECKO_EXTENSION_XPI;assert.ok(path);
    const bytes=readFileSync(path),sha256=createHash('sha256').update(bytes).digest('hex');
    const preview=await invoke('preview_extension',{profileId:id,origin:'team',packageB64:bytes.toString('base64')});
    const addon=preview.package.id;assert.equal(preview.package.sha256,sha256);
    const currentVersion=async()=>(await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.id===id).current_version;
    const baseline=await currentVersion();
    let panel;
    if(width===1280){
     await row(page).getByRole('button',{name:'扩展与磁盘',exact:true}).click();
     panel=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:`扩展与磁盘 — ${name}`,exact:true})});
    }else{
     await row(page).getByRole('button',{name:'编辑',exact:true}).click();
     panel=page.getByRole('dialog').filter({has:page.getByRole('tab',{name:'扩展',exact:true})});
     await panel.getByRole('tab',{name:'扩展',exact:true}).click();
    }
    const choose=async()=>{
     const add=panel.getByRole('button',{name:'添加签名 .xpi…',exact:true});
     const deadline=Date.now()+45000;
     while(!await add.isEnabled()){assert.ok(Date.now()<deadline,'Inventory finishes before package review');await page.waitForTimeout(80);}
     const chooser=page.waitForEvent('filechooser');
     await add.focus();await page.keyboard.press('Enter');await(await chooser).setFiles(path);
     const review=page.locator('.askScrim');
     await review.getByText(new RegExp(sha256)).waitFor({timeout:45000});
     const detail=await review.locator('.askDetail').innerText();
     assert.ok(detail.includes(name)&&detail.includes(addon)&&detail.includes('本地原始 XPI 文件'));
     assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
     await page.screenshot({path:resolve(`dist-win/gecko-team-extension-review-${width}.png`)});
     return review;
    };
    await choose();await page.keyboard.press('Escape');
    await panel.getByRole('button',{name:'添加签名 .xpi…',exact:true}).waitFor();
    assert.equal(await currentVersion(),baseline,'Cancel does not publish a session');
    const review=await choose();await review.locator('#ask-confirm').focus();await page.keyboard.press('Enter');
    await panel.getByRole('button',{name:'移除',exact:true}).waitFor({timeout:45000});
    assert.equal(await currentVersion(),baseline+1);
    assert.ok((await memberInvoke('extensions',{profileId:id,origin:'team'})).some(item=>item.id===addon),'The independent native member pulls the installed XPI');
    const globalRequest={team:[{id,name,gecko:true}]};
    assert.ok((await memberInvoke('all_extensions_with',globalRequest)).some(item=>item.id===addon),'Global inventory reuses the current authorized team read');
    const localDenied=await memberPage.evaluate(async profileId=>{try{await window.__TAURI_INTERNALS__.invoke('extensions',{profileId,origin:'local'});return null;}catch(error){return error.code;}},id);
    assert.equal(localDenied,'ck.accessChanged','A cached team profile never grants local native inventory access');
    await page.screenshot({path:resolve(`dist-win/gecko-team-extension-installed-${width}.png`)});
    await panel.getByRole('button',{name:width===1280?'关闭':'取消',exact:true}).click();
    await memberInvoke('launch',launch);
    assert.ok((await memberInvoke('extensions',{profileId:id,origin:'team'})).some(item=>item.id===addon),'Running team inventory uses the real existing lease');
    await grant(['view']);
    const readDenied=await memberPage.evaluate(async request=>{try{await window.__TAURI_INTERNALS__.invoke('extensions',request);return null;}catch(error){return error.code;}},{profileId:id,origin:'team'});
    assert.equal(readDenied,'ck.accessChanged');await grant(fullRights);
    await grant(['view']);
    const globalDenied=await memberPage.evaluate(async request=>{try{await window.__TAURI_INTERNALS__.invoke('all_extensions_with',request);return null;}catch(error){return error.code;}},globalRequest);
    assert.equal(globalDenied,'ck.accessChanged','Global team inventory rechecks current rights even when the native cache exists');
    await grant(fullRights);
    for(const right of ['export_cookies','reveal_secrets']){
     await grant(fullRights.filter(item=>item!==right));
     const restricted=await memberPage.evaluate(async request=>{try{await window.__TAURI_INTERNALS__.invoke('extensions',request);return null;}catch(error){return error.code;}},{profileId:id,origin:'team'});
     assert.equal(restricted,'core.teamUnsupported',`Running inventory retains the native ${right} restriction`);
    }
    await grant(fullRights);
    assert.ok((await memberInvoke('extensions',{profileId:id,origin:'team'})).some(item=>item.id===addon));
    const shared=await read(memberInvoke);assert.equal(shared.find(c=>c.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
    await stopUi(memberPage);
    // Current permissions, rather than the permission set at preview time.
    await grant(fullRights.filter(right=>right!=='edit_profile'));
    const denied=await memberPage.evaluate(async request=>{try{await window.__TAURI_INTERNALS__.invoke('remove_extension',request);return null;}catch(error){return error.code;}},{profileId:id,origin:'team',id:addon});
    assert.equal(denied,'ck.accessChanged');await grant(fullRights);
    if(width===900){
     await memberPage.locator('.sidebar').getByRole('button',{name:'扩展',exact:true}).click();
     const entry=memberPage.locator('tr').filter({has:memberPage.getByText(addon,{exact:true})});
     await entry.getByRole('button',{name:'全部移除',exact:true}).click();
     await entry.waitFor({state:'hidden',timeout:45000});
    }else{
     await memberInvoke('remove_extension',{profileId:id,origin:'team',id:addon});
    }
    assert.deepEqual(await invoke('extensions',{profileId:id,origin:'team'}),[]);
    await invoke('launch',launch);
    assert.deepEqual(await invoke('extensions',{profileId:id,origin:'team'}),[],'Native relaunch never resurrects a remote uninstall');
    assert.equal((await read(invoke)).find(c=>c.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
    await stopUi(page);
    console.log(`GECKO_TEAM_EXTENSIONS_NATIVE_${width}: PASS (real ${width===1280?'dialog/light':'editor/dark'}; reviewed signed XPI/cancel/keyboard install; independent native member encrypted pull/new launch; Cookie retained; revoke/regrant; member uninstall and owner fresh inventory)`);
   }

  }
  if(extensionsOnly)return null;
  const pendingEvidence=resolve('dist-win/gecko-team-pending');mkdirSync(pendingEvidence,{recursive:true});
  for(const width of ['1280','900']){
   execFileSync('node',[resolve('tools/verify-cookie-import-panel.mjs'),endpoint,id,width,'team'],
    {stdio:'inherit',timeout:100000,windowsHide:true,env:{...process.env,FURY_VERIFY_COOKIE_PENDING:'1',FURY_COOKIE_ISOLATED:'1',FURY_COOKIE_EXPORT_HOME:pendingEvidence}});
   const pending=(await memberInvoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
   assert.equal(pending.state,'applied');assert.equal(pending.total,2);assert.ok(!JSON.stringify(pending).includes('PENDING_SECRET'));
   await memberInvoke('launch',launch);
   const shared=(await memberInvoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie);
   assert.equal(shared.find(c=>c.name==='native_pending_a')?.value,'NATIVE_PENDING_SECRET');
   const isolated=shared.find(c=>c.name==='native_pending_b');assert.equal(isolated?.value,'SECOND_PENDING_SECRET');assert.equal(isolated?.partition?.firstPartyDomain,'first.invalid');
   assert.equal(shared.find(c=>c.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
   await stopUi(memberPage);
  }
  console.log('GECKO_TEAM_PENDING_NATIVE: PASS (existing real Cookie panel1280/900; large masked encrypted scope; keyboard confirmation/cancel; normal Start and switch applies once through private helper; independent native member reads exact FPI/Cookies and retained login)');
  await invoke('launch',launch);
  assert.ok(process.env.FURY_GECKO_NATIVE_HOME,'The native harness supplies its own isolated profile root');
  execFileSync('python',['-B','-c',`
import contextlib,json,runpy,sys,time
from pathlib import Path
home=Path(sys.argv[1]).resolve()
profile=home/'profiles'/sys.argv[2]
assert profile.resolve().is_relative_to(home)
marker=(profile/'WebDriverBiDiServer.json').read_bytes()
assert len(marker)<=1024
endpoint=json.loads(marker)
assert endpoint['ws_host']=='127.0.0.1' and 0<endpoint['ws_port']<65536
WS=runpy.run_path('core/verify/cdp.py')['WS']
with contextlib.closing(WS(f"ws://127.0.0.1:{endpoint['ws_port']}/session",timeout=15)) as client:
 client.call('session.new',dict(capabilities={}))
 try:
  container=client.call('browser.createUserContext')['userContext']
  for context in ('default',container):
   for index,top in enumerate((None,'https://top-a.invalid','https://top-b.invalid')):
    partition=dict(type='storageKey',userContext=context)
    if top:partition['sourceOrigin']=top
    cookie=dict(name='native_partition',value=dict(type='string',value=f'NATIVE_PARTITION_SEED_{context}_{index}'),domain='cookie.fixture.invalid',path='/',secure=True)
    if index==1:cookie['expiry']=int(time.time())+3600
    client.call('storage.setCookie',dict(cookie=cookie,partition=partition))
 finally:client.call('session.end')
`,process.env.FURY_GECKO_NATIVE_HOME,id],{windowsHide:true,timeout:30000});
  let originals=(await invoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie).filter(cookie=>cookie.name==='native_partition');
  assert.equal(originals.length,6);assert.equal(new Set(originals.map(cookie=>cookie.partition.storeId)).size,2);
  assert.equal(originals.filter(cookie=>cookie.partitionKey).length,4);
  await stopUi(page);
  for(const width of ['1280','900']){
   const cookies=originals.map((cookie,index)=>({...cookie,value:`NATIVE_PENDING_PARTITION_SECRET_${width}_${index}`}));
   const selected=originals.flatMap((cookie,index)=>
    cookie.partition.storeId==='firefox-default'?cookie.partitionKey?.topLevelSite==='https://top-a.invalid'?[index+1]:[]:
     !cookie.partitionKey||cookie.partitionKey.topLevelSite==='https://top-b.invalid'?[index+1]:[]);
   assert.equal(selected.length,3);
   const expected=originals.map((cookie,index)=>selected.includes(index+1)?cookies[index]:cookie);
   execFileSync('node',[resolve('tools/verify-cookie-import-panel.mjs'),endpoint,id,width,'team'],
    {stdio:'inherit',timeout:100000,windowsHide:true,env:{...process.env,FURY_VERIFY_COOKIE_PENDING:'1',FURY_COOKIE_ISOLATED:'1',FURY_COOKIE_EXPORT_HOME:pendingEvidence,FURY_COOKIE_PENDING_INPUT:JSON.stringify({cookies,selected,expected})}});
   const pending=(await memberInvoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'inspect'}})).pending;
   assert.equal(pending.state,'applied');assert.equal(pending.total,3);assert.ok(!JSON.stringify(pending).includes('PARTITION_SECRET'));
   await memberInvoke('launch',launch);
   const shared=(await memberInvoke('manage_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'list',reveal:true}})).records.map(row=>row.cookie);
   assertCookieRecords(shared.filter(cookie=>cookie.name==='native_partition'),expected);
   assert.equal(shared.find(cookie=>cookie.name==='native_pending_a')?.value,'NATIVE_PENDING_SECRET');
   assert.equal(shared.find(cookie=>cookie.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');
   await stopUi(memberPage);
   originals=expected;
  }
  console.log('GECKO_TEAM_PENDING_PARTITIONS_NATIVE: PASS (real panel1280/900 light/dark; six exact native keys; three actual selected checkboxes; masked saved container/top-level scope; normal Start/Stop; independent native member restores all selected and peer fields/lifetimes and original login)');
  await grant([...previousRights,'create_profile']);await selectProject(memberPage);
  await memberPage.getByRole('button',{name:'新建环境',exact:true}).click();
  const denied=memberPage.getByRole('dialog').filter({has:memberPage.getByRole('heading',{name:'新建环境',exact:true})});
  await memberPage.waitForFunction(()=>document.querySelector('#p-core-version option[value="camoufox-159.0-beta.43"]'));
  assert.equal(await denied.locator(`#p-core-version option[value="${version}"]`).isDisabled(),true,'An unqualified restricted grant never offers a new Firefox team environment');
  await denied.getByRole('button',{name:'取消',exact:true}).click();
  const failure=await memberPage.evaluate(async request=>{try{await window.__TAURI_INTERNALS__.invoke('launch',request);return null;}catch(e){return e.code;}},launch);
  assert.equal(failure,'core.teamUnsupported');
  const held=await rest('POST',`/v1/profiles/${id}/lock`,{machine_id:crypto.randomUUID(),machine_name:'Native Gecko released lease',force:false});
  await rest('POST',`/v1/profiles/${id}/unlock`,{lock_token:held.lock_token});
  await invoke('launch',launch);assert.equal((await read(invoke)).find(c=>c.name==='native_gecko_member')?.value,'NATIVE_GECKO_MEMBER_AUTH');await stopUi(page);
  console.log('GECKO_TEAM_NATIVE: PASS (two actual desktop clients/organisation keys; ordinary create/Stop/edit/keyboard Save; owner/member/owner auth Cookies; current restricted grant rejected and lock released; original data retained; light1280/dark900)');
  const rotationCookie={name:'native_gecko_rotation',value:'GECKO_ROTATION_PENDING_SECRET',domain:'check.invalid',path:'/',secure:true,
   partition:{type:'gecko',storeId:'firefox-default',firstPartyDomain:'first.invalid'}};
  const rotationInput={text:JSON.stringify([rotationCookie]),target:''};
  const rotationPlan=await invoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'preview',input:rotationInput}});
  const queued=(await invoke('pending_cookies',{id,origin:'team',requestId:crypto.randomUUID(),operation:{action:'stage',input:rotationInput,token:rotationPlan.token,selected:[1],ack:true}})).pending;
  assert.equal(queued.state,'queued');assert.ok(!JSON.stringify(queued).includes(rotationCookie.value));
  const generation=(await rest('GET',`/v1/profiles/${id}/pending-cookies`)).key_generation;
  retainedForRotation=true;
  return {id,version:queued.version,generation,rotationCookie,partitionCookies:originals};
 }catch(error){
  await page.screenshot({path:resolve('dist-win/gecko-team-native-failure.png')}).catch(()=>{});
  throw error;
 }finally{
  if(id&&!retainedForRotation){
   for(const target of [memberInvoke,invoke])await target('stop',{profileId:id,origin:'team'}).catch(()=>{});
   await invoke('delete_profile',{id,origin:'team'});
  }
  await grant(previousRights);
  await page.locator('#profile-search').fill('').catch(()=>{});
  await memberPage.locator('#profile-search').fill('').catch(()=>{});
 }
}
