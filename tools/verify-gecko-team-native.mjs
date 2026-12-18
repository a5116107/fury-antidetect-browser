// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync} from 'node:fs';
import {resolve} from 'node:path';
import {readCookieExport} from './cookie-native.mjs';

export async function verifyGeckoTeamNative({page,memberPage,invoke,memberInvoke,rest,project,member,endpoint}){
 const version='camoufox-159.0-beta.43',name='Native shared Firefox';
 const previousRights=(await rest('GET',`/v1/projects/${project.id}/grants`)).granted.find(g=>g.user_id===member.user_id).permissions;
 const fullRights=[...new Set([...previousRights,'reveal_secrets','create_profile'])];
 const grant=permissions=>rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions,expires_at:null});
 let id;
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
   const save=editing.getByRole('button',{name:'保存',exact:true});await save.focus();await page.keyboard.press('Enter');await editing.waitFor({state:'hidden'});
   assert.equal((await rest('GET',`/v1/projects/${project.id}/profiles`)).find(p=>p.id===id).notes,`Verified Firefox team ${width}`);
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
   await page.screenshot({path:resolve(`dist-win/gecko-team-native-${width}.png`)});
  }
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
 }catch(error){
  await page.screenshot({path:resolve('dist-win/gecko-team-native-failure.png')}).catch(()=>{});
  throw error;
 }finally{
  if(id){
   for(const target of [memberInvoke,invoke])await target('stop',{profileId:id,origin:'team'}).catch(()=>{});
   await invoke('delete_profile',{id,origin:'team'});
  }
  await grant(previousRights);
  await page.locator('#profile-search').fill('').catch(()=>{});
  await memberPage.locator('#profile-search').fill('').catch(()=>{});
 }
}
