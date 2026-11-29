// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {chooseWindowsPath} from './native-file-picker.mjs';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,appId,directory,archive,copyName]=process.argv.slice(2);
const browser=await chromium.connectOverCDP(endpoint);
const page=browser.contexts()[0].pages()[0],errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
const until=async(check,label,ms=90000)=>{const end=Date.now()+ms;while(Date.now()<end){if(await check())return;await page.waitForTimeout(100)}assert.fail(label)};
const data=async()=>{if(!await page.getByRole('tab',{name:'数据',exact:true}).count())await button('设置').click();await page.getByRole('tab',{name:'数据',exact:true}).click();await page.locator('.backupSettings h2').waitFor();await until(async()=>!await page.getByText('正在读取备份状态…',{exact:true}).count(),'Backup status loaded')};
const pick=async(kind,path,label)=>{const action=chooseWindowsPath(path,appId,kind);await button(label).click();return await action};
const terminal=async label=>{await page.getByRole('heading',{name:label,exact:true}).waitFor({timeout:90000});await until(async()=>await button('完成').isEnabled(),'Settings remains usable')};
try {
 await page.waitForLoadState('domcontentloaded');assert.ok(await page.evaluate(()=>!!window.__TAURI_INTERNALS__));
 if(mode==='startup'){
   const results=await page.evaluate(()=>Promise.all(Array.from({length:32},()=>window.__TAURI_INTERNALS__.invoke('shell_state'))));
   assert.equal(results.length,32);assert.ok(results.every(s=>s.mode==='local'));
   console.log('AGENT_STARTUP_NATIVE: PASS (actual packaged desktop cold start; 32 parallel shell requests return normally)');
 }else if(mode==='flow'){
   if(await page.getByRole('tab',{name:'数据',exact:true}).count())await button('完成').click();
   await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');
   await page.getByRole('tab',{name:'数据',exact:true}).click();
   await pick('cancel',null,'选择文件夹…');assert.equal(await page.locator('#backup-directory').inputValue(),directory);
   const folder=await pick('folder',directory,'选择文件夹…');assert.equal(folder,directory,'Native directory chooser selected the expected path');
   await until(async()=>await page.locator('#backup-directory').inputValue()===directory,'Native folder selected');
   assert.equal(await page.locator('#backup-password').getAttribute('type'),'password');
   await page.locator('#backup-password').fill('short');await page.locator('#backup-confirm').fill('short');assert.equal(await button('开始备份').isEnabled(),false);
   const password='fixture manual recovery passphrase';
   await page.locator('#backup-password').fill(password);await page.locator('#backup-confirm').fill('different');await page.getByText('两次输入的口令不一致。',{exact:true}).waitFor();
   await page.locator('#backup-confirm').fill(password);await page.locator('#backup-password').focus();await page.keyboard.press('Tab');assert.equal(await page.locator('#backup-confirm').evaluate(e=>e===document.activeElement),true);
   await button('开始备份').click();await until(async()=>await page.locator('#backup-password').inputValue()==='','Accepted request clears passphrase');
   await button('完成').click();await data();await terminal('备份已创建并完成校验');
   await page.locator('#backup-password').fill(password);await page.locator('#backup-confirm').fill(password);await button('开始备份').click();
   await button('取消操作').waitFor();await button('取消操作').click();await terminal('已取消，现有数据未改动');
   await button('校验备份').click();const selected=await pick('file',archive,'选择备份文件…');assert.equal(selected,archive,'Native file chooser selected the expected archive');
   await until(async()=>await page.locator('#backup-archive').inputValue()===archive,'Native file selected');
   await page.locator('#backup-password').fill('incorrect fixture password');await button('开始校验').click();await terminal('操作未完成');
   await page.getByText('口令不正确，或备份已损坏、不完整。请核对文件与口令后重试。',{exact:true}).waitFor();
   await page.locator('#backup-password').fill(password);await button('开始校验').click();await terminal('备份完整性校验通过');
   await button('恢复独立副本').click();await page.locator('#backup-copy-name').fill('../outside');assert.equal(await button('创建恢复副本').isEnabled(),false);
   await page.locator('#backup-copy-name').fill(copyName);await page.locator('#backup-password').fill(password);
   await button('创建恢复副本').click();await page.locator('#ask-confirm').click();await terminal('独立工作区已创建');
   await button('打开独立副本').click();await page.getByText('已在新窗口打开独立副本，当前工作区保持不变。',{exact:true}).waitFor();
   console.log('MANUAL_BACKUP_NATIVE_FLOW: PASS (native chooser and cancel; masked/validated input; keyboard; cancellation; wrong-pass retry; full recovery; independent window)');
 }else{
   await data();const theme=mode.includes('light')?'浅色':'深色';
   await page.getByRole('tab',{name:'常规',exact:true}).click();await button(theme).click();await page.getByRole('tab',{name:'数据',exact:true}).click();
   await until(async()=>!await page.getByText('正在读取备份状态…',{exact:true}).count(),'Visual capture waits for the actual status');
   const g=await page.locator('.backupSettings').evaluate(e=>{const r=e.getBoundingClientRect();return [r.left,r.right,document.documentElement.scrollWidth>innerWidth+1]});
   assert.ok(g[0]>=0&&g[1]<=await page.evaluate(()=>innerWidth)+1&&!g[2]);
   await page.screenshot({path:resolve('dist-win/backup-full-'+mode+'.png')});
   await page.keyboard.press('Escape');await page.locator('.modal').waitFor({state:'detached'});assert.equal(await button('设置').evaluate(e=>e===document.activeElement),true);
   console.log('MANUAL_BACKUP_NATIVE_VISUAL: PASS ('+mode+'; dark/light; minimum/wide; keyboard; no overflow)');
 }
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
}finally{await browser.close()}
