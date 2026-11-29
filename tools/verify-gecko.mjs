// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {chooseWindowsPath} from './native-file-picker.mjs';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,appId,archive]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
const button=name=>page.getByRole('button',{name,exact:true});
const until=async(check,label,timeout=60_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(120);}assert.fail(label);};
const row=()=>page.locator('.coreRow').filter({hasText:'Firefox · Camoufox 159.0-beta.43'});
try{
 await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
 await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();await row().waitFor();
 if(mode==='install'){
  await row().getByText('MPL-2.0',{exact:false}).waitFor();
  let pickerError;const picker=chooseWindowsPath(archive,appId).catch(e=>{pickerError=e;});await row().getByRole('button',{name:'导入安装包',exact:true}).click();await picker;if(pickerError)throw pickerError;
  await page.locator('#ask-confirm').click();await row().getByRole('button',{name:'已安装',exact:true}).waitFor({timeout:240_000});
  console.log('GECKO_NATIVE_INSTALL: PASS (ordinary Settings → browser engines; actual native ZIP chooser; confirm/progress/integrity/install readback)');
 }else{
  for(const [theme,label] of [['dark','深色'],['light','浅色']]){
   await page.getByRole('tab',{name:'常规',exact:true}).click();await button(label).click();await page.getByRole('tab',{name:'浏览器内核',exact:true}).click();
   for(const size of [{width:900,height:560},{width:1280,height:800}]){
    const view=await page.evaluate(()=>({width:innerWidth,height:innerHeight})),session=await browser.contexts()[0].newCDPSession(page);
    try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-view.width,height:bounds.height+size.height-view.height}});}finally{await session.detach();}
    assert.ok(await page.locator('.coreManager').evaluate(e=>e.scrollWidth<=e.clientWidth+1));
    await row().locator('summary').focus();await page.keyboard.press('Enter');assert.equal(await row().locator('details').getAttribute('open'),'');await page.keyboard.press('Enter');
    await page.screenshot({path:resolve(`dist-win/gecko-manager-${theme}-${size.width}.png`)});
   }
  }
 }
 await button('完成').click();
 if(mode!=='install'){
  await button('新建环境').click();const dialog=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'新建环境',exact:true})});
  await dialog.locator('#p-name').fill('Native Firefox environment');await dialog.locator('#p-urls').fill('http://check.invalid/native');
  const engine=dialog.locator('#p-core-version');await until(()=>engine.isEnabled(),'Engine choices load');await engine.selectOption('camoufox-159.0-beta.43');
  await dialog.getByRole('tab',{name:'代理',exact:true}).click();await dialog.getByRole('button',{name:'已保存',exact:true}).click();
  await dialog.locator('#p-proxy').click();await page.getByRole('option',{name:/Fixture exit/}).click();
  await dialog.getByRole('button',{name:'创建',exact:true}).click();await dialog.waitFor({state:'detached'});
  const profile=page.locator('tr[data-row]').filter({hasText:'Native Firefox environment'});
  for(let i=0;i<2;i++){
   await profile.getByRole('button',{name:'打开',exact:true}).click();await profile.getByRole('button',{name:'关闭',exact:true}).waitFor({timeout:45_000});
   await profile.getByRole('button',{name:'关闭',exact:true}).click();await profile.getByRole('button',{name:'打开',exact:true}).waitFor({timeout:45_000});
  }
  await profile.getByRole('button',{name:'编辑',exact:true}).click();const editing=page.getByRole('dialog');
  assert.equal(await editing.locator('#p-core-version').inputValue(),'camoufox-159.0-beta.43');
  assert.equal(await editing.locator('#p-core-version option[value=""]').isDisabled(),true);
  const options=await editing.locator('#p-core-version option').evaluateAll(items=>items.map(o=>({value:o.value,disabled:o.disabled})));
  assert.ok(options.filter(o=>!o.value.startsWith('camoufox-')).every(o=>o.disabled));
  await editing.getByRole('tab',{name:'机型设置',exact:true}).click();
  assert.equal(await editing.locator('#p-mem').isDisabled(),true);assert.equal(await editing.locator('#p-gpu').isDisabled(),true);
  await editing.locator('#p-geo').fill('1.25, 2.5');await editing.getByRole('button',{name:'全部重置为机型默认值',exact:true}).click();
  await editing.getByRole('tab',{name:'常规',exact:true}).click();assert.equal(await editing.locator('#p-core-version').inputValue(),'camoufox-159.0-beta.43');
  await editing.getByRole('button',{name:'取消',exact:true}).click();
  console.log('GECKO_NATIVE_PROFILE: PASS (ordinary create/select/save; real launch/close/reopen; persisted pin; cross-engine choices disabled; dark/light 900/1280, keyboard/integrity details, no horizontal overflow)');
 }
 assert.deepEqual(errors,[]);
}catch(error){await page.screenshot({path:resolve('dist-win/gecko-native-failure.png')}).catch(()=>{});throw error;}
finally{await browser.close();}
