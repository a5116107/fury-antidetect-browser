// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,mode,archive]=process.argv.slice(2);const browser=await chromium.connectOverCDP(endpoint);const page=browser.contexts()[0].pages()[0];
const errors=[],failed=[],reloadAborts=[];let reloading=false;
page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});
page.on('requestfailed',r=>{const error=r.failure()?.errorText;if(reloading&&error==='net::ERR_ABORTED')reloadAborts.push(error);else failed.push(error)});
const reload=async()=>{reloading=true;try{await page.reload();await page.waitForLoadState('networkidle')}finally{reloading=false}};
const wait=async(f,message,ms=12000)=>{const end=Date.now()+ms;while(Date.now()<end){if(await f())return;await page.waitForTimeout(80)}assert.fail(message)};
const button=name=>page.getByRole('button',{name,exact:true});
const search=()=>page.locator('#profile-search');
const row=name=>page.locator('.tableWrap tr[data-row]').filter({has:page.getByRole('checkbox',{name,exact:true})});
const settings=async(theme)=>{await button('设置').click();if(theme)await button(theme).click();await button('完成').click()};
const native=()=>page.evaluate(()=>!!window.__TAURI_INTERNALS__);
try {
  await page.waitForLoadState('domcontentloaded');assert.equal(await native(),true);
  if(mode.startsWith('groups')) {
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    if(mode==='groups'){
      await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
      await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    }
    await page.locator('.sidebar').getByRole('button',{name:/^Group workspace/}).click();
    const nav=page.getByRole('region',{name:'业务分组',exact:true});
    await nav.getByRole('button',{name:/^全部分组/}).waitFor();
    const projects=await invoke('projects'),project=projects.find(p=>p.name==='Group workspace');
    const read=()=>invoke('profile_groups',{origin:'local',projectId:project.id,edit:null});
    const rowKeys=()=>page.locator('.tableWrap tr[data-profile-key]').evaluateAll(rows=>rows.map(row=>row.dataset.profileKey));
    const saveDraft=async()=>{await page.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).click()};
    if(mode==='groups') {
      await wait(async()=>await page.locator('tr[data-group]').count()===3,'Actual group headers share the original table');
      assert.deepEqual(await page.locator('tr[data-group] strong').allTextContents(),['Group 2','Group 10','未分组']);
      await nav.getByRole('button',{name:'新建分组',exact:true}).click();
      await page.getByRole('textbox',{name:'分组名称',exact:true}).fill('Work group');await saveDraft();
      await nav.getByRole('button',{name:'Work group的分组操作',exact:true}).click();await nav.getByRole('button',{name:'重命名分组',exact:true}).click();
      await page.getByRole('textbox',{name:'分组名称',exact:true}).fill('Daily work');
      assert.equal(await nav.getByRole('button',{name:'新建分组',exact:true}).isDisabled(),true,'A second create must not replace an existing draft');
      for(const destination of ['任务中心','环境']) {
        await page.locator('.sidebar nav').getByRole('button',{name:destination,exact:true}).click();
        await page.locator('#ask-confirm').waitFor();await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();
        assert.equal(await page.getByRole('textbox',{name:'分组名称',exact:true}).inputValue(),'Daily work','Cancel navigation keeps the current group draft');
      }
      const current=await read();await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:current.revision,change:{action:'create',name:'External peer'}}});
      await saveDraft();await page.getByRole('alert').filter({hasText:'草稿已保留'}).waitFor();
      assert.equal(await page.getByRole('textbox',{name:'分组名称',exact:true}).inputValue(),'Daily work');
      await page.waitForTimeout(5600);
      assert.equal(await page.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).isDisabled(),true,'Background polling must not silently acknowledge a conflict');
      await nav.getByRole('button',{name:'刷新后核对',exact:true}).click();
      await wait(async()=>await page.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).isEnabled(),'Fresh group revision permits reviewed retry');await saveDraft();
      await nav.getByRole('button',{name:'Daily work的分组操作',exact:true}).waitFor();
      await page.getByRole('combobox',{name:'分组排序',exact:true}).selectOption('manual:asc');
      await page.getByRole('button',{name:'上移Group 2',exact:true}).click();
      await wait(async()=>(await read()).groups[0].name==='Group 2','Native group order independently read back');
      await nav.getByRole('button',{name:/^Group 10\s*4$/}).click();
      await page.getByRole('combobox',{name:'环境排序',exact:true}).selectOption('manual');
      const group=(await read()).groups.find(g=>g.name==='Group 10');
      let members=(await read()).members.filter(m=>m.group_id===group.id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));
      assert.deepEqual(await rowKeys(),members.map(m=>'local:'+m.profile_id));
      await page.getByRole('button',{name:'上移Account 10',exact:true}).click();
      await wait(async()=>{members=(await read()).members.filter(m=>m.group_id===group.id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));return JSON.stringify(await rowKeys())===JSON.stringify(members.map(m=>'local:'+m.profile_id))},'Neighbour profile order saved and rendered');
      await page.getByRole('button',{name:'名称',exact:true}).click();
      let named=await rowKeys();await page.getByRole('button',{name:'名称',exact:true}).click();
      const descending=await rowKeys();assert.deepEqual(descending.slice(0,2),named.slice(-2),'Equal names retain persistent rank under descending business order');
      await reload();await page.locator('.sidebar').getByRole('button',{name:/^Group workspace/}).click();await nav.getByRole('button',{name:/^全部分组/}).waitFor();
      await wait(async()=>JSON.stringify(await rowKeys())===JSON.stringify(descending),'Reopening reads the saved group selection and sort after its scoped environment response');
      await search().fill('Account 10');assert.equal(await page.getByRole('button',{name:'上移Account 10',exact:true}).isDisabled(),true,'Filtered rows never guess a shared reorder');await search().fill('');
      await page.getByRole('checkbox',{name:'Account 10',exact:true}).check();
      await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption('~ungrouped');await page.locator('#ask-confirm').click();
      await wait(async()=>await page.getByRole('checkbox',{name:'Account 10',exact:true}).count()===0,'Moved profile leaves the selected group, not the project');
      const independent=await read();const profiles=await invoke('profiles',{projectId:project.id,origin:'local'});
      const moved=profiles.find(p=>p.name==='Account 10');assert.equal(independent.members.find(m=>m.profile_id===moved.id).group_id,null);
      await nav.getByRole('button',{name:/^全部分组/}).click();
      await nav.getByRole('button',{name:'External peer的分组操作',exact:true}).click();await nav.getByRole('button',{name:'删除分组',exact:true}).click();
      await page.locator('#ask-confirm').click();await wait(async()=>!(await read()).groups.some(g=>g.name==='External peer'),'Normal group delete retains all environments');
      assert.equal((await invoke('profiles',{projectId:project.id,origin:'local'})).length,4);
      await page.getByRole('button',{name:'折叠Group 10',exact:true}).click();
      assert.equal(await page.getByRole('checkbox',{name:'Account 2',exact:true}).count(),0);
      await page.screenshot({path:resolve('dist-win/environment-groups-workspace-native-dark.png')});
      console.log('GROUP_WORKSPACE_NATIVE: PASS (ordinary CRUD/conflict draft/retry; group and profile rank readback; selection move/delete preservation; filtered reorder guard; saved group sort; original table)');
    } else if(mode==='groups-minimum') {
      await settings('浅色');await page.getByRole('button',{name:'展开Group 10',exact:true}).focus();await page.keyboard.press('Enter');
      await page.getByRole('checkbox',{name:'Account 2',exact:true}).waitFor();
      await page.screenshot({path:resolve('dist-win/environment-groups-workspace-native-light-900.png')});
      await page.getByRole('button',{name:'折叠Group 10',exact:true}).click();
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'Group controls fit the supported narrow native viewport');
      console.log('GROUP_WORKSPACE_NARROW: PASS (light theme/900x560; normal keyboard expand/collapse; no root overflow)');
    } else if(mode==='groups-restart') {
      await page.getByRole('button',{name:'展开Group 10',exact:true}).waitFor();
      assert.equal(await page.getByRole('combobox',{name:'分组排序',exact:true}).inputValue(),'manual:asc');
      await page.getByRole('button',{name:'展开Group 10',exact:true}).click();
      await page.getByRole('checkbox',{name:'Account 2',exact:true}).waitFor();
      console.log('GROUP_WORKSPACE_RESTART: PASS (saved group order/collapse persists after real native/Agent restart)');
    } else if(mode==='groups-scale') {
      assert.equal((await read()).groups.length,100,'One hundred actual persisted business groups, not synthetic DOM headings');
      const begin=performance.now();await button('刷新分组').click();
      await wait(async()=> (await page.locator('.profileListCount').innerText()).includes('10004'),'Full real 10k project read',25000);
      const rendered=await page.locator('tr[data-row]').count();assert.ok(rendered<100,'Same table virtualizes grouped rows');
      await search().fill('Scale 09999');await page.getByRole('checkbox',{name:'Scale 09999',exact:true}).waitFor();await search().fill('');
      await page.locator('.tableWrap').evaluate(e=>{e.scrollTop=e.scrollHeight});await page.getByRole('checkbox',{name:'Scale 09999',exact:true}).waitFor();
      console.log(`GROUP_WORKSPACE_10K: PASS (100 real groups; ${(performance.now()-begin).toFixed(0)}ms refresh/search/end flow; ${rendered} profile DOM rows; one virtual list)`);
    }
  } else if(mode==='transfer') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
    await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.locator('.sidebar').getByRole('button',{name:/^Restore fixture/}).click();
    const action=async name=>{await button('设置').click();await page.getByRole('tab',{name:'数据',exact:true}).click();await button(name).click()};
    const prompt=async value=>{await page.locator('.askScrim input').fill(value);await page.locator('#ask-confirm').click()};
    const passphrase='fixture restore password';
    await action('导出项目…');await prompt(archive);
    assert.equal(await page.locator('.askScrim input').getAttribute('type'),'password','Export passphrase is masked');
    await prompt(passphrase);await page.getByText(/已导出/).waitFor({timeout:45000});
    await action('导入项目…');await prompt(archive);
    assert.equal(await page.locator('.askScrim input').getAttribute('type'),'password','Import passphrase is masked');
    await prompt('wrong fixture password');await page.locator('.notice').filter({hasText:/passphrase|密码|口令/}).first().waitFor({timeout:45000});
    assert.equal(await page.locator('.sidebar').getByRole('button',{name:/^Restore fixture/}).count(),1,'Bad password leaves no partial project');
    await action('导入项目…');await prompt(archive);await prompt(passphrase);
    await wait(async()=>await page.locator('.sidebar').getByRole('button',{name:/^Restore fixture/}).count()===2,'Successful retry publishes one restored project',45000);
    await page.screenshot({path:resolve('dist-win/backup-restore-native.png')});
    console.log('PROJECT_RESTORE_UI: PASS (existing Settings/Data controls, masked passphrases, wrong-password error/no ghost project, successful ordinary retry, native UI/console errors=0)');
  } else if(mode==='main') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();
    await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.getByRole('navigation').getByRole('button',{name:'环境',exact:true}).click();
    await wait(async()=>await page.locator('.tableWrap tr[data-row]').count()===3,'Three real profiles loaded');
    await page.getByRole('button',{name:'收藏：Workspace Alpha',exact:true}).click();
    await page.getByRole('checkbox',{name:'仅收藏',exact:true}).check();
    assert.equal(await page.locator('.tableWrap tr[data-row]').count(),1);
    await button('保存视图').click();await page.locator('.askScrim input').fill('Daily favorites');await page.locator('#ask-confirm').click();
    await wait(async()=>await page.getByRole('combobox',{name:'保存的视图'}).inputValue()!=='','Saved named view selected');
    const view=await page.getByRole('combobox',{name:'保存的视图'}).inputValue();
    await button('重命名视图').click();await page.locator('.askScrim input').fill('Daily work');await page.locator('#ask-confirm').click();
    await button('清除筛选').click();assert.equal(await page.locator('.tableWrap tr[data-row]').count(),3);
    await page.getByRole('combobox',{name:'保存的视图'}).selectOption(view);assert.equal(await page.locator('.tableWrap tr[data-row]').count(),1);
    await page.locator('.profileColumnMenu summary').click();await page.locator('.profileColumnMenu').getByRole('checkbox',{name:'代理',exact:true}).uncheck();await page.locator('.profileColumnMenu').getByRole('checkbox',{name:'备注',exact:true}).check();await page.locator('.profileColumnMenu summary').click();
    assert.equal(await page.locator('.tableWrap thead').getByRole('button',{name:'代理',exact:true}).count(),0);
    assert.equal(await page.locator('.tableWrap th').filter({hasText:'备注'}).count(),1);
    await button('更新视图').click();await button('清除筛选').click();
    for(const name of ['Workspace Alpha','Workspace Beta','Workspace Gamma'])await row(name).getByRole('checkbox',{name,exact:true}).check();
    await button('批量编辑标记').click();await page.getByRole('checkbox',{name:'修改阶段'}).check();await page.locator('#annotations-stage').fill('paused');await button('预览修改').click();
    await page.evaluate(()=>{const end=Date.now()+5000;const tick=setInterval(()=>{const b=[...document.querySelectorAll('button')].find(e=>e.textContent==='完成当前项后停止');if(b){b.click();clearInterval(tick)}else if(Date.now()>end)clearInterval(tick)},0)});
    await button('确认修改').click();await wait(async()=>await button('重试剩余项').count()===1&&await button('重试剩余项').isEnabled(),'Stopped batch keeps unapplied items for explicit retry');
    assert.match(await page.locator('.profileBatchSummary').innerText(),/未执行 [1-3]/);
    await button('重试剩余项').click();await wait(async()=>await page.locator('.profileBatchSummary').innerText()==='已保存 3 · 失败 0 · 未执行 0','Cancelled remainder retried once');
    await button('撤销本次修改').click();await wait(async()=>await page.locator('.annotationPreview tbody tr').filter({hasText:'已撤销'}).count()===3,'Cancelled/retried batch undo');await button('关闭结果').click();
    await button('取消选择').count();
    await page.locator('.bulk button.ghost').first().click();
    await row('Workspace Alpha').getByRole('checkbox',{name:'Workspace Alpha',exact:true}).check();
    await search().fill('Workspace Beta');assert.equal(await page.locator('.bulk').count(),0,'Filter changes clear hidden selection');
    await search().fill('');
    await row('Workspace Alpha').getByRole('checkbox',{name:'Workspace Alpha',exact:true}).check();
    await row('Workspace Beta').getByRole('checkbox',{name:'Workspace Beta',exact:true}).check();
    await button('批量编辑标记').click();await page.getByRole('checkbox',{name:'修改阶段'}).check();await page.locator('#annotations-stage').fill('ready');
    await page.getByRole('checkbox',{name:'修改标签'}).check();await page.getByRole('combobox',{name:'标签',exact:true}).selectOption('append');await page.locator('#annotations-tags').fill('reviewed');
    await page.getByRole('checkbox',{name:'修改备注'}).check();await page.locator('#annotations-notes').fill('Reviewed note');await button('预览修改').click();
    assert.equal(await page.locator('.annotationPreview tbody tr').count(),2);
    await page.evaluate(async()=>{
      const api=window.__TAURI_INTERNALS__;const rows=await api.invoke('profiles',{projectId:null,origin:'local'});const p=rows.find(p=>p.name==='Workspace Alpha');
      await api.invoke('patch_profile_metadata',{id:p.id,origin:'local',edit:{expected:{status:p.status,tags:p.tags,notes:p.notes},changes:{status:'working'}}});
    });
    await button('确认修改').click();await wait(async()=>await page.locator('.profileBatchSummary').innerText()==='已保存 1 · 失败 1 · 未执行 0','Actual partial success with stale metadata conflict');
    await button('刷新并重新核对').click();await wait(async()=>await button('重试剩余项').isEnabled(),'Conflict refreshed, requires explicit retry');
    await button('重试剩余项').click();await wait(async()=>await page.locator('.profileBatchSummary').innerText()==='已保存 2 · 失败 0 · 未执行 0','Retry applies only remaining item');
    // The concurrent external stage is the accepted new baseline for Alpha.
    await button('撤销本次修改').click();await wait(async()=>await page.locator('.annotationPreview tbody tr').filter({hasText:'已撤销'}).count()===2,'Undo both successes with current snapshots');
    await button('关闭结果').click();
    await page.evaluate(async()=>{
      const api=window.__TAURI_INTERNALS__;const rows=await api.invoke('profiles',{projectId:null,origin:'local'});const p=rows.find(p=>p.name==='Workspace Alpha');
      await api.invoke('patch_profile_metadata',{id:p.id,origin:'local',edit:{expected:{status:p.status,tags:p.tags,notes:p.notes},changes:{status:'new'}}});
    });
    await page.locator('.bulk button.ghost').first().click();await button('刷新').click();
    await row('Workspace Gamma').getByRole('checkbox',{name:'Workspace Gamma',exact:true}).check();await button('批量编辑标记').click();
    await page.getByRole('checkbox',{name:'修改阶段'}).check();await page.locator('#annotations-stage').fill('ready');await button('预览修改').click();await button('确认修改').click();
    await wait(async()=>await page.locator('.profileBatchSummary').innerText()==='已保存 1 · 失败 0 · 未执行 0','Undo conflict fixture applied');
    await page.evaluate(async()=>{const api=window.__TAURI_INTERNALS__;const rows=await api.invoke('profiles',{projectId:null,origin:'local'});const p=rows.find(p=>p.name==='Workspace Gamma');await api.invoke('patch_profile_metadata',{id:p.id,origin:'local',edit:{expected:{status:p.status,tags:p.tags,notes:p.notes},changes:{status:'working'}}})});
    await button('撤销本次修改').click();await wait(async()=>await page.locator('.annotationPreview tbody tr').filter({hasText:'撤销失败'}).count()===1,'Undo conflict is a failure, not a success');
    assert.match(await page.locator('.annotationPreview').innerText(),/已保留后续值/);assert.equal(await button('刷新并重新核对').count(),0,'Undo conflicts never offer blind overwrite');
    await button('关闭结果').click();
    await page.evaluate(async()=>{const api=window.__TAURI_INTERNALS__;const rows=await api.invoke('profiles',{projectId:null,origin:'local'});const p=rows.find(p=>p.name==='Workspace Gamma');await api.invoke('patch_profile_metadata',{id:p.id,origin:'local',edit:{expected:{status:p.status,tags:p.tags,notes:p.notes},changes:{status:'new'}}})});
    await button('刷新').click();await search().fill('NO_SUCH_PROFILE');await page.getByText('没有符合筛选条件的环境。',{exact:true}).waitFor();await button('清除筛选').click();
    for(const [name,key] of [['浅色','light'],['深色','dark']]){await settings(name);await page.screenshot({path:resolve(`dist-win/profile-workspace-${key}.png`)})}
    console.log('PROFILE_WORKSPACE_NATIVE: PASS (favorite, saved view/rename/update, columns, filtered selection, cancellation/drain/retry/undo, real conflict/refresh/retry/undo, empty recovery, dark/light)');
  } else if(mode==='minimum') {
    await wait(async()=>await page.evaluate(()=>Math.abs(innerWidth-900)<=2&&Math.abs(innerHeight-560)<=2),'900x560 CSS client size');
    for(const [name,key] of [['浅色','light'],['深色','dark']]){
      await settings(name);
      const bounds=await page.evaluate(()=>[...document.querySelectorAll('.toolbar input,.toolbar button,.toolbar select,.profileViews summary')].filter(e=>e.getClientRects().length).map(e=>e.getBoundingClientRect()).every(r=>r.left>=0&&r.right<=innerWidth+1));assert.equal(bounds,true,'All workspace controls fit minimum window');
      await search().focus();assert.equal(await search().evaluate(e=>document.activeElement===e),true);
      await page.screenshot({path:resolve(`dist-win/profile-workspace-minimum-${key}.png`)});
      await page.locator('.tableWrap tr[data-row]').first().getByRole('checkbox').check();await button('批量编辑标记').click();
      await page.getByRole('checkbox',{name:'修改备注'}).check();await page.locator('#annotations-notes').fill('Unsaved fixture');
      await page.locator('#annotations-notes').press('Escape');await page.locator('.askScrim #ask-confirm').click();await page.locator('.profileAnnotations').waitFor({state:'detached'});
      await page.locator('.bulk button.ghost').first().click();
    }
    console.log('PROFILE_WORKSPACE_MINIMUM: PASS (dark/light 900x560, labeled controls, keyboard focus and no control overflow)');
  } else if(mode==='restart') {
    await search().waitFor();assert.equal(await page.getByRole('button',{name:'取消收藏：Workspace Alpha',exact:true}).count(),1);
    const view=await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Daily work',exact:true}).getAttribute('value');await page.getByRole('combobox',{name:'保存的视图'}).selectOption(view);
    assert.equal(await page.locator('.tableWrap tr[data-row]').count(),1);assert.equal(await page.locator('.tableWrap thead').getByRole('button',{name:'代理',exact:true}).count(),0);
    await button('清除筛选').click();console.log('PROFILE_WORKSPACE_RESTART: PASS (favorites, named view and columns read back after actual native close/restart)');
  } else if(mode.startsWith('scale-')) {
    const n=Number(mode.split('-')[1]),loadStart=performance.now();await button('刷新').click();await wait(async()=>/共/.test(await page.locator('.profileListCount').innerText())&&(await page.locator('.profileListCount').innerText()).includes(String(n+3)),'Scale rows loaded',45000);const loadElapsed=performance.now()-loadStart;
    for(let i=0;i<3&&await page.locator('.tableWrap th[aria-sort]').first().getAttribute('aria-sort')!=='ascending';i++)await page.locator('.tableWrap thead .sortHead').first().click();
    const start=performance.now();await search().fill('Scale');await wait(async()=>await page.locator('.tableWrap tr[data-row]').count()>0,'Filtered scale rows visible');
    const count=await page.locator('.tableWrap tr[data-row]').count();assert.ok(count<160,`Only virtual rows rendered, observed ${count}`);
    await page.locator('.tableWrap').evaluate(e=>{e.scrollTop=e.scrollHeight});
    await wait(async()=>await page.locator('.tableWrap tr[data-row]').filter({hasText:`Scale ${String(n-1).padStart(5,'0')}`}).count()===1,'Final row reachable through actual scroll');
    await search().fill('Scale 00000');await wait(async()=>await page.locator('.tableWrap tr[data-row]').count()===1,'Filter from bottom never leaves a blank stale virtual slice');
    const elapsed=performance.now()-start;assert.ok(elapsed<12000,`Search/scroll/filter recovery elapsed ${elapsed}ms`);
    await search().fill('Scale');
    for(let i=0;i<3&&await page.locator('.tableWrap th[aria-sort]').first().getAttribute('aria-sort')!=='descending';i++)await page.locator('.tableWrap thead .sortHead').first().click();
    await wait(async()=>await page.locator('.tableWrap tr[data-row]').first().innerText().then(text=>text.includes(`Scale ${String(n-1).padStart(5,'0')}`)),'Sort descending returns the final name to first row');
    console.log(`PROFILE_WORKSPACE_SCALE: PASS (${n} actual SQLite profiles; refresh/read/render ${loadElapsed.toFixed(0)}ms; rendered ${count} rows; search/scroll/bottom/filter recovery ${elapsed.toFixed(0)}ms)`);
  } else if(mode==='preferences') {
    await search().waitFor();
    await page.evaluate(()=>{const key=Object.keys(localStorage).find(k=>k.startsWith('fury.workspace.profiles:local'));localStorage.setItem('fury.workspace.profiles:team:fixture-other','{"version":1,"favorites":[],"views":[],"columns":[],"sort":{"key":null,"dir":"asc"}}');window.__workspaceOriginal=localStorage.getItem(key);localStorage.setItem(key,'{broken');});
    await reload();await button('重置工作台偏好').waitFor();await button('重置工作台偏好').click();await wait(async()=>await button('重置工作台偏好').count()===0,'Corrupt preference recovery affects presentation only');
    await page.evaluate(()=>{const key='fury.workspace.profiles:local';const prefs=JSON.parse(localStorage.getItem(key));prefs.views=[{id:'MISSING',name:'Deleted project',project:{id:'missing-project',origin:'local'},columns:prefs.columns,sort:prefs.sort,query:'',tag:'',stage:'',openOnly:false,favoritesOnly:false}];localStorage.setItem(key,JSON.stringify(prefs));});
    await reload();await wait(async()=>await page.locator('.profileListCount').innerText().then(text=>text.includes('10003')),'Actual rows loaded after reload',45000);await page.getByRole('combobox',{name:'保存的视图'}).selectOption('MISSING');await page.getByText('此视图关联的项目已删除或失去访问权限，未切换项目。',{exact:true}).waitFor();assert.match(await page.locator('.profileListCount').innerText(),/10003/);
    await button('删除视图').click();await page.locator('#ask-confirm').click();assert.equal(await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Deleted project'}).count(),0);
    await page.evaluate(()=>{window.__workspaceSet=Storage.prototype.setItem;Storage.prototype.setItem=function(k,v){if(k.startsWith('fury.workspace.profiles:local'))throw new DOMException('Fixture quota','QuotaExceededError');return window.__workspaceSet.call(this,k,v)}});
    const trigger=page.locator('.profileFavorite').first();await trigger.click();await button('重试保存偏好').waitFor();assert.equal(await trigger.getAttribute('aria-pressed'),'true');
    await page.evaluate(()=>{Storage.prototype.setItem=window.__workspaceSet});await button('重试保存偏好').click();await wait(async()=>await button('重试保存偏好').count()===0,'Failed storage write recovers explicitly');
    assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:team:fixture-other')).favorites.length),0,'Other operator scope is not changed');
    console.log('PROFILE_WORKSPACE_PREFERENCES: PASS (corrupt/reset, missing project, saved view deletion, quota failure/window-only state/retry, other operator scope preserved)');
  }
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  if(reloadAborts.length)console.log(`PASS explicit page reload cancelled ${reloadAborts.length} old requests; unexpected failures 0, page/console errors 0`);
} catch(error) {
  await page.screenshot({path:resolve('dist-win/profile-workspace-failed.png')});
  console.log('Fixture layout diagnostics:',await page.evaluate(()=>({size:[innerWidth,innerHeight],scroll:[document.querySelector('.tableWrap')?.scrollTop,document.querySelector('.tableWrap')?.scrollHeight],rows:[...document.querySelectorAll('tr[data-row] .name')].map(e=>e.textContent)})));
  throw error;
} finally {await browser.close()}
