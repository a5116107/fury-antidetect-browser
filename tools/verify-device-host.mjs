// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,distribution]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
const button=name=>page.getByRole('button',{name,exact:true});
const tab=name=>page.getByRole('tab',{name,exact:true});
const field=()=>page.getByRole('textbox',{name:'Android 运行目录',exact:true});
const until=async(check,label,timeout=90_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(120);}assert.fail(label);};
const open=async()=>{
  await button('设置').or(button('Settings')).click();
  await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
  await tab('设备节点').click();await field().waitFor();
  await until(()=>button('刷新节点').isEnabled(),'Node discovery completes');
};
try{
  await open();
  assert.equal(await page.evaluate(()=>'__TAURI_INTERNALS__' in window),true);
  await page.getByRole('combobox',{name:'Linux 节点',exact:true}).click();
  await page.getByRole('option',{name:distribution,exact:true}).click();
  await field().fill('/fury-owned-missing-runtime');
  await button('检查节点').click();
  assert.equal(await button('完成').isDisabled(),true,'Checks prevent closing or losing pending state');
  await page.getByRole('heading',{name:'需要处理',exact:true}).waitFor({timeout:90_000});
  await page.screenshot({path:resolve('dist-win/device-host/action-required.png')});
  assert.equal(await button('保存已验证节点').isDisabled(),true,'Missing runtime never enables save');
  await field().fill('relative');await button('检查节点').click();
  await page.getByRole('alert').filter({hasText:'Linux 绝对路径'}).waitFor();
  await field().fill('');
  await tab('常规').click();await page.locator('.askScrim').waitFor();
  await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
  assert.equal(await tab('设备节点').getAttribute('aria-selected'),'true');
  await button('检查节点').focus();await page.keyboard.press('Enter');
  await page.getByRole('heading',{name:'节点检查通过',exact:true}).waitFor({timeout:90_000});
  assert.equal(await page.locator('.deviceHostChecks li').count(),7);
  await button('保存已验证节点').click();
  await page.getByRole('status').filter({hasText:'节点已保存'}).waitFor({timeout:90_000});
  const path=await field().inputValue();assert.ok(path.startsWith('/'));
  await button('完成').click();await open();
  assert.equal(await field().inputValue(),path,'Actual saved folder read back after closing and reopening');
  await button('检查节点').click();
  await page.getByRole('heading',{name:'节点检查通过',exact:true}).waitFor({timeout:90_000});
  await button('完成').click();
  for(const theme of ['深色','浅色']){
    await button('设置').click();await tab('常规').click();await button(theme).click();await tab('设备节点').click();
    await field().waitFor();await until(()=>button('刷新节点').isEnabled(),'Reload completes');
    await button('检查节点').click();
    await page.getByRole('heading',{name:'节点检查通过',exact:true}).waitFor({timeout:90_000});
    for(const size of [{width:1280,height:800},{width:900,height:560}]){
      const viewport=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));
      const session=await browser.contexts()[0].newCDPSession(page);
      try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');
        await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-viewport.width,height:bounds.height+size.height-viewport.height}});
      }finally{await session.detach();}
      await page.waitForTimeout(150);
      const overflow=await page.evaluate(()=>[...document.querySelectorAll('.modal,.settings,.deviceHostSettings,.networkCard')].some(el=>el.scrollWidth>el.clientWidth+2));
      assert.equal(overflow,false,'No horizontal overflow');
      assert.ok(await tab('合作伙伴').isVisible(),'All settings tabs remain accessible at minimum width');
      await button('检查节点').focus();assert.equal(await button('检查节点').evaluate(el=>el===document.activeElement),true);
      await page.screenshot({path:resolve(`dist-win/device-host/${theme==='深色'?'dark':'light'}-${size.width}.png`)});
    }
    await button('完成').click();
  }
  assert.deepEqual(errors,[]);
  console.log('DEVICE_HOST_NATIVE_UI: PASS (actual IPC/WSL; invalid and missing states; keyboard; busy/unsaved guards; check/save/reopen; 2 themes/2 sizes; page errors=0)');
}catch(error){await page.screenshot({path:resolve('dist-win/device-host/failure.png')}).catch(()=>{});throw error;}
finally{await browser.close();}
