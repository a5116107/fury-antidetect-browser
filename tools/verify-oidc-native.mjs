// SPDX-License-Identifier: AGPL-3.0-or-later
// Two actual Tauri clients, normal SSO/config/unlock controls and pinned IdP.
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {mkdirSync} from 'node:fs';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [first,second,server,issuer,callback,subject,serverKit]=process.argv.slice(2);
const owner=await chromium.connectOverCDP(first),client=await chromium.connectOverCDP(second);
const a=owner.contexts()[0].pages()[0],b=client.contexts()[0].pages()[0];
const evidence=resolve('dist-win/oidc');mkdirSync(evidence,{recursive:true});
const errors=[];for(const page of [a,b]){page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});}
const invoke=(page,cmd,args={})=>page.evaluate(({cmd,args})=>window.__TAURI_INTERNALS__.invoke(cmd,args),{cmd,args});
const button=(page,name)=>page.getByRole('button',{name,exact:true});
const tab=(page,name)=>page.getByRole('tab',{name,exact:true});
const wait=async(fn,label)=>{const end=Date.now()+30000;while(Date.now()<end){if(await fn())return;await new Promise(r=>setTimeout(r,100));}assert.fail(label);};
const password='Native-Local-Unlock-Fixture-87!';
try{
  await a.waitForLoadState('domcontentloaded');await b.waitForLoadState('domcontentloaded');
  for(const page of [a,b]){
    await page.waitForURL(url=>url.hostname==='tauri.localhost'||url.protocol==='tauri:',{timeout:20000});
    await page.waitForFunction(()=>"__TAURI_INTERNALS__" in window&&document.querySelector('button'));
  }
  for(const page of [a,b])await page.evaluate(()=>{localStorage.setItem('fury.language','zh');localStorage.setItem('fury.update.auto','false');});
  if(serverKit){
    const kit=await invoke(a,'save_server_kit',{dir:serverKit});
    assert.ok(kit.files>20,'The actual embedded self-hosting kit is exported');
  }
  // Real native account/key generation is setup; the new surfaces below use
  // ordinary controls, not forged sessions or substituted IPC.
  const me=await invoke(a,'signup',{url:server,email:'native-owner@example.com',password,orgName:'Native OIDC fixture'});
  await a.reload();await button(a,'用户').click();await tab(a,'安全').click();
  await button(a,'配置企业登录').click();
  const dialog=a.getByRole('dialog',{name:'企业单点登录',exact:true});await dialog.waitFor();
  assert.equal(await dialog.evaluate(el=>el.contains(document.activeElement)),true);
  for(const [name,value] of [['工作区代码','fury-native'],['登录入口名称','Native company'],['身份服务 Issuer 地址',issuer],['客户端 ID','fury-desktop'],['精确回调地址',callback]])
    await dialog.getByRole('textbox',{name,exact:true}).fill(value);
  await a.keyboard.press('Escape');
  const ask=a.locator('.askScrim');await ask.waitFor();await a.keyboard.press('Escape');
  assert.equal(await dialog.getByRole('textbox',{name:'工作区代码',exact:true}).inputValue(),'fury-native','Unsaved dismissal cancelled retains draft');
  await dialog.getByRole('checkbox',{name:'启用企业登录',exact:true}).check();await button(a,'保存登录设置').click();
  await a.locator('.askScrim #ask-confirm').click();await a.getByRole('status').filter({hasText:'登录设置已保存'}).waitFor({timeout:30000});
  const memberChoice=dialog.getByRole('combobox',{name:'已有成员',exact:true});
  // The native windows may be behind one another. Use the normal pointer
  // path with Playwright's visible/stable checks, rather than sending keys
  // while WebView is still scrolling its newly focused control into view.
  await memberChoice.scrollIntoViewIfNeeded();await memberChoice.click();
  await a.getByRole('option',{name:'native-owner@example.com',exact:true}).click();
  await wait(async()=>await memberChoice.innerText()==='native-owner@example.com','Ordinary pointer selection settles in the existing accessible dropdown');
  await dialog.getByRole('textbox',{name:'身份服务主体 ID（sub）',exact:true}).fill(subject);
  await dialog.getByRole('button',{name:'绑定身份',exact:true}).click();await a.getByRole('status').filter({hasText:'身份已绑定'}).waitFor();
  assert.equal(await dialog.getByText(subject,{exact:true}).count(),1);
  await dialog.getByRole('button',{name:'完成',exact:true}).click();
  for(const theme of ['深色','浅色']) {
    await button(a,'设置').click();await button(a,theme).click();await a.getByRole('dialog').getByRole('button',{name:'完成',exact:true}).click();
    await button(a,'配置企业登录').click();
    for(const size of [{width:1280,height:800},{width:900,height:560}]) {
      const dimensions=await a.evaluate(()=>({width:innerWidth,height:innerHeight}));
      const session=await owner.contexts()[0].newCDPSession(a);
      try{
        const {windowId,bounds}=await session.send('Browser.getWindowForTarget');
        await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-dimensions.width,height:bounds.height+size.height-dimensions.height}});
      }finally{await session.detach();}
      assert.equal(await dialog.evaluate(el=>el.scrollWidth>el.clientWidth+2),false,'No modal horizontal overflow');
      await dialog.getByRole('textbox',{name:'工作区代码',exact:true}).focus();await a.keyboard.press('Shift+Tab');
      assert.equal(await dialog.evaluate(el=>el.contains(document.activeElement)),true,'Keyboard focus stays inside modal');
      const overlap=await dialog.evaluate(el=>{
        const header=el.querySelector('.grid th')?.getBoundingClientRect();
        const row=el.querySelector('.grid tbody tr')?.getBoundingClientRect();
        const modal=el.getBoundingClientRect();
        if(!header||!row)throw new Error('Identity table header and member row must both exist');
        return Math.min(header.bottom,row.bottom,modal.bottom)-Math.max(header.top,row.top,modal.top);
      });
      assert.ok(overlap<=1,'Scrolling never overlays the identity table header on a member row: '+overlap);
      if(size.width===900)await a.screenshot({path:join(evidence,`native-settings-${theme==='深色'?'dark':'light'}-900-scrolled.png`)});
      // Reset only the viewport for the overview capture; keep all actual
      // provider/binding state from the ordinary controls above unchanged.
      await dialog.evaluate(el=>el.scrollTo({top:0,behavior:'instant'}));
      await a.screenshot({path:join(evidence,`native-settings-${theme==='深色'?'dark':'light'}-${size.width}.png`)});
    }
    await dialog.getByRole('button',{name:'完成',exact:true}).click();
  }
  console.log('OIDC_NATIVE_OWNER: PASS (real Rust key generation; ordinary provider save/explicit bind; unsaved Escape preserves draft; no automatic membership)');
  // Point the independent, empty client to the actual fixture server.
  await invoke(b,'set_server',{url:server});await b.reload();
  await button(b,'通过企业账号登录').click();
  await b.getByRole('textbox',{name:'工作区代码',exact:true}).fill('not-enabled');await button(b,'前往企业登录').click();
  await b.getByRole('alert').filter({hasText:'尚未启用企业登录'}).waitFor();
  await b.getByRole('textbox',{name:'工作区代码',exact:true}).fill('fury-native');await button(b,'前往企业登录').click();
  const link=b.getByRole('link',{name:'打开企业登录页',exact:true});await link.waitFor();
  await button(b,'取消此次登录').click();await button(b,'通过企业账号登录').waitFor();
  await button(b,'通过企业账号登录').click();await b.getByRole('textbox',{name:'工作区代码',exact:true}).fill('fury-native');
  await button(b,'前往企业登录').click();await link.waitFor();
  // The explicit link uses the established OS opener. Open the same public
  // authorization URL in a disposable browser so no personal tabs are touched.
  const authorize=await link.getAttribute('href');assert.ok(authorize.startsWith(issuer));
  const browser=await chromium.launch({channel:'msedge',headless:true});
  try{
    const context=await browser.newContext({ignoreHTTPSErrors:true});const page=await context.newPage();
    await page.goto(authorize,{waitUntil:'domcontentloaded'});await page.locator('#username').fill('fixture-member');
    await page.locator('#password').fill('Fury-Only-Fixture-82!');await page.locator('#kc-login').click();
    await page.getByText('身份验证已完成。请返回 Fury，继续解锁工作区。',{exact:true}).waitFor({timeout:30000});
  }finally{await browser.close();}
  await button(b,'解锁').waitFor({timeout:30000});
  let shell=await invoke(b,'shell_state');assert.equal(shell.signed_in,true);assert.equal(shell.org_key_ready,false,'OIDC identity does not open encrypted data');
  await b.getByPlaceholder('密码',{exact:true}).fill('wrong-local-password');await button(b,'解锁').click();
  await b.getByText('此口令未打开本地加密密钥，请使用工作区解锁口令。',{exact:true}).waitFor();
  await b.getByPlaceholder('密码',{exact:true}).fill(password);await button(b,'解锁').click();
  await button(b,'用户').waitFor({timeout:30000});
  shell=await invoke(b,'shell_state');assert.equal(shell.org_key_ready,true);assert.equal((await invoke(b,'me')).user_id,me.user_id);
  console.log('OIDC_NATIVE_SSO_UNLOCK: PASS (ordinary native enterprise form/cancel/error, real Keycloak HTTPS, read-only polling, signed-in remains locked, wrong-password correction then real key unlock)');
  await button(a,'配置企业登录').click();await dialog.getByRole('button',{name:'解除身份绑定',exact:true}).click();await a.locator('.askScrim #ask-confirm').click();
  await wait(()=>b.evaluate(async()=>{
    try{await window.__TAURI_INTERNALS__.invoke('me',{});return false;}
    catch(error){return error?.status===401;}
  }),'Native SSO session revoked by ordinary owner action');
  assert.equal((await invoke(a,'me')).user_id,me.user_id,'Independent password client still works');
  console.log('OIDC_NATIVE_REVOKE: PASS (separate password owner removes binding; SSO client actual401; owner/data retained)');
  await dialog.getByRole('button',{name:'完成',exact:true}).click();
  // A true member proves SSO never hands out a key, role or project implicitly.
  const invitation=await invoke(a,'invite',{email:'native-member@example.com',role:'member'});
  const member=await invoke(b,'enrol',{url:server,code:invitation.code,password,createsOrg:false,emailProof:null});
  assert.equal(member.role,'member');
  await invoke(b,'logout');
  await invoke(a,'sso_bindings',{action:'bind',value:{user_id:member.user_id,subject}});
  await b.reload();await button(b,'通过企业账号登录').click();await b.getByRole('textbox',{name:'工作区代码',exact:true}).fill('fury-native');
  await button(b,'前往企业登录').click();await link.waitFor();
  const memberAuthorize=await link.getAttribute('href');
  const memberBrowser=await chromium.launch({channel:'msedge',headless:true});
  try{
    const context=await memberBrowser.newContext({ignoreHTTPSErrors:true});const page=await context.newPage();
    await page.goto(memberAuthorize,{waitUntil:'domcontentloaded'});await page.locator('#username').fill('fixture-member');
    await page.locator('#password').fill('Fury-Only-Fixture-82!');await page.locator('#kc-login').click();
    await page.getByText('身份验证已完成。请返回 Fury，继续解锁工作区。',{exact:true}).waitFor({timeout:30000});
  }finally{await memberBrowser.close();}
  await b.getByText('你的验证码：',{exact:true}).waitFor({timeout:30000});
  const verification=await invoke(b,'own_verify_code');assert.equal(typeof verification,'string');
  assert.equal(await b.getByText(verification,{exact:true}).isVisible(),true,'Public enrollment identity survives SSO for explicit admission');
  assert.equal((await invoke(b,'shell_state')).org_key_ready,false);
  assert.equal((await invoke(b,'me')).role,'member');
  assert.equal((await invoke(b,'projects')).filter(p=>p.origin==='team').length,0,'No project access granted by identity');
  await a.reload();await button(a,'用户').click();await a.getByRole('tab',{name:/^团队(?:\s|$)/}).click();
  const memberRow=a.getByRole('row').filter({hasText:'native-member@example.com'});
  await memberRow.getByRole('button',{name:'交出密钥',exact:true}).click();
  const admission=a.getByRole('dialog').filter({hasText:'native-member@example.com'});
  assert.equal(await admission.getByText(verification,{exact:true}).isVisible(),true);
  await admission.getByRole('checkbox',{name:'对方告知的就是此验证码',exact:true}).check();
  await admission.getByRole('button',{name:'交出密钥',exact:true}).click();await admission.waitFor({state:'hidden'});
  await button(b,'重新检查').click();await b.getByPlaceholder('密码',{exact:true}).fill(password);await button(b,'解锁').click();await button(b,'用户').waitFor();
  assert.equal((await invoke(b,'shell_state')).org_key_ready,true);
  assert.equal((await invoke(b,'projects')).filter(p=>p.origin==='team').length,0,'Key handoff is not a project grant');
  console.log('OIDC_NATIVE_MEMBER: PASS (actual invited member→SSO→waiting/public verification code→ordinary explicit key handoff→local unlock; no admin or project grant)');
  assert.deepEqual(errors,[]);
  await a.screenshot({path:join(evidence,'native-settings.png')});await b.screenshot({path:join(evidence,'native-session-ended.png')});
}catch(error){await a.screenshot({path:join(evidence,'native-owner-failure.png')}).catch(()=>{});await b.screenshot({path:join(evidence,'native-sso-failure.png')}).catch(()=>{});throw error;}
finally{await owner.close();await client.close();}
