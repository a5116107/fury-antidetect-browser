// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {readFileSync,writeFileSync,existsSync} from 'node:fs';
import {execFileSync} from 'node:child_process';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,url]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
const editor=()=>page.getByRole('dialog',{name:'编辑流程',exact:true});
const until=async(check,label,timeout=60_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(100);}assert.fail(label);};
const overflow=async()=>{const bad=await page.evaluate(()=>[...document.querySelectorAll('.wfEditor,.wfCanvas,.wfInspector,.wfRun,.wfStudio,.taskEditor,.taskEditorBody,.taskWorkspace')].filter(e=>e.getClientRects().length&&e.scrollWidth>e.clientWidth+2).map(e=>e.className));assert.deepEqual(bad,[],'No horizontal scrolling inside workflow surfaces');};
try{
 await page.waitForFunction(()=>!!window.__TAURI_INTERNALS__,undefined,{timeout:30_000});await page.waitForLoadState('domcontentloaded');assert.ok(await page.evaluate(()=>!!window.__TAURI_INTERNALS__));
 if(mode.startsWith('triggers')){
  const expected=readFileSync(resolve('desktop/dist/index.html'),'utf8').match(/src="([^"]+\.js)"/)[1];assert.equal(new URL(await page.locator('script[type=module]').getAttribute('src'),page.url()).pathname,expected,'Native WebView loads the final frontend entry');
  const farms=()=>page.evaluate(()=>window.__TAURI_INTERNALS__.invoke('farm_list'));
  const task=async title=>(await farms()).farms.find(t=>t.spec.name===title);
  await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(mode.includes('light')?'浅色':'深色').click();await button('完成').click();await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('任务').click();
  const create=async(title,kind)=>{
   await button('新建任务').first().click();const form=page.getByRole('dialog',{name:'新建任务',exact:true});await form.getByRole('textbox',{name:'任务名称',exact:true}).fill(title);await form.getByRole('combobox',{name:'执行内容',exact:true}).selectOption('workflow');
   const flow=await page.evaluate(kind=>window.__TAURI_INTERNALS__.invoke('workflows',{action:'list',params:{}}).then(r=>r.items.find(d=>d.name==='Native trigger '+(kind==='interval'?'JavaScript':'Python'))),kind);
   await form.getByRole('combobox',{name:'选择流程',exact:true}).selectOption(flow.id);await form.getByRole('checkbox',{name:'Script environment',exact:true}).check();await form.getByRole('combobox',{name:'运行安排',exact:true}).selectOption(kind);
   if(kind==='interval'){await form.getByRole('spinbutton',{name:'间隔（分钟）',exact:true}).fill('1');await form.getByRole('spinbutton',{name:'每个环境的计划次数',exact:true}).fill('2');await form.getByRole('spinbutton',{name:'间隔（分钟）',exact:true}).fill('0');assert.equal(await form.getByRole('button',{name:'保存任务',exact:true}).isDisabled(),true);await form.getByRole('spinbutton',{name:'间隔（分钟）',exact:true}).fill('1');}
   else{await form.getByRole('spinbutton',{name:'每个环境的打开触发上限',exact:true}).fill('2');assert.equal(await form.getByRole('checkbox',{name:'列表完成后关闭环境',exact:true}).count(),0);}
   await form.getByRole('checkbox',{name:/允许此任务/}).check();await form.getByRole('button',{name:'保存任务',exact:true}).click();await form.waitFor({state:'detached'});return task(title);
  };
  if(mode==='triggers'){
   let d=await create('原生间隔任务','interval');assert.equal(d.spec.trigger.every_minutes,1);assert.equal(d.spec.trigger.runs,2);
   await until(async()=>{const row=await task('原生间隔任务');return row.history.length===2&&row.history.every(r=>r.state==='done');},'Native interval two actual browser runs',100000);
   await button('原生间隔任务').click();await page.getByText('每 1 分钟 · 计划 2 次',{exact:true}).first().waitFor();
   d=await create('原生打开触发任务','on_open');assert.equal(d.spec.close_after,false);assert.equal(d.history.length,0);
   await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();const row=page.getByRole('row').filter({hasText:'Script environment'});await row.getByRole('button',{name:'启动并切换',exact:true}).click();
   await until(async()=>{const row=await task('原生打开触发任务');return row.history.length===1&&row.history[0].state==='done';},'Native on-open actual browser result');
   await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('任务').click();await button('原生打开触发任务').click();await button('暂停派发').click();await until(async()=>(await task('原生打开触发任务')).paused,'Native pause readback');await button('恢复派发').click();await button('取消任务').click();await page.locator('.askScrim #ask-confirm').click();await until(async()=>(await task('原生打开触发任务')).cancelled,'Native cancel readback');
   console.log('SCRIPT_TRIGGERS_WINDOWS_FLOW: PASS actual task controls create interval/open, invalid interval blocked, 2 actual browser slots, on-open result and pause/resume/cancel readback');
  }else{
   await button('新建任务').first().click();const form=page.getByRole('dialog',{name:'新建任务',exact:true});await form.getByRole('combobox',{name:'执行内容',exact:true}).selectOption('workflow');await form.getByRole('combobox',{name:'选择流程',exact:true}).waitFor();await form.getByRole('combobox',{name:'运行安排',exact:true}).selectOption('on_open');await form.getByRole('spinbutton',{name:'每个环境的打开触发上限',exact:true}).scrollIntoViewIfNeeded();await overflow();await page.screenshot({path:resolve('dist-win/script-'+mode+'.png')});await form.getByRole('spinbutton',{name:'每个环境的打开触发上限',exact:true}).focus();await page.keyboard.press('Escape');await page.locator('.askScrim #ask-confirm').click();await form.waitFor({state:'detached'});console.log('SCRIPT_TRIGGERS_VISUAL: PASS '+mode+' visible rules, keyboard, cancel and no horizontal overflow');
  }
 }else if(mode.startsWith('recovery-')){
  const call=(action,params={})=>page.evaluate(({action,params})=>window.__TAURI_INTERNALS__.invoke('workflows',{action,params}),{action,params});
  const list=()=>call('list');
  await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(mode.includes('-light')?'浅色':'深色').click();await button('完成').click();
  await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('流程').click();
  if(mode.startsWith('recovery-prepare-')||mode.startsWith('recovery-resume-')){
   const [,action,stage,lang]=mode.split('-'),language=lang==='js'?'JavaScript':'Python',title='恢复'+language+'-'+stage;
   const source=language==='JavaScript'?`async function main(c){await c.browser.navigate({url:c.inputs.url});console.log('Recovery ${stage}');return {result:await c.browser.read({selector:'h1'})};}`:`def main(c):\n    c['browser'].navigate({'url':c['inputs']['url']})\n    print('Recovery ${stage}')\n    return {'result':c['browser'].read({'selector':'h1'})}\n`;
   if(action==='prepare'){
    if(stage==='new')await page.locator('.wfTemplates button').filter({hasText:language+' 脚本'}).click();else await button('恢复'+language+'-new').click();
    await editor().getByRole('textbox',{name:'流程名称',exact:true}).fill(title);await editor().getByRole('textbox',{name:'脚本代码',exact:true}).fill(source);
    await until(async()=>{const rows=(await list()).recoveries;return rows.length===1&&rows[0].name===title;},'Encrypted unsaved recovery is written');
    await editor().getByText(/恢复点已保留于/).waitFor();assert.equal((await list()).items.some(d=>d.name===title),false,'Autosave never creates a formal workflow');
    console.log('WORKFLOW_RECOVERY_PREPARE: PASS '+language+' '+stage+' encrypted checkpoint persisted; ready for real manager/Agent kill');
   }else{
    const recovery=(await list()).recoveries.find(r=>r.name===title);assert.ok(recovery);
    assert.equal(recovery.state,stage==='new'?'new':'available');
    const previous=stage==='existing'?(await list()).items.find(d=>d.name==='恢复'+language+'-new'):null;
    const versions=JSON.stringify(previous?.versions??[]);
    const row=page.getByRole('listitem').filter({has:page.getByText(title,{exact:true})});await row.getByRole('button',{name:'查看并恢复',exact:true}).click();
    assert.equal(await editor().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);
    assert.equal(await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).isDisabled(),true,'Recovered edits never inherit runtime trust');
    await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();
    let saved=(await list()).items.find(d=>d.name===title);assert.equal(saved.draft.script.source,source);assert.ok(!saved.script_trust);assert.equal(JSON.stringify(saved.versions),versions);assert.equal((await list()).recoveries.length,0);
    const run=async()=>{
     await editor().getByRole('button',{name:'检查并信任',exact:true}).click();await page.getByRole('dialog',{name:'检查并信任',exact:true}).getByRole('button',{name:'信任此代码及解释器',exact:true}).click();
     await editor().getByRole('button',{name:'撤销信任',exact:true}).waitFor();await editor().getByRole('button',{name:'发布版本',exact:true}).click();await editor().getByText(/已发布第/).waitFor();await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).click();
     const task=page.getByRole('dialog',{name:'新建任务',exact:true});await task.getByRole('textbox',{name:'URL',exact:true}).fill(url+'/recovery-'+stage);await task.getByRole('checkbox',{name:'Script environment',exact:true}).check();await task.getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();await task.getByRole('button',{name:'保存任务',exact:true}).click();
     const result=page.getByRole('dialog',{name:'流程执行详情',exact:true});await result.getByText('已暂停在下一步之前',{exact:true}).waitFor({timeout:35_000});await result.getByRole('button',{name:'继续运行',exact:true}).click();await until(async()=>await result.locator('.wfRunHead>.taskBadge').innerText()==='已完成','Recovered script actual browser result');await result.getByText('Ready',{exact:true}).waitFor();await result.getByRole('button',{name:'关闭',exact:true}).click();await button('流程').click();
    };
    await run();
    if(stage==='existing'){
     await button(title).click();await editor().getByText('发布记录',{exact:true}).click();
     const before=(await list()).items.find(d=>d.id===saved.id),history=JSON.stringify(before.versions),old=before.versions[0].graph.script.source;
     const oldest=editor().locator('.wfVersionHistory li').last();await oldest.getByRole('button',{name:'用作草稿',exact:true}).click();await page.getByRole('dialog',{name:'用作草稿',exact:true}).getByRole('button',{name:'取消',exact:true}).click();assert.equal(await editor().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);
     await oldest.getByRole('button',{name:'用作草稿',exact:true}).click();await page.getByRole('dialog',{name:'用作草稿',exact:true}).getByRole('button',{name:'用作草稿',exact:true}).click();assert.equal(await editor().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),old);
     await editor().getByRole('button',{name:'撤销',exact:true}).click();assert.equal(await editor().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);await editor().getByRole('button',{name:'重做',exact:true}).click();
     await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();saved=(await list()).items.find(d=>d.id===saved.id);assert.ok(!saved.script_trust);assert.equal(JSON.stringify(saved.versions),history);await run();
    }
    console.log('WORKFLOW_RECOVERY_RESUME: PASS '+language+' '+stage+' after actual manager+Agent crash; explicit restore/save/retrust/publish/browser result;'+(stage==='existing'?' version cancel/confirm/undo/redo/history preserved':''));
   }
  }else if(mode==='recovery-conflicts'){
   const original=(await list()).items.find(d=>d.name==='恢复JavaScript-existing');await button(original.name).click();const notes=editor().getByRole('textbox',{name:'用途说明',exact:true});await notes.fill('Unsaved conflict input');await editor().getByText(/恢复点已保留于/).waitFor();
   await call('save',{id:original.id,revision:original.revision,name:original.name,notes:'Other window',graph:original.draft});await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByRole('alert').filter({hasText:'其他窗口已更改'}).waitFor();assert.equal(await notes.inputValue(),'Unsaved conflict input');
   await editor().getByRole('button',{name:'另存为新流程',exact:true}).click();await page.getByRole('dialog',{name:'另存为新流程',exact:true}).getByRole('button',{name:'另存为新流程',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();let rows=(await list()).items;assert.equal(rows.find(d=>d.id===original.id).notes,'Other window');assert.ok(rows.find(d=>d.id!==original.id&&d.notes==='Unsaved conflict input'));await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
   // Fill the actual encrypted recovery quota to exercise failed autosave and a real retry.
   for(const d of (await list()).recoveries)await call('recovery.discard',{id:d.id,revision:d.revision});
   for(let i=0;i<20;i++)await call('recovery.open',{document_id:'',base_revision:0,content:{name:'Quota '+i,notes:'',graph:{inputs:[],outputs:[],steps:[]}}});
   await page.locator('.wfTemplates button').filter({hasText:'Python 脚本'}).click();await editor().getByRole('textbox',{name:'流程名称',exact:true}).fill('Recovery quota retry');await editor().getByRole('textbox',{name:'脚本代码',exact:true}).fill('def main(c):\n    return {"result": 7}\n');await editor().getByRole('alert').filter({hasText:'恢复空间已满'}).waitFor();
   await editor().getByRole('button',{name:'管理恢复点',exact:true}).click();const manager=page.getByRole('dialog',{name:'管理恢复点',exact:true});await manager.getByRole('button',{name:'丢弃恢复点',exact:true}).first().click();await page.getByRole('dialog',{name:'丢弃恢复点',exact:true}).getByRole('button',{name:'丢弃恢复点',exact:true}).click();await manager.getByText('已保留 19 / 20 份恢复点',{exact:true}).waitFor();await manager.getByRole('button',{name:'完成',exact:true}).click();await editor().getByText(/恢复点已保留于/).waitFor();
   await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
   for(const item of (await list()).recoveries)await call('recovery.discard',{id:item.id,revision:item.revision});
   // A deleted original recovers only as a new, untrusted document.
   const target=(await list()).items.find(d=>d.name==='Recovery quota retry');await button(target.name).click();await editor().getByRole('textbox',{name:'用途说明',exact:true}).fill('Deleted original input');await editor().getByText(/恢复点已保留于/).waitFor();await call('delete',{id:target.id,revision:target.revision});await page.reload();await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('流程').click();await page.getByText('原流程已删除，恢复时另存独立副本',{exact:true}).waitFor();await button('查看并恢复').click();await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();const copy=(await list()).items.find(d=>d.name===target.name);assert.notEqual(copy.id,target.id);assert.equal(copy.notes,'Deleted original input');assert.ok(!copy.script_trust);
   // A copied recovery returns to ordinary same-document editing after the first save.
   await editor().getByRole('textbox',{name:'用途说明',exact:true}).fill('Copy second edit');await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).waitFor();assert.equal((await list()).items.filter(d=>d.name===target.name).length,1);await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
   console.log('WORKFLOW_RECOVERY_CONFLICTS: PASS actual concurrent revision failure preserves input; explicit independent copy; actual quota autosave failure/retry; deleted original isolated copy; second save updates same copy');
  }else if(mode.startsWith('recovery-visual-')){
   await button('恢复Python-existing').click();const notes=editor().getByRole('textbox',{name:'用途说明',exact:true});await notes.fill('Visual unsaved recovery');await editor().getByText(/恢复点已保留于/).waitFor();await overflow();await page.screenshot({path:resolve('dist-win/workflows-'+mode+'.png')});await page.keyboard.press('Escape');await editor().getByRole('button',{name:'继续编辑',exact:true}).click();await until(()=>notes.evaluate(e=>e===document.activeElement),'Recovery keeps keyboard focus');await page.keyboard.press('Escape');await editor().getByRole('button',{name:'放弃更改',exact:true}).click();await editor().waitFor({state:'detached'});assert.equal((await list()).recoveries.length,0);console.log('WORKFLOW_RECOVERY_VISUAL: PASS '+mode+' current controls/theme/focus/discard/overflow');
  }
 }else if(mode==='files'){
  const home=process.env.FURY_SCRIPT_FILES_HOME;assert.ok(home);
  const picker=(title,path,cancel=false)=>console.log(execFileSync('powershell',['-NoProfile','-NonInteractive','-Command',readFileSync(resolve('tools/verify-cookie-export-dialog.ps1'),'utf8')],{env:{...process.env,FURY_NATIVE_DIALOG_TITLE:title,FURY_NATIVE_FILE_HOME:home,FURY_NATIVE_SAVE_PATH:path,FURY_NATIVE_SAVE_CANCEL:cancel?'1':'0'},windowsHide:true,timeout:25000,encoding:'utf8'}).trim());
  await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('流程').click();
  const preview=()=>page.getByRole('dialog',{name:'检查导入的流程',exact:true});
  const file=join(home,'导入样本.js'),source=`async function main(c){await c.browser.navigate({url:${JSON.stringify(url+'/files')}});return {result:await c.browser.read({selector:'h1'})};}`;
  writeFileSync(file,source,'utf8');
  await button('导入文件').click();picker('Import workflow or script',file,true);assert.equal(await preview().count(),0);
  await button('导入文件').click();picker('Import workflow or script',file);await preview().waitFor();assert.equal(await preview().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);
  assert.equal(await preview().getByRole('button',{name:'检查并信任',exact:true}).isDisabled(),true);
  await page.keyboard.press('Escape');await preview().getByRole('button',{name:'放弃更改',exact:true}).click();assert.equal(await button('导入样本').count(),0,'Preview cancellation creates no library record');
  for(const [name,text] of [['broken.json','{'],['large.json','x'.repeat(98_305)],['forged.json',JSON.stringify({format:'fury.workflow',version:1,name:'Forged',notes:'',graph:{inputs:[],outputs:[],steps:[]},script_trust:{runtime:{path:'PRIVATE_LOCAL_RUNTIME'}}})]]){
   const path=join(home,name);writeFileSync(path,text);await button('导入文件').click();picker('Import workflow or script',path);await page.getByRole('alert').waitFor();assert.equal(await preview().count(),0);
  }
  for(const language of ['JavaScript','Python']){
   const ext=language==='JavaScript'?'js':'py',path=join(home,'原生'+language+'脚本.'+ext);
   const source=language==='JavaScript'?`async function main(c){await c.browser.navigate({url:${JSON.stringify(url+'/file-js')}});return {result:await c.browser.read({selector:'h1'})};}`:`def main(c):\n    c['browser'].navigate({'url':${JSON.stringify(url+'/file-py')}})\n    return {'result':c['browser'].read({'selector':'h1'})}\n`;
   writeFileSync(path,source,'utf8');await button('导入文件').click();picker('Import workflow or script',path);await preview().waitFor();
   await preview().getByRole('textbox',{name:'返回字段名称',exact:true}).fill('result');await preview().getByRole('button',{name:'导入为新草稿',exact:true}).click();await editor().waitFor();
   assert.equal(await editor().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);await editor().getByRole('button',{name:'检查并信任',exact:true}).click();
   await page.getByRole('dialog',{name:'检查并信任',exact:true}).getByRole('button',{name:'信任此代码及解释器',exact:true}).click();await editor().getByRole('button',{name:'撤销信任',exact:true}).waitFor();
   await editor().getByRole('button',{name:'发布版本',exact:true}).click();await editor().getByText('已发布第 1 版',{exact:true}).waitFor();await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).click();
   const task=page.getByRole('dialog',{name:'新建任务',exact:true});await task.getByRole('checkbox',{name:'Script environment',exact:true}).check();await task.getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();await task.getByRole('button',{name:'保存任务',exact:true}).click();
   const run=page.getByRole('dialog',{name:'流程执行详情',exact:true});await run.getByText('已暂停在下一步之前',{exact:true}).waitFor({timeout:30_000});await run.getByRole('button',{name:'继续运行',exact:true}).click();await until(async()=>await run.locator('.wfRunHead>.taskBadge').innerText()==='已完成','Imported actual script returns');await run.getByText('Ready',{exact:true}).waitFor();await run.getByRole('button',{name:'关闭',exact:true}).click();await button('流程').click();
   const row=page.getByRole('row').filter({has:button('原生'+language+'脚本')});await row.getByRole('button',{name:'导出文件',exact:true}).click();
   const exp=page.getByRole('dialog',{name:'导出文件',exact:true});await exp.waitFor();await exp.getByRole('button',{name:'选择保存位置',exact:true}).click();picker('Export workflow or script',join(home,'cancelled.json'),true);assert.equal(existsSync(join(home,'cancelled.json')),false);await exp.getByRole('button',{name:'取消',exact:true}).click();
   await row.getByRole('button',{name:'导出文件',exact:true}).click();
   const current=(await page.evaluate(()=>window.__TAURI_INTERNALS__.invoke('workflows',{action:'list',params:{}}))).items.find(d=>d.name==='原生'+language+'脚本');
   await page.evaluate(d=>window.__TAURI_INTERNALS__.invoke('workflows',{action:'save',params:{id:d.id,revision:d.revision,name:d.name,notes:'Independent concurrent metadata update',graph:d.draft}}),current);
   const stale=join(home,'stale-'+ext+'.json');await exp.getByRole('button',{name:'选择保存位置',exact:true}).click();picker('Export workflow or script',stale);await exp.getByRole('alert').waitFor();assert.equal(existsSync(stale),false,'Concurrent edit does not export a stale snapshot');await exp.getByRole('button',{name:'取消',exact:true}).click();await page.getByRole('alert').getByRole('button',{name:'重试',exact:true}).click();await until(async()=>await row.count()===1,'Library reload after a revision conflict');
   const exported=join(home,'export-'+ext+'.json');await row.getByRole('button',{name:'导出文件',exact:true}).click();await exp.getByRole('button',{name:'选择保存位置',exact:true}).click();picker('Export workflow or script',exported);await exp.waitFor({state:'detached'});
   const json=JSON.parse(readFileSync(exported,'utf8'));assert.equal(json.format,'fury.workflow');assert.equal(json.graph.script.source,source);assert.deepEqual(json.graph.outputs,['result']);for(const key of ['id','script_trust','source','versions','bindings','trust_revision'])assert.equal(Object.hasOwn(json,key),false);
   await row.getByRole('button',{name:'导出文件',exact:true}).click();await exp.getByRole('combobox',{name:'文件格式',exact:true}).selectOption(language==='JavaScript'?'javascript':'python');const codeFile=join(home,'export-source.'+ext);await exp.getByRole('button',{name:'选择保存位置',exact:true}).click();picker('Export workflow or script',codeFile);await exp.waitFor({state:'detached'});assert.equal(readFileSync(codeFile,'utf8'),source);
   await button('导入文件').click();picker('Import workflow or script',exported);await preview().waitFor();await preview().getByRole('textbox',{name:'流程名称',exact:true}).fill('独立重导入'+language);assert.equal(await preview().getByRole('textbox',{name:'脚本代码',exact:true}).inputValue(),source);await preview().getByRole('button',{name:'导入为新草稿',exact:true}).click();await editor().waitFor();assert.equal(await editor().getByRole('button',{name:'撤销信任',exact:true}).count(),0);assert.equal(await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).isDisabled(),true);await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
  }
  console.log('WORKFLOW_FILES_NATIVE: PASS actual OS import/save/cancel, UTF8 JS/Python preview/cancel/import/trust/browser execution; JSON and source export/readback; independent untrusted reimport; malformed/oversize/forged trust rejected; no credentials or local identity transfer');
 }else if(mode==='script'){
  await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
  await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('流程').click();
  for(const language of ['JavaScript','Python']){
   await page.locator('.wfTemplates button').filter({hasText:language+' 脚本'}).click();await editor().waitFor();
   await editor().getByRole('textbox',{name:'流程名称',exact:true}).fill('原生'+language+'脚本');
   await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).isDisabled().then(v=>assert.equal(v,true));
   const code=editor().getByRole('textbox',{name:'脚本代码',exact:true});await code.fill(language==='JavaScript'?"async function main(c){await c.browser.navigate({url:c.inputs.url});console.log('Native script completed');return {result:await c.browser.read({selector:'h1'})};}":"def main(c):\n    c['browser'].navigate({'url':c['inputs']['url']})\n    print('Native script completed')\n    return {'result':c['browser'].read({'selector':'h1'})}\n");
   await editor().getByRole('button',{name:'检查并信任',exact:true}).click();
   const consent=page.getByRole('dialog',{name:'检查并信任',exact:true});await consent.waitFor();assert.ok((await consent.innerText()).includes('不是系统沙箱'));
   await consent.getByRole('button',{name:'取消',exact:true}).click();await until(()=>editor().getByRole('button',{name:'检查并信任',exact:true}).isEnabled(),'Cancelled trust returns to editor');
   assert.equal(await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).isDisabled(),true);
   await editor().getByRole('button',{name:'检查并信任',exact:true}).click();await consent.waitFor();await consent.getByRole('button',{name:'信任此代码及解释器',exact:true}).click();
   await editor().getByRole('button',{name:'撤销信任',exact:true}).waitFor();await editor().getByRole('button',{name:'发布版本',exact:true}).click();await editor().getByText('已发布第 1 版',{exact:true}).waitFor();
   await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).click();
   const task=page.getByRole('dialog',{name:'新建任务',exact:true});await task.waitFor();await task.getByRole('textbox',{name:'URL',exact:true}).fill(url+'/native-script');
   assert.equal(await task.getByRole('combobox',{name:'环境来源',exact:true}).locator('option[value=team]').evaluate(e=>e.disabled),true);
   await task.getByRole('checkbox',{name:'Script environment',exact:true}).check();await task.getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();await task.getByRole('button',{name:'保存任务',exact:true}).click();
   const run=page.getByRole('dialog',{name:'流程执行详情',exact:true});await run.waitFor();await run.getByText('已暂停在下一步之前',{exact:true}).waitFor({timeout:30_000});
   assert.equal(await run.getByRole('button',{name:'执行一步',exact:true}).count(),0);await run.getByRole('button',{name:'继续运行',exact:true}).click();
   await until(async()=>await run.locator('.wfRunHead>.taskBadge').innerText()==='已完成','Native '+language+' actually completes');
   await run.getByText('Ready',{exact:true}).waitFor();await run.getByText('Native script completed',{exact:false}).waitFor();
   await run.getByRole('button',{name:'关闭',exact:true}).click();await button('流程').click();await button('原生'+language+'脚本').click();
   const saved=await code.inputValue();await code.fill(saved+'\n');assert.equal(await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).isDisabled(),true);
   await editor().getByRole('button',{name:'撤销',exact:true}).click();await until(()=>code.evaluate(e=>e===document.activeElement),'Undo retains a usable keyboard focus after its button disables');
   await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
   await button('原生'+language+'脚本').click();assert.equal(await code.inputValue(),saved);await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});
  }
  console.log('SCRIPT_NATIVE_FLOW: PASS actual Tauri JS/Python edit, trust cancel/confirm, publish/trial, same task center, real browser outputs/logs, source change disables trust, reopen readback');
 }else if(mode.startsWith('script-')){
  await button('设置').click();await button(mode.includes('light')?'浅色':'深色').click();await button('完成').click();await button('流程').click();await button('原生Python脚本').click();await editor().waitFor();await overflow();
  const code=editor().getByRole('textbox',{name:'脚本代码',exact:true});
  const visible=await code.evaluate(e=>{const r=e.getBoundingClientRect(),clip=e.closest('.wfEditorColumns').getBoundingClientRect();return Math.max(0,Math.min(r.bottom,clip.bottom)-Math.max(r.top,clip.top));});assert.ok(visible>=80,'Minimum window shows editable code, not only metadata: '+visible);
  assert.equal(await editor().getByRole('tab',{name:'步骤设置',exact:true}).count(),0);
  await page.screenshot({path:resolve('dist-win/scripts-'+mode+'.png')});
  await code.focus();await page.keyboard.press('Tab');assert.equal(await editor().getByRole('spinbutton',{name:'执行时限（秒）',exact:true}).evaluate(e=>e===document.activeElement),true);await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});assert.equal(await button('原生Python脚本').evaluate(e=>e===document.activeElement),true);
  console.log('SCRIPT_NATIVE_VISUAL: PASS '+mode+' dark/light 900/1280; ordinary keyboard order/Escape/focus; no horizontal overflow');
 }else if(mode==='flow'){
  await button('设置').or(button('Settings')).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
  await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await button('流程').click();
  await page.getByRole('heading',{name:'流程库',exact:true}).waitFor();
  await until(async()=>await page.locator('.wfLibrary tbody tr').count()>0||await page.getByRole('heading',{name:'创建第一个流程',exact:true}).isVisible(),'Workflow library finishes loading');
  await button('本机凭据').click();const secrets=page.getByRole('dialog',{name:'本机凭据',exact:true});
  await secrets.getByRole('textbox',{name:'凭据名称',exact:true}).fill('Native credential');
  const value=secrets.locator('input[type=password]');assert.equal(await value.getAttribute('type'),'password');await value.fill('FIXTURE_NATIVE_WORKFLOW_SECRET');
  await secrets.getByRole('button',{name:'保存凭据',exact:true}).click();await secrets.getByText('凭据已保存，输入框中的敏感值已清空。',{exact:true}).waitFor();assert.equal(await value.inputValue(),'');
  assert.equal((await secrets.innerText()).includes('FIXTURE_NATIVE_WORKFLOW_SECRET'),false);await secrets.getByRole('button',{name:'完成',exact:true}).click();
  await page.locator('.wfTemplates button').filter({hasText:'读取网页标题'}).click();await editor().waitFor();
  await editor().getByRole('textbox',{name:'流程名称',exact:true}).fill('原生流程验收');
  await editor().getByRole('textbox',{name:'用途说明',exact:true}).fill('模板 → 编辑 → 发布 → 单环境调试 → 定时任务');
  await editor().locator('.wfStepSelect').filter({hasText:'读取文本'}).click();
  await editor().getByRole('textbox',{name:'元素选择器',exact:true}).fill('');await editor().getByRole('button',{name:'检查流程',exact:true}).click();
  await editor().locator('.wfEditorFeedback[role=alert]').waitFor();assert.equal(await editor().locator('.wfStep.invalid').count(),1);
  await editor().getByRole('textbox',{name:'元素选择器',exact:true}).fill('h1');
  await editor().getByRole('textbox',{name:'保存为变量',exact:true}).fill('pageTitle');
  await editor().getByRole('tab',{name:'输入与输出',exact:true}).click();await editor().getByRole('checkbox',{name:/^pageTitle/}).check();
  const add=editor().locator('.wfCanvas>.wfAddStep');await add.getByRole('combobox').selectOption('wait');await add.getByRole('button',{name:'添加步骤',exact:true}).click();
  await editor().getByRole('spinbutton',{name:'等待时间（毫秒）',exact:true}).fill('25');
  await editor().getByRole('button',{name:'上移步骤',exact:true}).last().click();
  assert.ok((await editor().locator('.wfCanvas>.wfStepList>.wfStep').nth(1).innerText()).includes('等待'));
  await editor().getByRole('button',{name:'撤销',exact:true}).click();assert.ok((await editor().locator('.wfCanvas>.wfStepList>.wfStep').last().innerText()).includes('等待'));
  await editor().getByRole('button',{name:'检查流程',exact:true}).click();await editor().getByText('流程检查通过，可以发布或试跑。',{exact:true}).waitFor();
  await editor().getByRole('button',{name:'保存草稿',exact:true}).click();await editor().getByText('草稿已保存',{exact:true}).last().waitFor();
  await editor().getByRole('button',{name:'发布版本',exact:true}).click();await editor().getByText('已发布第 1 版',{exact:true}).waitFor();
  await editor().getByRole('button',{name:'在单个环境中试跑',exact:true}).click();
  const task=page.getByRole('dialog',{name:'新建任务',exact:true});await task.waitFor();assert.equal(await task.getByRole('combobox',{name:'运行安排',exact:true}).isDisabled(),true);
  await task.getByRole('textbox',{name:'网页地址',exact:true}).fill(url+'/native');await task.getByRole('checkbox',{name:'Workflow environment',exact:true}).check();
  await task.getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();await task.getByRole('button',{name:'保存任务',exact:true}).click();
  const run=page.getByRole('dialog',{name:'流程执行详情',exact:true});await run.waitFor({timeout:30_000});await run.getByText('已暂停在下一步之前',{exact:true}).waitFor({timeout:30_000});
  await run.getByRole('button',{name:'执行一步',exact:true}).click();await until(async()=>await run.locator('.wfRunSteps>li').count()===1&&await run.getByRole('button',{name:'继续运行',exact:true}).isEnabled(),'A native Step executes exactly one browser action');
  await run.getByRole('button',{name:'继续运行',exact:true}).click();await until(async()=>await run.locator('.wfRunHead>.taskBadge').innerText()==='已完成','Native trial completes');
  await run.getByText('Ready',{exact:true}).first().waitFor();await run.getByRole('button',{name:'关闭',exact:true}).click();
  await button('流程').click();const search=page.getByRole('searchbox',{name:'搜索流程',exact:true});await search.fill('NO_FIXTURE_MATCH');await page.getByRole('heading',{name:'没有匹配的流程',exact:true}).waitFor();await search.fill('');
  const row=page.getByRole('row').filter({has:button('原生流程验收')});await row.getByRole('button',{name:'创建流程任务',exact:true}).click();
  await task.getByRole('textbox',{name:'网页地址',exact:true}).fill(url+'/scheduled');await task.getByRole('checkbox',{name:'Workflow environment',exact:true}).check();await task.getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();await task.getByRole('button',{name:'保存任务',exact:true}).click();
  const taskRow=page.getByRole('row').filter({has:button('流程 · 原生流程验收')});await until(async()=>await taskRow.count()&&await taskRow.locator('.taskBadge').innerText()==='已完成','Published version runs through the ordinary task center');
  console.log('WORKFLOW_NATIVE_FLOW: PASS (actual Tauri controls; create/edit/reorder/undo/validate/save/publish; masked saved credential; one-environment step/continue; published task and readback)');
 }else{
  if(await page.getByRole('dialog').count())await page.getByRole('dialog').last().getByRole('button',{name:'关闭',exact:true}).first().click();
  await button('设置').click();await button(mode.includes('light')?'浅色':'深色').click();await button('完成').click();
  await button('流程').click();await button('原生流程验收').click();await editor().waitFor();await overflow();
  await page.screenshot({path:resolve('dist-win/workflows-editor-'+mode+'.png')});
  await page.keyboard.press('Escape');await editor().waitFor({state:'detached'});assert.equal(await button('原生流程验收').evaluate(e=>e===document.activeElement),true);
  await button('原生流程验收').click();const notes=editor().getByRole('textbox',{name:'用途说明',exact:true});await notes.fill('Unsaved fixture');await page.keyboard.press('Escape');await editor().getByText('如何处理本次流程更改？',{exact:true}).waitFor();await editor().getByRole('button',{name:'继续编辑',exact:true}).click();await until(()=>notes.evaluate(e=>e===document.activeElement),'Keep editing returns keyboard focus to the edited field');
  await page.keyboard.press('Escape');await editor().getByRole('button',{name:'放弃更改',exact:true}).click();await editor().waitFor({state:'detached'});
  await page.screenshot({path:resolve('dist-win/workflows-library-'+mode+'.png')});
  console.log('WORKFLOW_NATIVE_VISUAL: PASS ('+mode+'; actual library/editor; unsaved leave/keep/discard; Escape/focus; no horizontal overflow)');
 }
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
}catch(e){await page.screenshot({path:resolve('dist-win/workflows-native-failure.png')}).catch(()=>{});throw e;}finally{await browser.close();}
