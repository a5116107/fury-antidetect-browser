// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {resolve} from 'node:path';
import {createFixture,chromium,wait} from './verify-mirror.mjs';
const [endpoint,mode='main',path]=process.argv.slice(2);
const native=await chromium.connectOverCDP(endpoint);
const page=native.contexts()[0].pages()[0];
const errors=[],network=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});page.on('requestfailed',r=>network.push(r.failure()?.errorText));
const {fixture,call,connect}=createFixture(path);
const workspace=page.locator('.mirrorWorkspace');
const open=async()=>{await page.locator('.mirrorBanner').getByRole('button',{name:'同步工作台',exact:true}).click();await workspace.waitFor();};
const confirm=async()=>{await page.locator('.askScrim #ask-confirm').click();};
const tab=async name=>workspace.getByRole('button',{name,exact:true}).click();
const contrast=async()=>{
  const colors=await page.evaluate(()=>['--surface','--text-dim','--text'].map(k=>getComputedStyle(document.documentElement).getPropertyValue(k).trim()));
  const lum=hex=>hex.replace('#','').match(/../g).map(n=>parseInt(n,16)/255).map(n=>n<=.04045?n/12.92:((n+.055)/1.055)**2.4).reduce((a,n,i)=>a+n*[.2126,.7152,.0722][i],0);
  for(const c of colors.slice(1)){const a=lum(colors[0]),b=lum(c);assert.ok((Math.max(a,b)+.05)/(Math.min(a,b)+.05)>=4.5);}
};
let peers=[];
try{
  await page.waitForLoadState('domcontentloaded');assert.equal(await page.evaluate(()=>'__TAURI_INTERNALS__'in window),true);
  if(mode==='main'){
    await page.getByRole('button',{name:/^(Settings|设置)$/}).click();await page.getByRole('combobox',{name:/^(Language|语言)$/}).selectOption('zh');await page.getByRole('button',{name:'完成',exact:true}).click();
    await wait(async()=>await page.locator('.tableWrap tr[data-row]').count()===2,'Fixture profiles read through native IPC');
    for(const name of ['Mirror Alpha','Mirror Beta'])await page.locator('.tableWrap').getByRole('checkbox',{name,exact:true}).check();
    await page.getByRole('button',{name:'同步 2 个窗口',exact:true}).click();
    const start=page.locator('.mirrorStart');
    assert.equal(await start.getByRole('button',{name:'开始窗口同步',exact:true}).isEnabled(),false);
    assert.equal(await start.getByRole('checkbox',{name:'同步键盘输入',exact:true}).isChecked(),false);
    await start.getByRole('checkbox',{name:'我已了解并确认上述环境的 CDP 访问',exact:true}).check();
    await start.getByRole('button',{name:'开始窗口同步',exact:true}).click();
    await start.waitFor({state:'detached'});
    await wait(async()=>(await call('mirror.status')).members.filter(m=>m.state==='ready').length===2,'Native start has two real ready members');
    await open();assert.equal(await page.locator('.mirrorMember').count(),2);
    await tab('窗口排布');await workspace.getByRole('button',{name:'预览排布',exact:true}).click();
    await page.locator('.mirrorLayoutPreview > div').first().waitFor();
    assert.equal(await page.locator('.mirrorLayoutPreview > div').count(),2);
    await workspace.getByRole('button',{name:'应用当前排布',exact:true}).click();
    await wait(async()=>/成功 2 · 待处理 0/.test(await workspace.innerText()),'Native layout confirms all bounds');
    await tab('不同文本');
    await page.locator('#mirror-selector').fill('#missing');
    for(const [name,value] of [['Mirror Alpha','NATIVE_ALPHA_SECRET'],['Mirror Beta','NATIVE_BETA_SECRET']])await page.getByLabel(name+' 的文本',{exact:true}).fill(value);
    await workspace.getByRole('button',{name:'检查目标并预览',exact:true}).click();
    await wait(async()=>/唯一、可见/.test(await workspace.innerText()),'Field preflight explains failure without writing');
    assert.equal(await workspace.getByRole('button',{name:'确认填写',exact:true}).count(),0);
    await workspace.getByRole('button',{name:'修改并重新检查',exact:true}).click();
    await page.locator('#mirror-selector').fill('#field');
    await workspace.getByRole('button',{name:'检查目标并预览',exact:true}).click();
    await workspace.getByRole('button',{name:'确认填写',exact:true}).waitFor();
    assert.equal((await call('mirror.status')).paused,true);
    await workspace.getByRole('button',{name:'确认填写',exact:true}).click();
    await confirm();await wait(async()=>/成功 2 · 待处理 0/.test(await workspace.innerText()),'Explicit native field distribution completed');
    for(let i=0;i<2;i++){
      const peer=await connect(fixture.ids[i]);peers.push(peer.browser);
      assert.equal(await peer.page.locator('#field').inputValue(),i?'NATIVE_BETA_SECRET':'NATIVE_ALPHA_SECRET');
      assert.equal(await peer.page.locator('#submits').innerText(),'0');
    }
    assert.doesNotMatch(await workspace.innerText(),/NATIVE_ALPHA_SECRET|NATIVE_BETA_SECRET/);
    await workspace.locator('.modalHead button').click();await confirm();await workspace.waitFor({state:'detached'});
    await open();await tab('窗口成员');
    await call('profile.stop',{id:fixture.ids[1]});
    const member=page.locator('.mirrorMember').filter({hasText:'Mirror Beta'});
    await wait(async()=>/已断开/.test(await member.innerText()),'Externally closed member remains visible');
    await member.getByRole('button',{name:'重新连接',exact:true}).click();await confirm();
    await wait(async()=>await member.getByText('就绪',{exact:true}).count()===1,'Native reconnect recovers the member');
    const reopened=await connect(fixture.ids[1]);peers.push(reopened.browser);assert.equal(await reopened.page.locator('#field').inputValue(),'');
    await workspace.locator('.modalHead button').click();
    console.log('MIRROR_NATIVE_MAIN: PASS (explicit consent, selected local start, actual layout, preflight failure/recovery, masked distinct text, independent browser readback/no submit, disconnect/reconnect with no replay)');
  }else{
    await wait(async()=>await page.locator('.mirrorBanner').count()===1,'Group restored from actual running agent');
    await open();await tab('不同文本');
    assert.equal(await page.locator('.mirrorTextRows input[type=password]').count(),2);
    for(const input of await page.locator('.mirrorTextRows input[type=password]').all())assert.equal(await input.inputValue(),'','Text is not retained across workspaces or process restart');
    if(mode==='minimum'){
      const size=await page.evaluate(()=>({w:innerWidth,h:innerHeight}));assert.ok(Math.abs(size.w-900)<3&&Math.abs(size.h-560)<3);
      await workspace.locator('.modalHead button').click();
      for(const [theme,label] of [['light','浅色'],['dark','深色']]){
        await page.getByRole('button',{name:'设置',exact:true}).click();await page.getByRole('button',{name:label,exact:true}).click();await page.getByRole('button',{name:'完成',exact:true}).click();
        await open();await tab('窗口成员');await contrast();
        const check=await workspace.locator('.mirrorCheck input').boundingBox();assert.ok(check.width<=16&&check.height<=16,'Checkbox retains its real control size');
        const available=await workspace.locator('.modalBody').evaluate(e=>{const s=getComputedStyle(e);return e.clientWidth-parseFloat(s.paddingLeft)-parseFloat(s.paddingRight);});
        const fields=await workspace.locator('.mirrorFields').boundingBox();assert.ok(Math.abs(fields.width-available)<=1,'Workspace fills the actual scrollable content width, not the profile editor two-column grid');
        let box=await workspace.boundingBox();assert.ok(box.x>=0&&box.y>=0&&box.x+box.width<=size.w+1&&box.y+box.height<=size.h+1);
        await page.screenshot({path:resolve('dist-win/mirror-minimum-'+theme+'.png')});
        await tab('不同文本');await page.locator('#mirror-selector').focus();assert.equal(await page.locator('#mirror-selector').evaluate(e=>e===document.activeElement),true);
        await page.keyboard.press('Escape');await workspace.waitFor({state:'detached'});
      }
      console.log('MIRROR_NATIVE_MINIMUM: PASS (900x560 dark/light, layout bounds, scroll, keyboard focus/Escape, empty confidential inputs, text contrast)');
    }else{
      await workspace.locator('.modalHead button').click();
      await page.locator('.mirrorBanner').getByRole('button',{name:'停止同步',exact:true}).click();await confirm();
      await wait(async()=>await page.locator('.mirrorBanner').count()===0,'Stopped group disappears only after backend acknowledgment');
      const profiles=await call('profiles.list');assert.equal(profiles.filter(p=>p.running).length,2);
      console.log('MIRROR_NATIVE_RESTART: PASS (running group reloaded; texts not persisted; explicit stop detaches controllers and leaves both browsers open)');
    }
  }
  assert.deepEqual(errors,[]);assert.deepEqual(network,[]);
}catch(e){await page.screenshot({path:resolve('dist-win/mirror-native-failed.png')}).catch(()=>{});console.error('MIRROR_NATIVE_DIAGNOSTIC',JSON.stringify({mode,errors,network,dialogs:await page.locator('[role=dialog]').count()}));throw e;}
finally{await Promise.all(peers.map(p=>p.close().catch(()=>{})));await native.close();}
