// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
if(process.argv[2]==='--model'){
  const ts=(await import(pathToFileURL(resolve('desktop/node_modules/typescript/lib/typescript.js')))).default;
  const {readFileSync}=await import('node:fs');
  const source=ts.createSourceFile('TaskCenter.tsx',readFileSync('desktop/src/components/TaskCenter.tsx','utf8'),ts.ScriptTarget.Latest,true,ts.ScriptKind.TSX);
  const declaration=source.statements.find(node=>ts.isFunctionDeclaration(node)&&node.name?.text==='taskState');
  assert.ok(declaration);
  const code=ts.transpileModule(declaration.getText(source),{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText;
  const {taskState}=await import('data:text/javascript;base64,'+Buffer.from(code).toString('base64'));
  const row=(action,state,code=null,cancelled=false)=>({spec:{action,days:1,once_at_ms:1},targets:[{id:'a'}],tracks:{a:{sessions:[{ended:{kind:state}}]}},history:[{profile_id:'a',state,code}],cancelled});
  assert.equal(taskState(row('device_start','skipped','task.deviceAlready')),'done');
  assert.equal(taskState(row('device_start','partial','task.deviceAppliedAfterCancel',true)),'partial');
  assert.equal(taskState(row('device_stop','failed','device.connectionLost',true)),'failed');
  assert.equal(taskState(row('device_start','running',null,true)),'cancelling');
  assert.equal(taskState(row('device_start','cancelled',null,true)),'cancelled');
  assert.equal(taskState({...row('device_stop','interrupted'),review_required:true}),'interrupted');
  assert.equal(taskState(row('health','done')),'done');
  assert.equal(taskState(row('warm','done',null,true)),'cancelled');
  assert.equal(taskState(row('workflow','partial','wf.failed')),'partial');
  const mixed=row('device_start','skipped','task.deviceAlready');
  mixed.targets.push({id:'b'});mixed.tracks.b={sessions:[{ended:{kind:'failed'}}]};mixed.history.push({profile_id:'b',state:'failed',code:'pool.exhausted'});
  assert.equal(taskState(mixed),'partial','A confirmed no-op plus one failed device is a partial batch, not all failed');
  const interval=row('workflow','done');interval.spec.trigger={kind:'interval',runs:3,every_minutes:1,start_at_ms:1};interval.spec.once_at_ms=null;
  interval.tracks.a={days_done:1,sessions:[{ended:{kind:'done'}},{ended:null},{ended:null}]};assert.equal(taskState(interval),'queued');
  interval.tracks.a={days_done:3,sessions:[{ended:{kind:'done'}},{ended:{kind:'skipped'}},{ended:{kind:'done'}}]};assert.equal(taskState(interval),'partial','A skipped earlier slot is not hidden by the final success');
  interval.tracks.a.sessions=interval.tracks.a.sessions.map(()=>({ended:{kind:'skipped'}}));assert.equal(taskState(interval),'skipped');
  interval.tracks.a.sessions=interval.tracks.a.sessions.map(()=>({ended:{kind:'done'}}));assert.equal(taskState(interval),'done');
  console.log('TASK_STATE_MODEL: PASS (14 actual function assertions: recurring progress/skips and device no-op/cancel/effect/error/interruption and old browser compatibility)');
  process.exit(0);
}
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const browser=await chromium.connectOverCDP(process.argv[2]);
const page=browser.contexts()[0].pages()[0];const errors=[];
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
const button=name=>page.getByRole('button',{name,exact:true});
const editor=()=>page.getByRole('dialog',{name:'新建任务',exact:true});
const until=async(check,message,timeout=60_000)=>{const end=Date.now()+timeout;while(Date.now()<end){if(await check())return;await page.waitForTimeout(120);}assert.fail(message);};
const confirm=()=>page.locator('.askScrim #ask-confirm').click();
const open=async(name,action='health')=>{
  await button('新建任务').first().click();
  await editor().getByRole('textbox',{name:'任务名称',exact:true}).fill(name);
  await editor().getByRole('combobox',{name:'执行内容',exact:true}).selectOption(action);
  await editor().getByRole('checkbox',{name:'Task fixture 0',exact:true}).check();
};
const consent=()=>editor().getByRole('checkbox',{name:/允许此任务启动所选环境/}).check();
const save=async()=>{await button('保存任务').click();await editor().waitFor({state:'detached'});};
const row=name=>page.getByRole('row').filter({has:page.getByRole('button',{name,exact:true})});
const state=async(name,value)=>until(async()=>await row(name).count()&&await row(name).locator('.taskBadge').innerText()===value,`${name} reaches ${value}`);
try {
  if(process.argv[3]==='--installed'){
    await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();
    await page.getByText('还没有任务',{exact:true}).waitFor();
    await button('新建任务').first().click();
    assert.equal(await editor().getByRole('checkbox',{name:/允许此任务启动所选环境/}).isChecked(),false);
    assert.equal(await button('保存任务').isDisabled(),true);
    await editor().getByRole('button',{name:'取消',exact:true}).click();
    await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
    await until(async()=>await page.getByRole('button',{name:/^环境体检 · 上次：/}).count()===1,'Original environment is visible');
    await page.getByRole('navigation').getByRole('button',{name:'代理',exact:true}).click();
    await until(async()=>await page.locator('.proxyName').count()===21,'Original 21 proxies are visible');
    assert.deepEqual(errors,[]);
    console.log('TASK_INSTALLED_READBACK: PASS (native task entry/empty/create/explicit consent guards; original 1 profile and 21 proxies; no task/check/launch submitted)');
  }else{
  await button('设置').click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
  await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();
  assert.equal(await page.locator('.head').isVisible(),false,'One task title, no duplicate shell header');
  if(await button('稍后').count())await button('稍后').click();
  await open('Native health');assert.equal(await button('保存任务').isDisabled(),true,'No launch consent, no action');
  await consent();await save();await state('Native health','已完成');
  await button('Native health').click();await until(async()=>await page.locator('.taskRuns > li').count()===1,'One immutable execution');
  assert.match(await page.locator('.taskRuns').innerText(),/已完成/);
  const id=await page.locator('.taskRuns code').innerText();assert.match(id,/^[0-9a-f-]{36}$/);
  await page.getByRole('searchbox',{name:'搜索任务或环境',exact:true}).fill('no-such-task');await page.getByText('没有符合条件的任务',{exact:true}).waitFor();
  await button('清除筛选').click();await button('Native health').waitFor();
  await open('Native future');await editor().getByRole('combobox',{name:'运行安排',exact:true}).selectOption('time');
  assert.equal(await button('保存任务').isDisabled(),true);
  const later=new Date(Date.now()+300_000);later.setSeconds(0,0);const local=new Date(later.getTime()-later.getTimezoneOffset()*60_000).toISOString().slice(0,16);
  await editor().getByLabel('开始时间（本机时区）',{exact:true}).fill(local);await consent();await save();await state('Native future','等待派发');
  await button('Native future').click();await button('暂停派发').click();await state('Native future','已暂停');
  await page.reload();await page.getByRole('navigation').getByRole('button',{name:'任务中心',exact:true}).click();await state('Native future','已暂停');
  await button('Native future').click();await button('恢复派发').click();await state('Native future','等待派发');
  await button('取消任务').click();await confirm();await state('Native future','已取消');
  await open('Native daily','warm');await editor().getByRole('textbox',{name:'访问网址（每行一个）',exact:true}).fill('http://check.invalid/business');
  await editor().getByRole('combobox',{name:'运行安排',exact:true}).selectOption('daily');
  await editor().getByText('高级预热选项',{exact:true}).click();
  await editor().getByRole('spinbutton',{name:'每天至少访问网站数',exact:true}).fill('1');await editor().getByRole('spinbutton',{name:'每天最多访问网站数',exact:true}).fill('1');
  await consent();await save();await button('Native daily').click();await button('暂停派发').click();await state('Native daily','已暂停');
  await page.getByText('任务参数',{exact:true}).click();assert.match(await page.locator('.taskDetail').innerText(),/8–25/);
  await button('取消任务').click();await confirm();await state('Native daily','已取消');
  await open('Native warm cancellation','warm');await editor().getByRole('textbox',{name:'访问网址（每行一个）',exact:true}).fill('http://check.invalid/business');
  await editor().getByRole('spinbutton',{name:'每页停留秒数',exact:true}).fill('60');await consent();await save();await state('Native warm cancellation','正在执行');
  await button('Native warm cancellation').click();await button('取消任务').click();await confirm();await state('Native warm cancellation','已取消');
  // A real launch failure is created via the existing profile endpoint, never
  // by substituting expected UI/history. Recovery still uses ordinary controls.
  const invoke=async(command,args={})=>{
    const result=await page.evaluate(async([command,args])=>{try{return {value:await window.__TAURI_INTERNALS__.invoke(command,args)}}catch(error){return {error:{code:error.code,status:error.status,message:error.message}}}},[command,args]);
    assert.ok(!result.error,`${command}: ${JSON.stringify(result.error)}`);return result.value;
  };
  const profiles=await invoke('profiles',{projectId:null,origin:'local'});const original=profiles.find(p=>p.name==='Task fixture 1');
  const badProxy=await invoke('save_proxy',{origin:'local',proxy:{id:'',name:'Unavailable native task exit',kind:'http',host:'unavailable-native.invalid',port:1,username:'',password:'',checker_url:'http://check.invalid/ip'}});
  const value={...Object.fromEntries(['id','project_id','name','notes','tags','status','persona_id','fp_seed','timezone','languages','overrides','start_urls','allow_no_proxy','last_opened_at'].map(key=>[key,original[key]])),proxy_id:badProxy.id};
  await invoke('save_profile',{origin:'local',profile:value});
  await open('Native partial','warm');await editor().getByRole('textbox',{name:'访问网址（每行一个）',exact:true}).fill('http://check.invalid/business');await editor().getByRole('spinbutton',{name:'每页停留秒数',exact:true}).fill('1');await editor().getByText('高级预热选项',{exact:true}).click();await editor().getByRole('spinbutton',{name:'每页最多停留秒数',exact:true}).fill('1');await editor().getByRole('checkbox',{name:'Task fixture 1',exact:true}).check();await consent();await save();await state('Native partial','部分完成');
  await button('Native partial').click();assert.equal(await page.locator('.taskRuns > li').count(),2);
  await invoke('save_profile',{origin:'local',profile:{...value,proxy_id:original.proxy.id}});
  await button('重试失败项').click();await page.locator('.askScrim').waitFor();await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
  assert.equal(await page.locator('.taskRuns > li').count(),2,'Declining retry does not submit');
  await button('重试失败项').click();await confirm();await state('Native partial','已完成');
  await until(async()=>await page.locator('.taskRuns > li').count()===3,'Retry creates exactly one new run');
  await open('Unsaved draft');
  await editor().getByRole('textbox',{name:'任务名称',exact:true}).focus();
  await page.keyboard.press('Escape');await page.locator('.askScrim').waitFor();await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
  assert.equal(await editor().getByRole('textbox',{name:'任务名称',exact:true}).inputValue(),'Unsaved draft');await until(async()=>await editor().getByRole('textbox',{name:'任务名称',exact:true}).evaluate(e=>e===document.activeElement),'Unsaved guard restores editor focus');await page.keyboard.press('Escape');await confirm();
  await editor().waitFor({state:'detached'});
  for(const theme of ['深色','浅色']){
    await button('设置').click();await button(theme).click();await button('完成').click();
    for(const size of [{width:1280,height:800},{width:900,height:560}]){
      const viewport=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));const session=await browser.contexts()[0].newCDPSession(page);
      try{const {windowId,bounds}=await session.send('Browser.getWindowForTarget');await session.send('Browser.setWindowBounds',{windowId,bounds:{width:bounds.width+size.width-viewport.width,height:bounds.height+size.height-viewport.height}});}finally{await session.detach();}
      await page.waitForTimeout(120);assert.ok(await page.locator('.taskWorkspace').evaluate(e=>e.scrollWidth<=e.clientWidth+1),'Workspace fits native width');
      assert.equal(await page.getByRole('heading',{name:'任务中心',exact:true}).count(),1,'One product heading');
      const contrast=await page.locator('.taskWorkspace > .taskPageHead button.primary').evaluate(element=>{
        const lum=color=>color.match(/[\d.]+/g).slice(0,3).map(Number).map(x=>x/255).map(x=>x<=.04045?x/12.92:((x+.055)/1.055)**2.4).reduce((a,x,i)=>a+x*[.2126,.7152,.0722][i],0);
        const style=getComputedStyle(element);const [low,high]=[lum(style.color),lum(style.backgroundColor)].sort((a,b)=>a-b);return (high+.05)/(low+.05);
      });assert.ok(contrast>=4.5,'Task primary action has readable contrast');
      await page.getByRole('searchbox',{name:'搜索任务或环境',exact:true}).focus();await page.keyboard.press('Tab');assert.equal(await page.getByRole('combobox',{name:'状态',exact:true}).evaluate(e=>e===document.activeElement),true);
      await page.screenshot({path:resolve(`dist-win/tasks-${theme==='深色'?'dark':'light'}-${size.width}.png`)});
    }
  }
  await page.getByRole('combobox',{name:'状态',exact:true}).selectOption('done');await button('Native health').click();
  await button('删除计划').click();await confirm();await until(async()=>!await button('Native health').count(),'Delete removes task but not environments');
  assert.deepEqual(errors,[]);
  console.log('TASK_NATIVE_UI: PASS (consent; create; actual health; future time; pause/reload/resume; warm cancellation; partial/failed-only retry; unsaved guard; search/filter; delete; one consolidated UI; 2 themes/2 sizes; contrast; keyboard; console=0)');
  }
}catch(e){await page.screenshot({path:resolve('dist-win/tasks-failed.png')}).catch(()=>{});throw e;}
finally{await browser.close();}
