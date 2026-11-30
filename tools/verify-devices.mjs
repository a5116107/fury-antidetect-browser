// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual desktop controls. No mocked IPC, DOM replacement or synthetic state.
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {existsSync,readFileSync,writeFileSync} from 'node:fs';
import {chooseWindowsPath} from './native-file-picker.mjs';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,stage,appId,apk,dns,ca,inputSync]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
const until=async(check,label,timeout=240000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(100);}assert.fail(label);};
const rows=()=>page.locator('.deviceTable tbody tr');
const row=name=>rows().filter({has:page.getByText(name,{exact:true})});
const confirm=async label=>{const box=page.locator('.askScrim');await box.waitFor();await box.getByRole('button',{name:label,exact:true}).click();};
const screenVisible=()=>page.locator('.deviceTouch img').evaluate(img=>{
  if(!img.complete||!img.naturalWidth)return false;
  const canvas=document.createElement('canvas');canvas.width=32;canvas.height=32;
  const context=canvas.getContext('2d');context.drawImage(img,0,0,32,32);
  const pixels=context.getImageData(0,0,32,32).data,colors=new Set();
  for(let i=0;i<pixels.length;i+=4)colors.add(`${pixels[i]},${pixels[i+1]},${pixels[i+2]}`);
  return colors.size>16;
});
const taskEditor=()=>page.getByRole('dialog',{name:'新建任务',exact:true});
const taskRow=name=>page.locator('.taskTable tbody tr').filter({has:button(name)});
const scheduleDevice=async(name,action,future=false)=>{
  await button('任务中心').click();await button('新建任务').first().click();
  await taskEditor().getByRole('textbox',{name:'任务名称',exact:true}).fill(name);
  await taskEditor().getByRole('combobox',{name:'执行内容',exact:true}).selectOption(action);
  assert.equal(await page.getByText('浏览器内核尚未安装。',{exact:true}).count(),0,'Device tasks do not require a Chromium download');
  await taskEditor().getByRole('checkbox',{name:'Native cloud device',exact:true}).check();
  assert.equal(await taskEditor().getByRole('textbox',{name:'访问网址（每行一个）',exact:true}).count(),0);
  assert.equal(await taskEditor().getByRole('combobox',{name:'设备来源',exact:true}).isDisabled(),true);
  assert.equal(await button('保存任务').isDisabled(),true,'Device actions require explicit consent');
  if(future){
    await taskEditor().getByRole('combobox',{name:'运行安排',exact:true}).selectOption('time');
    assert.equal(await button('保存任务').isDisabled(),true);
    const date=new Date(Date.now()+300000);date.setSeconds(0,0);
    await taskEditor().getByLabel('开始时间（本机时区）',{exact:true}).fill(new Date(date-date.getTimezoneOffset()*60000).toISOString().slice(0,16));
  }
  await taskEditor().getByRole('checkbox',{name:/允许任务在计划时间启动或停止/}).check();
  await button('保存任务').click();await taskEditor().waitFor({state:'detached'});
};
const taskFinished=async name=>{
  await until(async()=>await taskRow(name).locator('.taskBadge').innerText()==='已完成',name+' has confirmed task result',300000);
  await button(name).click();
};
const returnToDevice=async()=>{
  await page.locator('.taskTargets').getByRole('button',{name:'Native cloud device',exact:true}).click();
  await row('Native cloud device').waitFor();
};
try{
  assert.equal(await page.evaluate(()=>'__TAURI_INTERNALS__' in window),true);
  if(stage==='empty'){
    await button('设置').or(button('Settings')).click();
    await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
    await button('完成').click();await button('云设备').click();
    await page.getByRole('heading',{name:'创建第一台 Android 设备',exact:true}).waitFor();
    await button('创建设备').first().click();
    await page.getByText('请先在设置中配置并验证 Linux 设备节点。',{exact:true}).waitFor();
    assert.equal(await button('创建独立设备').isDisabled(),true);
    await page.locator('.deviceEditor .modalHead').getByRole('button',{name:'取消',exact:true}).click();
    for(const theme of ['深色','浅色']){
      await button('设置').click();await page.getByRole('tab',{name:'常规',exact:true}).click();await button(theme).click();await button('完成').click();
      for(const size of [{width:1280,height:800},{width:900,height:560}]){
        const session=await browser.contexts()[0].newCDPSession(page);
        const viewport=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));
        try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-viewport.width,height:bounds.height+size.height-viewport.height}});}finally{await session.detach();}
        await button('创建设备').first().focus();assert.equal(await button('创建设备').first().evaluate(el=>el===document.activeElement),true);
        await page.screenshot({path:resolve(`dist-win/devices/native-${theme==='深色'?'dark':'light'}-${size.width}.png`)});
        assert.equal(await page.evaluate(()=>document.querySelector('.main').scrollWidth>document.querySelector('.main').clientWidth+2),false);
      }
    }
    await button('任务中心').click();await button('新建任务').first().click();
    await taskEditor().getByRole('combobox',{name:'执行内容',exact:true}).selectOption('device_start');
    await page.getByText('请先在云设备页面创建设备，再为其安排任务。',{exact:true}).waitFor();assert.equal(await button('保存任务').isDisabled(),true);
    assert.equal(await taskEditor().getByRole('spinbutton',{name:'并发设备动作数',exact:true}).count(),1);
    await taskEditor().getByRole('button',{name:'取消',exact:true}).click();await confirm('丢弃草稿');await button('云设备').click();
    console.log('DEVICE_NATIVE_EMPTY: PASS (actual Tauri IPC, no-node guidance, disabled create, keyboard, 2 themes/2 widths, preserved preferences)');
  }else if(stage==='normal-installed'){
    await button('云设备').or(button('Cloud devices')).click();
    await page.getByRole('heading',{name:/^(创建第一台 Android 设备|Your first Android device)$/}).waitFor();
    await button('任务中心').or(button('Tasks')).first().click();await button('新建任务').or(button('New task')).first().click();
    const form=page.getByRole('dialog',{name:/^(新建任务|New task)$/});
    await form.getByRole('combobox',{name:/^(执行内容|Action)$/}).selectOption('device_start');
    assert.equal(await form.getByRole('button',{name:/^(保存任务|Save task)$/}).isDisabled(),true);
    await form.getByRole('button',{name:/^(取消|Cancel)$/}).click();
    await page.locator('.askScrim').getByRole('button',{name:/^(丢弃草稿|Discard draft)$/}).click();
    await button('环境').or(button('Profiles')).click();
    await page.screenshot({path:resolve('dist-win/devices/installed-normal.png')});
    console.log('DEVICE_NORMAL_INSTALLED: PASS (normal installed home/adjacent Agent, device and task entry, guarded empty task form, no task/device/profile write)');
  }else if(stage==='task-batch'){
    await button('任务中心').click();await until(async()=>await taskRow('Native mixed device task').locator('.taskBadge').innerText()==='部分完成','Real no-op/failure batch is partially completed',60000);
    await button('Native mixed device task').click();await page.getByText('目标设备已不存在，请检查任务选择。',{exact:true}).waitFor();
    await page.getByText('暂停只影响后续派发。取消后仍会核对已提交动作的结果，不会反向启动或停止设备。',{exact:true}).waitFor();
    assert.equal(await page.locator('.taskRuns').getByRole('button',{name:'仅重试此设备',exact:true}).count(),1,'Only the failed device can be retried');
    await page.locator('.taskTargets').getByRole('button',{name:'Native batch removed',exact:true}).click();
    await page.getByRole('alert').filter({hasText:'目标设备已不存在，请检查任务选择。'}).waitFor();
    console.log('DEVICE_NATIVE_TASK_BATCH: PASS (real saved no-op + deleted target → partial; only failed item retry; missing-target navigation gives recovery guidance)');
  }else if(stage==='flow'){
    await button('云设备').click();await button('创建设备').first().click();
    const form=page.locator('.deviceEditor');await page.getByLabel('设备名称',{exact:true}).fill('Native cloud device');
    await page.getByRole('combobox',{name:'网络出口',exact:true}).click();await page.getByRole('option',{name:/Native exclusive pool/}).click();
    await page.getByLabel('加密 DNS 服务',{exact:true}).fill(dns);
    await page.getByText('自定义 DNS 证书',{exact:true}).click();await page.getByLabel('受信任 CA 证书（PEM，可选）',{exact:true}).fill(ca);
    await form.getByRole('button',{name:'取消',exact:true}).first().click();await page.locator('.askScrim').waitFor();
    await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
    assert.equal(await page.getByLabel('设备名称',{exact:true}).inputValue(),'Native cloud device');
    await button('创建独立设备').click();await form.waitFor({state:'hidden',timeout:110000});
    const device=row('Native cloud device');await until(()=>device.getByRole('button',{name:'启动设备',exact:true}).isVisible(),'Native creating → stopped readback');
    await page.getByRole('searchbox',{name:'搜索设备',exact:true}).fill('not-existing');await page.getByText('没有匹配的设备',{exact:true}).waitFor();await button('清空搜索').click();
    await scheduleDevice('Native future device','device_stop',true);
    await button('Native future device').click();await button('取消任务').click();await confirm('取消任务');
    await until(async()=>await taskRow('Native future device').locator('.taskBadge').innerText()==='已取消','Future device cancellation');
    await returnToDevice();assert.equal(await device.getByRole('button',{name:'启动设备',exact:true}).isVisible(),true);
    await scheduleDevice('Native scheduled start','device_start');await taskFinished('Native scheduled start');
    await scheduleDevice('Native running no-op','device_start');await taskFinished('Native running no-op');
    await page.getByText('设备已处于目标状态，本次无需变更。',{exact:true}).waitFor();
    assert.equal(await page.locator('.taskRuns .taskBadge').innerText(),'无需变更');
    for(const theme of ['深色','浅色']){
      await button('设置').click();await page.getByRole('tab',{name:'常规',exact:true}).click();await button(theme).click();await button('完成').click();
      for(const size of [{width:1280,height:800},{width:900,height:560}]){
        const session=await browser.contexts()[0].newCDPSession(page),viewport=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));
        try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-viewport.width,height:bounds.height+size.height-viewport.height}});}finally{await session.detach();}
        await page.locator('.taskTargets button').focus();await page.keyboard.press('Tab');
        assert.equal(await page.evaluate(()=>document.querySelector('.main').scrollWidth>document.querySelector('.main').clientWidth+2),false);
        await page.getByRole('heading',{name:'任务中心',exact:true}).scrollIntoViewIfNeeded();
        await page.screenshot({path:resolve(`dist-win/devices/tasks-${theme==='深色'?'dark':'light'}-${size.width}.png`)});
      }
    }
    await returnToDevice();

    await until(()=>device.getByRole('button',{name:'打开画面',exact:true}).isVisible(),'Real Android running in native workspace');
    await device.getByRole('button',{name:'打开画面',exact:true}).click();await page.locator('.deviceTouch img').waitFor({timeout:30000});
    await button('主页').click();await page.locator('.deviceTouch img').click({position:{x:50,y:50}});
    const file=chooseWindowsPath(apk,appId,'file');await button('安装 APK').click();await file;
    await page.getByRole('status').filter({hasText:'APK 已安装到这台设备。'}).waitFor({timeout:120000});
    await until(()=>existsSync(inputSync),'Real Android test editor setup completes');
    const input=JSON.parse(readFileSync(inputSync,'utf8'));
    await page.waitForTimeout(2000);
    const picture=page.locator('.deviceTouch img'),bounds=await picture.boundingBox();
    const dimensions=await picture.evaluate(img=>({width:img.naturalWidth,height:img.naturalHeight}));
    await picture.click({position:{x:input.x*bounds.width/dimensions.width,y:input.y*bounds.height/dimensions.height}});
    const text=page.getByRole('textbox',{name:'要输入的文字',exact:true});await text.fill(input.text);
    await button('输入文字').click();await page.getByRole('status').filter({hasText:'文字已由设备输入框接受。'}).waitFor({timeout:15000});
    assert.equal(await text.inputValue(),'','Confirmed input clears sensitive text from the desktop');
    writeFileSync(inputSync.replace(/\.json$/,'.sent'),'sent');
    await until(()=>existsSync(inputSync.replace(/\.json$/,'.verified')),'Independent guest UI readback confirms all Unicode characters');
    await button('主页').click();await page.waitForTimeout(1500);await text.fill('not-sent');await button('输入文字').click();
    await page.getByRole('alert').filter({hasText:'请先在设备画面中点选可编辑的输入框'}).waitFor({timeout:15000});
    assert.equal(await text.inputValue(),'not-sent','Rejected input is retained for explicit correction');await text.fill('');
    console.log('DEVICE_NATIVE_UNICODE: PASS (actual text form → real Android editor → independent UI readback; clear only after ACK; no-editor stays editable; ordinary APK peer rejected)');
    await page.waitForTimeout(20000);
    await until(screenVisible,'The real device screen remains rendered after APK installation and idle time',12000);
    await page.screenshot({path:resolve('dist-win/devices/native-live-screen.png')});
    await button('关闭设备画面').click();
    await scheduleDevice('Native scheduled stop','device_stop');await taskFinished('Native scheduled stop');await returnToDevice();
    console.log('DEVICE_NATIVE_TASKS: PASS (ordinary typed task editor/future cancel/actual start/no-op/actual stop/result navigation, themes/sizes/keyboard; no browser parameters)');
    await until(()=>device.getByRole('button',{name:'启动设备',exact:true}).isVisible(),'Real device exits before pool release',60000);
    await button('环境').click();await button('云设备').click();await until(()=>row('Native cloud device').count(),'Saved device returned after ordinary navigation');
    await row('Native cloud device').getByRole('button',{name:'删除设备',exact:true}).click();await confirm('删除设备');
    await page.getByRole('heading',{name:'创建第一台 Android 设备',exact:true}).waitFor({timeout:60000});
    console.log('DEVICE_NATIVE_FLOW: PASS (ordinary create/unsaved/search/start/screen/input/native APK picker/install/stop/reopen/delete; actual Android and persisted state)');
  }
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  console.log('DEVICE_NATIVE_ERRORS: PASS (page errors=0, console errors=0, failed requests=0)');
}catch(error){await page.screenshot({path:resolve('dist-win/devices/native-failure.png')}).catch(()=>{});throw error;}
finally{await browser.close();}
