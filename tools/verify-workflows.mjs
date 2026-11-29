// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,url]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0],errors=[],failed=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const button=name=>page.getByRole('button',{name,exact:true});
const editor=()=>page.getByRole('dialog',{name:'编辑流程',exact:true});
const until=async(check,label,timeout=60_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(100);}assert.fail(label);};
const overflow=async()=>{const bad=await page.evaluate(()=>[...document.querySelectorAll('.wfEditor,.wfCanvas,.wfInspector,.wfRun,.wfStudio')].filter(e=>e.getClientRects().length&&e.scrollWidth>e.clientWidth+2).map(e=>e.className));assert.deepEqual(bad,[],'No horizontal scrolling inside workflow surfaces');};
try{
 await page.waitForFunction(()=>!!window.__TAURI_INTERNALS__,undefined,{timeout:30_000});await page.waitForLoadState('domcontentloaded');assert.ok(await page.evaluate(()=>!!window.__TAURI_INTERNALS__));
 if(mode==='flow'){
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
