// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {inspectWorkspaceControl, inspectMovePreview} from './workspace-visual.mjs';
import {startGroupSample} from './group-interaction-timing.mjs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { readFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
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
const selectAll=page.locator('.tableWrap thead input[type=checkbox]');
const clearSelection=async()=>{
  await page.locator('.bulk').getByRole('button',{name:'清除',exact:true}).click();
  assert.equal(await page.locator('.bulk').count(),0);
  assert.equal(await selectAll.evaluate(el=>el.checked||el.indeterminate),false);
};
const checkBounds=async(name,first,last)=>{
  assert.equal(await button(`上移${name}`).isDisabled(),first,`First sibling: ${name}`);
  assert.equal(await button(`下移${name}`).isDisabled(),last,`Last sibling: ${name}`);
};
// Spacer heights and scroll offsets must both be in layout pixels.
const checkVirtualZoom=async(scroller,zoom,selector,count)=>{
  const lengths=await scroller.evaluate(async (el,{zoom,selector})=>{
    document.documentElement.style.zoom=String(zoom);
    const settle=()=>new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(done))));
    await settle();
    el.scrollTop=el.scrollHeight/2;
    await settle();
    const rows=[...el.querySelectorAll(selector)];
    const rowHeight=rows.reduce((sum,row)=>sum+row.offsetHeight,0)/rows.length;
    const height=el.querySelector('tbody').offsetHeight;
    return {rowHeight,height,rows:rows.length};
  },{zoom,selector});
  assert.ok(lengths.rows>0&&lengths.rows<100&&Math.abs(lengths.height/count-lengths.rowHeight)<=3,
    `Zoom ${zoom} must retain one logical row per item in ${selector}: ${JSON.stringify(lengths)}`);
};
const settings=async(theme)=>{await button('设置').click();if(theme)await button(theme).click();await button('完成').click()};
try {
  await page.waitForLoadState('domcontentloaded');
  await page.waitForFunction(()=>!!window.__TAURI_INTERNALS__);
  const expectedEntry=readFileSync(process.env.FURY_WORKSPACE_INDEX||new URL('../desktop/dist/index.html',import.meta.url),'utf8').match(/src="\/assets\/([^"/]+\.js)"/)[1];
  const loadedEntry=await page.locator('script[type=module][src]').getAttribute('src');
  assert.ok(loadedEntry.endsWith(`/assets/${expectedEntry}`),'The actual native window loaded the current built entry');
  console.log(`WORKSPACE_LOADED_ENTRY: PASS (${expectedEntry})`);
  if(mode==='vendor-proxies') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.getByRole('combobox').filter({hasText:'批量添加…'}).click();await page.getByRole('option',{name:'从其他指纹浏览器导入…',exact:true}).click();
    const vendor=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:/^从 .* 导入/})});
    await vendor.locator('#gl-vendor').click();await page.getByRole('option',{name:'AdsPower',exact:true}).click();await vendor.locator('#gl-base').fill(archive);
    await vendor.getByRole('button',{name:'显示环境',exact:true}).click();await vendor.getByRole('button',{name:'迁移 6 个',exact:true}).waitFor();
    assert.equal(await vendor.locator('tbody tr').count(),6);
    for(const secret of ['ACCOUNT-session-','CSV_PROXY_SECRET','CSV_CHANGED_SECRET'])assert.equal((await vendor.innerText()).includes(secret),false,'Migration preview contains no proxy credentials');
    await vendor.getByRole('button',{name:'迁移 6 个',exact:true}).click();await vendor.locator('.notice').filter({hasText:/^已迁移 6 个环境中的 6 个。/}).waitFor({timeout:30000});
    assert.equal(await vendor.locator('.notice li').count(),6);assert.equal(await vendor.locator('.notice li').filter({hasText:'代理未迁移：'}).count(),0,'No proxy was silently dropped or replaced; existing empty-Cookie notices remain valid');
    await vendor.getByRole('button',{name:'关闭',exact:true}).focus();await page.keyboard.press('Enter');await vendor.waitFor({state:'hidden'});
    console.log('VENDOR_PROXY_UI: PASS ordinary source/API selection, masked preview, six migrations, clean receipts and keyboard close; independent exact-identity readback follows');
  } else if(mode==='vendor-proxies-layout') {
    await settings(archive==='light'?'浅色':'深色');
    assert.equal(await page.locator('.tableWrap tr[data-row]').count(),6);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false,'Migration results never overflow the document');
    const width=await page.evaluate(()=>innerWidth);await page.screenshot({path:resolve(`dist-win/vendor-proxy-windows-${archive}-${width}.png`)});
    console.log(`VENDOR_PROXY_LAYOUT: PASS ${archive}/${width}px`);
  } else if(mode==='xlsx') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('en');await button('Done').click();
    const theme=async label=>{await page.getByRole('button',{name:'Settings',exact:true}).click();await page.getByRole('button',{name:label,exact:true}).click();await page.getByRole('button',{name:'Done',exact:true}).click()};
    const open=async()=>{await page.getByRole('combobox',{name:'Add many…',exact:true}).click();await page.getByRole('option',{name:'Import CSV…',exact:true}).click()};
    await theme('Dark');
    await page.locator('.sidebar').getByRole('button',{name:/^XLSX workspace/}).click();await page.getByRole('button',{name:/^XLSX imported\s*0$/}).click();
    await open();
    const csv=page.getByRole('dialog').filter({has:page.locator('#csv-text')}),input=csv.locator('input[type=file]');
    await csv.locator('#csv-text').fill('name,notes\nRetained input,not submitted');
    for(const [filename,error] of [['damaged.xlsx','This file is not a readable XLSX workbook.'],['large.xlsx','This workbook exceeds the import limits:'],['formula.xlsx','This workbook contains formulas.']]) {
      await input.setInputFiles(join(archive,filename));await csv.locator('.error').filter({hasText:error}).waitFor();
      assert.equal(await csv.locator('#csv-text').inputValue(),'name,notes\nRetained input,not submitted','Invalid workbooks preserve the previous input');
    }
    const largeText=Buffer.alloc(4*1024*1024+1,0x20);
    await input.setInputFiles({name:'large.txt',mimeType:'text/plain',buffer:largeText});
    await page.waitForFunction(()=>document.querySelector('#csv-text')?.value.length===4*1024*1024+1,undefined,{timeout:30000});
    assert.equal(await csv.locator('.error').count(),0,'The XLSX cap does not reduce existing text import support');
    await input.setInputFiles(join(archive,'profiles.xlsx'));const sheet=csv.getByRole('combobox',{name:'Worksheet',exact:true});await sheet.waitFor();
    assert.match(await sheet.innerText(),/Review first/);await csv.getByRole('button',{name:'Create 1',exact:true}).waitFor();
    const select=async label=>{await sheet.click();await page.getByRole('option',{name:label,exact:true}).click()};
    await select('Empty · 0');assert.equal(await csv.getByRole('button',{name:'Create 0',exact:true}).isEnabled(),false);
    await select('Import selected · 3');await csv.getByRole('button',{name:'Create 2',exact:true}).waitFor();
    assert.equal(await csv.locator('#csv-text').isVisible(),false,'File-derived raw login data stays collapsed until an explicit source edit');
    assert.equal(await csv.locator('.form').evaluate(el=>el.scrollWidth>el.clientWidth+1),false,'The modal form stays within its width; only the cell table can scroll');
    assert.equal((await csv.locator('.grid').innerText()).includes('XLSX_PROXY_SECRET'),false,'XLSX proxy credentials are masked in the ordinary preview');
    const retained=await csv.locator('#csv-text').inputValue();await input.setInputFiles(join(archive,'formula.xlsx'));
    await csv.locator('.error').filter({hasText:'This workbook contains formulas.'}).waitFor();assert.equal(await csv.locator('#csv-text').inputValue(),retained);
    await input.setInputFiles(join(archive,'profiles.xlsx'));await select('Import selected · 3');
    await page.screenshot({path:resolve('dist-win/xlsx-windows-preview-dark.png')});
    assert.equal(await csv.evaluate(el=>el.getBoundingClientRect().width<=innerWidth),true);
    await csv.getByRole('button',{name:'Create 2',exact:true}).click();await csv.locator('.notice').filter({hasText:/^2 profiles created\./}).waitFor();
    assert.equal(await sheet.isEnabled(),false,'A finished import cannot silently reset its receipt and create the selected sheet twice');
    assert.equal(await csv.locator('.notice li').count(),0);await csv.getByRole('button',{name:'Close',exact:true}).focus();await page.keyboard.press('Enter');await csv.waitFor({state:'hidden'});
    await theme('Light');await open();await input.setInputFiles(join(archive,'profiles.xlsx'));await select('Import selected · 3');
    await page.screenshot({path:resolve('dist-win/xlsx-windows-preview-light.png')});await csv.getByRole('button',{name:'Cancel',exact:true}).click();
    await open();
    await page.evaluate(()=>{
      const invoke=window.__TAURI_INTERNALS__.invoke;
      window.__xlsxOriginalInvoke=invoke;
      window.__TAURI_INTERNALS__.invoke=async(command,args)=>{const value=await invoke(command,args);if(command==='parse_profile_workbook')await new Promise(resolve=>setTimeout(resolve,1000));return value};
    });
    await csv.getByRole('button',{name:'Cancel',exact:true}).click();
    console.log('XLSX_WINDOWS_UI: PASS real native parser/file input; sheet isolation/empty/error/prior-input recovery/reselection/masked preview/normal creation and keyboard close');
  } else if(mode==='csv-proxies') {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.getByRole('combobox').filter({hasText:'批量添加…'}).click();await page.getByRole('option',{name:'导入 CSV…',exact:true}).click();
    const csv=page.getByRole('dialog').filter({has:page.locator('#csv-text')});
    const privateText='name,proxy,password,2fa,cookies,token,email password,notes\nPrivacy fixture,http://ACCOUNT:CSV_PROXY_SECRET@gateway.invalid:1080,LOGIN_SECRET,TOTP_SECRET,COOKIE_SECRET,TOKEN_SECRET,EMAIL_SECRET,Retained note';
    await csv.locator('#csv-text').fill(privateText);
    const privacy=csv.locator('.grid');await privacy.locator('tbody tr').waitFor();
    const cells=await privacy.locator('tbody td').allTextContents();
    assert.deepEqual(cells,['Privacy fixture',...Array(6).fill('••••••'),'Retained note']);
    for(const field of ['proxy','password','2fa','cookies','token','email password'])await privacy.getByRole('combobox',{name:field,exact:true}).selectOption('');
    assert.deepEqual(await privacy.locator('tbody td').allTextContents(),cells,'Ignoring any recognized sensitive source column keeps its preview masked');
    assert.equal(await csv.locator('#csv-text').inputValue(),privateText,'Editable source is retained; masking applies only to derived preview cells');
    await csv.locator('#csv-text').fill([
      'name,proxy',
      'CSV Existing,http://ACCOUNT-session-A:CSV_PROXY_SECRET@GATEWAY.INVALID:1080',
      'CSV Session B,http://ACCOUNT-session-B:CSV_PROXY_SECRET@gateway.invalid:1080',
      'CSV B repeat,http://ACCOUNT-session-%42:CSV_PROXY_SECRET@gateway.invalid:1080',
      'CSV Password,http://ACCOUNT-session-A:CSV_CHANGED_SECRET@gateway.invalid:1080',
      'CSV Protocol,socks5://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080',
      'CSV Named,Saved A',
      'CSV Ambiguous,Repeated label',
      'CSV Invalid,http://CSV_PRIVATE_INPUT_SECRET@bad host:99999',
    ].join('\n'));
    const preview=csv.locator('.grid');
    assert.equal(await preview.innerText().then(text=>text.includes('CSV_PROXY_SECRET')||text.includes('CSV_CHANGED_SECRET')||text.includes('ACCOUNT-session-')),false,'CSV preview never repeats proxy credentials or session identifiers');
    assert.equal(await preview.locator('tbody tr').first().locator('td').nth(1).innerText(),'••••••');
    await preview.getByRole('combobox',{name:'proxy',exact:true}).selectOption('');
    assert.equal(await preview.locator('tbody tr').first().locator('td').nth(1).innerText(),'••••••','Ignoring a credential column never unmasks its original contents');
    await preview.getByRole('combobox',{name:'proxy',exact:true}).selectOption('proxy');
    await csv.getByRole('button',{name:'创建 8 个',exact:true}).click();
    await csv.locator('.notice').filter({hasText:/^已创建 6 个环境。/}).waitFor({timeout:20000});
    await csv.getByText(/多个已保存代理使用相同名称/).waitFor();
    assert.equal((await csv.locator('.notice').last().innerText()).includes('CSV_PRIVATE_INPUT_SECRET'),false,'Rejected input is not echoed in the result');
    assert.equal(await csv.getByRole('button',{name:'关闭',exact:true}).isEnabled(),true);
    await csv.getByRole('button',{name:'关闭',exact:true}).focus();await page.keyboard.press('Enter');await csv.waitFor({state:'hidden'});
    console.log('CSV_PROXY_UI: PASS ordinary paste/column preview/import/result/row recovery and keyboard close; exact native backend readback follows');
  } else if(mode==='csv-proxies-layout') {
    await settings(archive==='light'?'浅色':'深色');
    const rows=page.locator('.tableWrap tr[data-row]');assert.equal(await rows.count(),6);
    const heights=await rows.evaluateAll(nodes=>nodes.map(node=>node.getBoundingClientRect().height));
    assert.ok(heights.every(height=>height<=100),`Proxy rows stay compact: ${heights}`);
    const labels=await page.locator('.proxyLabel').evaluateAll(nodes=>nodes.map(node=>({width:node.getBoundingClientRect().width,minimum:Math.min(node.scrollWidth,90)})));
    assert.ok(labels.length===6&&labels.every(label=>label.width>0&&label.width+1>=label.minimum),`Proxy labels fit short names and retain usable long-name width: ${JSON.stringify(labels)}`);
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1),false,'Only the table scrolls horizontally');
    const width=await page.evaluate(()=>innerWidth);
    await page.screenshot({path:resolve(`dist-win/csv-proxy-windows-${archive}-${width}.png`)});
    console.log(`CSV_PROXY_LAYOUT: PASS ${archive}/${width}px compact rows, readable proxy labels and table-only overflow`);
  } else if(mode.startsWith('tree-')) {
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button(mode.includes('light')?'浅色':'深色').click();await button('完成').click();
    await page.locator('.sidebar').getByRole('button',{name:/^Tree workspace/}).click();
    const nav=page.getByRole('region',{name:'业务分组'}),draft=()=>nav.getByRole('form');
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    const project=(await invoke('projects')).find(p=>p.name==='Tree workspace');
    const snapshot=()=>invoke('profile_groups',{origin:'local',projectId:project.id,edit:null});
    const group=name=>nav.getByRole('button',{name:new RegExp('^'+name+'(?:\\s+\\d+)?$')});
    const checkCounts=async expected=>{
      for(const [name,count] of Object.entries(expected)) assert.equal(await group(name).locator('.count').textContent(),String(count),`Subtree count: ${name}`);
    };
    const actionButton=name=>nav.getByRole('button',{name:name+'的分组操作',exact:true});
    const actions=name=>actionButton(name).click();
    const expectFocus=async (control,reason)=>wait(()=>control.evaluate(el=>document.activeElement===el),reason,3000);
    const create=async(name,parent)=>{if(parent){await actions(parent);await nav.getByRole('button',{name:'新建子组',exact:true}).click()}else await nav.getByRole('button',{name:'新建分组',exact:true}).click();await draft().getByRole('textbox',{name:'分组名称'}).fill(name);await draft().getByRole('button',{name:'保存',exact:true}).click();await draft().waitFor({state:'detached'});await group(name).waitFor()};
    if(mode==='tree-reopen'){
      const data=await snapshot(),branch=data.groups.find(g=>g.name==='Retained branch');assert.ok(branch);
      assert.equal((await nav.getByRole('button',{name:'展开 Retained branch 的子组',exact:true}).getAttribute('aria-expanded')),'false');
      assert.equal(await group('Branch level 2').count(),0);await nav.getByRole('button',{name:'展开 Retained branch 的子组',exact:true}).click();
      const leaf=data.groups.find(g=>g.name.startsWith('Long group'));
      await group(leaf.name).waitFor();assert.equal(data.groups.filter(g=>g.parent_id===branch.id).length,1);
      const siblings=data.groups.filter(g=>g.parent_id===null).sort((a,b)=>a.rank-b.rank).map(g=>g.name);
      assert.ok(siblings.indexOf('Europe sites')<siblings.indexOf('US sites'));
      console.log('GROUP_TREE_WINDOWS_REOPEN: PASS actual desktop exit/new process; exact five-level tree, shared sibling ranks and independent branch preference read back');
    }else if(mode==='tree-main'){
      await create('Operations');await create('US sites','Operations');await create('Pending','US sites');await create('Before refresh','Operations');
      const before=await snapshot();
      await checkCounts({Operations:0,'US sites':0,Pending:0,'未分组':1});
      const trigger=actionButton('US sites'),child=button('新建子组');
      const createRoot=nav.getByRole('button',{name:'新建分组',exact:true});
      const allGroups=nav.getByRole('button',{name:/^全部分组/});
      await createRoot.press('Enter');await draft().getByRole('button',{name:'取消',exact:true}).press('Enter');
      await expectFocus(createRoot,'Top-level cancellation returns focus to New group');
      await trigger.press('Enter');await child.press('Enter');
      await nav.getByRole('button',{name:'收起 Operations 的子组',exact:true}).click();
      await draft().getByRole('button',{name:'取消',exact:true}).press('Enter');
      await expectFocus(allGroups,'A collapsed opener falls back to All groups');
      await nav.getByRole('button',{name:'展开 Operations 的子组',exact:true}).click();
      await trigger.focus();await page.keyboard.press('Enter');await page.keyboard.press('Tab');
      await expectFocus(child,'Tab enters the actions for this group');
      assert.deepEqual(await snapshot(),before,'Cancelling drafts with visible or hidden openers has no side effects');
      const sibling=before.groups.find(g=>g.name==='Before refresh');
      let data=await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:before.revision,change:{action:'rename',id:sibling.id,name:'Europe sites'}}});
      await group('Europe sites').waitFor({timeout:12000});
      await expectFocus(child,'A background group refresh keeps focus inside the open menu');
      const names=Object.fromEntries(data.groups.map(g=>[g.name,g.id]));
      assert.equal(data.groups.find(g=>g.name==='Pending').parent_id,names['US sites']);
      await page.keyboard.press('Escape');
      assert.equal(await trigger.getAttribute('aria-expanded'),'false','Escape closes the active group actions');
      await expectFocus(trigger,'Escape returns to the group actions button');
      await page.keyboard.press('Space');await page.keyboard.press('Tab');await page.keyboard.press('Enter');
      await expectFocus(draft().getByRole('textbox'),'Subgroup draft takes focus');
      await draft().getByRole('button',{name:'取消',exact:true}).press('Enter');
      await expectFocus(trigger,'Cancelling a subgroup draft returns to the parent actions');
      await page.keyboard.press('Enter');
      const remove=nav.getByRole('button',{name:'删除分组',exact:true});
      await remove.press('Enter');await page.locator('#ask-confirm').press('Escape');
      await expectFocus(remove,'Cancelled deletion returns to the same group action');
      await page.keyboard.press('Escape');await expectFocus(trigger,'Closing the menu after cancellation');
      assert.deepEqual(await snapshot(),data,'Escape and cancellation leave the entire group tree unchanged');
      console.log('GROUP_TREE_WINDOWS_KEYBOARD: PASS external rename during focus, nested Escape, hidden opener, cancellation, unchanged snapshot');
      await row('Tree environment').getByRole('checkbox').check();await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption(names.Pending);
      const move=page.getByRole('dialog',{name:'移动所选到分组…',exact:true});await move.getByRole('button',{name:'确认移组',exact:true}).click();await move.getByText(/移组已保存并读回/).waitFor();await move.getByRole('button',{name:'关闭',exact:true}).click();await page.locator('.askScrim #ask-confirm').click();
      await group('Operations').click();assert.equal(await page.locator('tr[data-row]').count(),1,'Parent selection includes subtree without duplicate environments');
      await checkCounts({Operations:1,'US sites':1,Pending:1,'Europe sites':0,'未分组':0});
      await actions('Pending');await nav.getByRole('button',{name:'移动业务分组',exact:true}).click();await draft().getByRole('combobox',{name:'上级分组'}).selectOption('');await draft().getByRole('button',{name:'预览移动',exact:true}).click();await page.locator('.askScrim').getByRole('button',{name:'取消',exact:true}).click();assert.equal((await snapshot()).groups.find(g=>g.id===names.Pending).parent_id,names['US sites']);
      await draft().getByRole('button',{name:'预览移动',exact:true}).click();await page.locator('.askScrim #ask-confirm').click();await draft().waitFor({state:'detached'});assert.equal((await snapshot()).groups.find(g=>g.id===names.Pending).parent_id,null);
      await expectFocus(actionButton('Pending'),'Moving to another branch restores the relocated control');
      await checkCounts({Operations:0,'US sites':0,Pending:1,'未分组':0});
      console.log('GROUP_TREE_COUNTS: PASS direct membership, nested totals, child promotion and ungrouped');
      await allGroups.click();await nav.getByRole('combobox',{name:'分组排序'}).selectOption('manual:asc');
      await checkBounds('Operations',true,false);
      await checkBounds('Pending',false,true);
      await checkBounds('US sites',true,false);
      await checkBounds('Europe sites',false,true);
      const handle=page.getByRole('button',{name:'调整Europe sites顺序',exact:true});await handle.focus();await page.keyboard.press('Home');await wait(async()=>{const groups=(await snapshot()).groups.filter(g=>g.parent_id===names.Operations).sort((a,b)=>a.rank-b.rank);return groups[0].id===names['Europe sites']},'Sibling-only native keyboard ordering');
      await page.getByRole('button',{name:'折叠Pending',exact:true}).click();
      await nav.getByRole('button',{name:'收起 Operations 的子组',exact:true}).click();assert.equal(await group('Europe sites').count(),0);
      const saved=await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:local')));assert.equal(saved.grouping.treeCollapsed.length,1);
      assert.deepEqual(saved.grouping.collapsed.map(key=>key.split(':').at(-1)),[names.Pending],'Sidebar actions preserve the latest table fold');
      await page.getByRole('button',{name:'展开Pending',exact:true}).click();
      assert.equal(await group('Europe sites').count(),0,'Table actions preserve the sidebar fold');
      await reload();await page.locator('.sidebar').getByRole('button',{name:/^Tree workspace/}).click();assert.equal(await group('Europe sites').count(),0);await nav.getByRole('button',{name:'展开 Operations 的子组',exact:true}).click();
      await actions('Operations');await nav.getByRole('button',{name:'重命名分组',exact:true}).click();await draft().getByRole('textbox',{name:'分组名称'}).fill('Reviewed rename');
      data=await snapshot();await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:data.revision,change:{action:'rename',id:names.Pending,name:'Pending changed elsewhere'}}});await button('刷新分组').click();await wait(()=>draft().getByRole('button',{name:'保存',exact:true}).isDisabled(),'A refreshed conflicting revision blocks the retained draft');await draft().getByRole('button',{name:'读取最新分组并复核'}).click();await draft().getByRole('button',{name:'保存',exact:true}).click();await draft().waitFor({state:'detached'});
      await expectFocus(actionButton('Reviewed rename'),'A reviewed rename keeps focus by group identity');
      await actions('Reviewed rename');await nav.getByRole('button',{name:'删除分组',exact:true}).click();await page.getByText(/直接子组升为顶级/).waitFor();await page.locator('.askScrim #ask-confirm').click();await wait(async()=>!(await snapshot()).groups.some(g=>g.id===names.Operations),'Delete only the parent');
      await expectFocus(allGroups,'Deleting the group focuses All groups');
      data=await snapshot();assert.equal(data.groups.find(g=>g.id===names['US sites']).parent_id,null);assert.equal(data.members[0].group_id,names.Pending);
      await create('Retained branch');await create('Branch level 2','Retained branch');await create('Branch level 3','Branch level 2');await create('Branch level 4','Branch level 3');
      const longName='Long group name for the fifth level with a complete path';await create(longName,'Branch level 4');
      await actions(longName);assert.equal(await nav.getByRole('button',{name:'新建子组',exact:true}).isDisabled(),true);
      await nav.getByRole('button',{name:'移动业务分组',exact:true}).click();assert.equal(await draft().getByRole('combobox',{name:'上级分组'}).getByRole('option',{name:new RegExp(longName)}).count(),0);await draft().getByRole('button',{name:'取消',exact:true}).click();
      await create('US child','US sites');
      await actions('US sites');await nav.getByRole('button',{name:'移动业务分组',exact:true}).click();
      const parents=draft().getByRole('combobox',{name:'上级分组'});
      assert.equal(await parents.getByRole('option',{name:/Branch level 3$/}).count(),1,'Two levels fit under a third-level parent');
      assert.equal(await parents.getByRole('option',{name:/Branch level 4$/}).count(),0,'The deepest descendant would exceed five levels');
      assert.equal(await parents.getByRole('option',{name:/US sites/}).count(),0,'Neither the current group nor its children can be a parent');
      await draft().getByRole('button',{name:'取消',exact:true}).click();
      await nav.getByRole('button',{name:'新建分组',exact:true}).click();await draft().getByRole('textbox',{name:'分组名称'}).fill('US sites');await draft().getByRole('button',{name:'保存',exact:true}).click();await nav.getByRole('alert').waitFor();assert.equal(await draft().getByRole('textbox').inputValue(),'US sites');await draft().getByRole('button',{name:'取消',exact:true}).click();await nav.getByRole('button',{name:'刷新后核对',exact:true}).click();await nav.getByRole('alert').waitFor({state:'detached'});
      console.log('GROUP_TREE_WINDOWS_NATIVE: PASS actual create/subgroup/path assignment; parent selection; move confirm/cancel; sibling keyboard order; branch persistence/reload; stale draft review; parent delete preserves child/member');
    }else{
      const width=Number(mode.split('-').at(-1)),height=width===900?560:800;
      await wait(()=>page.evaluate(([w,h])=>Math.abs(innerWidth-w)<=2&&Math.abs(innerHeight-h)<=2,[width,height]),`Native window ${width}x${height}`);
      const leafName='Long group name for the fifth level with a complete path';
      const leaf=group(leafName),action=actionButton(leafName);
      await group('Retained branch').click();
      await page.mouse.move(0,0);
      let minimum=Infinity;
      try {
        for(const zoom of [1,1.5,2]) {
          await page.evaluate(z=>document.documentElement.style.zoom=String(z),zoom);
          for(const [target,control] of [['leaf',leaf],['actions',action],['refresh',button('刷新分组')]]) {
            if(target==='actions')await page.keyboard.press('Tab');else await control.focus();
            const observed=await control.evaluate(inspectWorkspaceControl);
            assert.equal(observed.zoom,zoom,mode);
            assert.equal(observed.target,target,mode);
            if(target==='refresh')minimum=Math.min(minimum,observed.minimum);
          }
          if(zoom===1)await page.screenshot({path:resolve('dist-win/group-tree-windows-'+mode.slice(5)+'.png')});
        }
      } finally {await page.evaluate(()=>document.documentElement.style.zoom='')}
      console.log(`GROUP_TREE_WINDOWS_VISUAL: PASS ${mode} page zoom 100/150/200%, level 5, Tab to actions, refresh, hit targets, no overflow, min contrast ${minimum.toFixed(2)}`);
      if(mode==='tree-light-1280')await nav.getByRole('button',{name:'收起 Retained branch 的子组',exact:true}).click();
    }
  } else if(mode.startsWith('switching')) {
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    const prefs=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:local')));
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.locator('.sidebar').getByRole('button',{name:/^Continuity workspace/}).click();await row('Continuity Alpha').waitFor();
    if(mode==='switching-minimum') {
      assert.deepEqual(await page.evaluate(()=>[innerWidth,innerHeight]),[900,560]);
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false,'Minimum supported native viewport has no page overflow');
      await page.keyboard.press('Control+k');await page.locator('.paletteInput').fill('Continuity');
      assert.equal(await page.locator('.paletteList').getByRole('button',{name:/^启动并切换 Continuity/}).count(),3);
      await page.screenshot({path:resolve('dist-win/environment-switch-minimum.png')});await page.keyboard.press('Escape');
      console.log('PROFILE_SWITCH_MINIMUM: PASS (900x560 normal command palette, keyboard focus, exact controls, no page overflow)');
    } else if(mode==='switching-restart') {
      const p=await prefs();assert.equal(p.grouping.recentProfiles.length,2);assert.equal(p.grouping.recentProfiles[0],`local:${(await invoke('profiles')).find(p=>p.name==='Continuity Beta').id}`);
      console.log('PROFILE_SWITCH_RESTART: PASS (actual native restart preserves successful switch history; all browsers explicitly stopped)');
    } else {
      const profiles=await invoke('profiles'),alpha=profiles.find(p=>p.name==='Continuity Alpha'),beta=profiles.find(p=>p.name==='Continuity Beta');
      const foreground=async id=>{
        const actual=await (await fetch(archive+'/foreground')).json();
        const text=execFileSync('powershell',['-NoProfile','-Command',`Get-CimInstance Win32_Process | Where-Object {$_.ProcessId -eq ${actual.pid}} | Select-Object -ExpandProperty CommandLine`],{encoding:'utf8',windowsHide:true});
        assert.ok(text.includes(id),'Independent OS foreground belongs to the selected profile directory');
      };
      const manager=async()=>{await fetch(archive+'/manager');await page.waitForTimeout(120)};
      const nativeClick=async (control,repeat=false)=>{
        await control.scrollIntoViewIfNeeded();
        await control.evaluate((el,repeat)=>{window.__nativeClick=null;el.addEventListener('click',event=>{window.__nativeClick={trusted:event.isTrusted,label:el.textContent};if(repeat)el.click()},{once:true})},repeat);
        const b=await control.boundingBox();assert.ok(b);
        const viewport=await page.evaluate(()=>({width:innerWidth,height:innerHeight}));
        const response=await (await fetch(`${archive}/click?x=${b.x+b.width/2}&y=${b.y+b.height/2}&width=${viewport.width}&height=${viewport.height}`)).json();
        await wait(async()=>await page.evaluate(()=>window.__nativeClick?.trusted),`Actual native input reaches the selected management control: ${JSON.stringify(response)}`);
      };
      await manager();await nativeClick(row(alpha.name).getByRole('button',{name:'启动并切换',exact:true}),true);
      await row(alpha.name).getByRole('button',{name:'切换',exact:true}).waitFor({timeout:30000});await foreground(alpha.id);
      assert.equal((await invoke('profiles')).filter(p=>p.running).length,1,'Repeated same-frame controls open exactly one run');
      const runA=await invoke('focus_profile',{profileId:alpha.id,origin:'local',expectedRunId:null});
      await manager();await nativeClick(row(beta.name).getByRole('button',{name:'启动并切换',exact:true}));
      await row(beta.name).getByRole('button',{name:'切换',exact:true}).waitFor({timeout:30000});await foreground(beta.id);
      const runB=await invoke('focus_profile',{profileId:beta.id,origin:'local',expectedRunId:null});
      await manager();await nativeClick(row(alpha.name).getByRole('button',{name:'切换',exact:true}));
      await wait(async()=> (await prefs()).grouping.recentProfiles[0]===`local:${alpha.id}`,'Actual native running switch completes without a second run');await foreground(alpha.id);
      assert.equal((await invoke('focus_profile',{profileId:alpha.id,origin:'local',expectedRunId:runA.run_id})).run_id,runA.run_id);
      assert.equal((await invoke('profiles')).filter(p=>p.running).length,2,'Switching retains both live environments');
      await manager();await row('Continuity refused').getByRole('button',{name:'启动并切换',exact:true}).click();
      await wait(async()=>await row('Continuity refused').getByRole('button',{name:'启动并切换',exact:true}).isEnabled(),'Failed target returns without closing either existing environment');
      assert.equal((await invoke('profiles')).filter(p=>p.running).length,2);assert.equal((await prefs()).grouping.recentProfiles.length,2);
      await manager();await page.keyboard.press('Control+k');await page.locator('.paletteInput').fill('Continuity Beta');await fetch(archive+'/enter');
      await wait(async()=> (await prefs()).grouping.recentProfiles[0]===`local:${beta.id}`,'Palette activation updates personal recent order');await foreground(beta.id);
      assert.equal((await invoke('focus_profile',{profileId:beta.id,origin:'local',expectedRunId:runB.run_id})).run_id,runB.run_id);
      await manager();await row(alpha.name).getByRole('button',{name:'停止',exact:true}).click();await row(alpha.name).getByRole('button',{name:'启动并切换',exact:true}).waitFor();
      assert.equal((await invoke('profiles')).filter(p=>p.running).length,1,'Explicit Stop closes only the selected profile');
      await row(beta.name).getByRole('button',{name:'停止',exact:true}).click();await row(beta.name).getByRole('button',{name:'启动并切换',exact:true}).waitFor();
      for(const theme of ['浅色','深色']){await settings(theme);await page.keyboard.press('Control+k');await page.screenshot({path:resolve(`dist-win/environment-switch-${theme==='浅色'?'light':'dark'}.png`)});await page.keyboard.press('Escape')}
      console.log('PROFILE_SWITCH_NATIVE: PASS (normal start/switch/explicit stop; actual foreground process; two run identities stable; double-click fence; failed target retains original runs; Ctrl+K activates without stop; recent history; themes)');
    }
  } else if(mode.startsWith('continuity')) {
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    const prefs=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:local')));
    if(mode==='continuity') {
      await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
      await settings('浅色');
      await page.locator('.sidebar').getByRole('button',{name:/^Continuity workspace/}).click();
      const project=(await invoke('projects')).find(p=>p.name==='Continuity workspace');
      await row('Continuity Alpha').waitFor();await row('Continuity Alpha').locator('.profileFavorite').click();
      const nav=page.getByRole('region',{name:'业务分组',exact:true});await nav.getByRole('button',{name:/^Continuity layout\s*1$/}).click();
      // Pick the stable section's explicit collapse control rather than a row's launch action.
      const section=page.locator('tr[data-group]').filter({hasText:'Continuity layout'});
      await section.getByRole('button',{name:'折叠Continuity layout',exact:true}).click();
      await button('保存视图').click();await page.locator('.askScrim input').fill('Continuity layout view');await page.locator('#ask-confirm').click();
      await nav.getByRole('button',{name:/^全部分组/}).click();
      // A no-proxy refusal exercises the genuine API result, not a mocked invoke.
      await row('Continuity refused').getByRole('button',{name:'启动并切换',exact:true}).click();
      await wait(async()=>await row('Continuity refused').getByRole('button',{name:'启动并切换',exact:true}).isEnabled(),'Actual refused launch returns');
      assert.equal((await prefs()).grouping.recentProfiles.length,0,'Refused launch never records activity');
      const start=async name=>{
        await row(name).getByRole('button',{name:'启动并切换',exact:true}).click();
        await row(name).getByRole('button',{name:'停止',exact:true}).waitFor({timeout:35000});
        await row(name).getByRole('button',{name:'停止',exact:true}).click();
        await row(name).getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:20000});
      };
      // Unfold the group if the stored display was collapsed.
      if(!await row('Continuity Alpha').count())await section.getByRole('button',{name:'展开Continuity layout',exact:true}).click();
      await start('Continuity Alpha');await start('Continuity Beta');
      const used=await prefs();assert.equal(used.grouping.recentProfiles.length,2);assert.equal(Object.keys(used.grouping.recentUsedAt).length,2);
      assert.equal('recentProfiles' in used.views[0].grouping,false,'Saved layout contains no activity snapshot');
      await page.getByRole('combobox',{name:'保存的视图'}).selectOption('');await page.getByRole('combobox',{name:'保存的视图'}).selectOption({label:'Continuity layout view'});
      assert.deepEqual((await prefs()).grouping.recentProfiles,used.grouping.recentProfiles,'Applying an older layout never rewinds activity');
      const snapshot=await invoke('profile_groups',{origin:'local',projectId:project.id,edit:null});
      await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:snapshot.revision,change:{action:'delete',id:snapshot.groups[0].id}}});
      await button('刷新分组').click();
      await wait(async()=>{const p=await prefs();return p.grouping.selected===null&&p.views[0].grouping.selected===null&&p.grouping.collapsed.length===0},'Successful exact-scope read repairs both live and saved stale group references');
      assert.equal((await prefs()).favorites.length,1);
      await page.keyboard.press('Control+k');
      const names=await page.locator('.paletteRow').allTextContents();assert.match(names[0],/Continuity Beta.*最近使用/);assert.match(names[1],/Continuity Alpha.*最近使用/);
      await page.keyboard.press('ArrowDown');assert.match(await page.locator('.paletteRow.on').innerText(),/Continuity Alpha/);await page.keyboard.press('ArrowUp');assert.match(await page.locator('.paletteRow.on').innerText(),/Continuity Beta/);
      await page.screenshot({path:resolve('dist-win/environment-workspace-continuity-light.png')});await page.keyboard.press('Escape');
      console.log('WORKSPACE_RECENT_NATIVE: PASS (genuine success/refusal; two persisted recent identities/timestamps; history-free view apply; exact project reference recovery; favorites retained)');
    } else {
      await page.locator('.sidebar').getByRole('button',{name:/^Continuity workspace/}).click();await row('Continuity Beta').waitFor();
      const p=await prefs();assert.equal(p.grouping.recentProfiles.length,2);assert.equal(p.favorites.length,1);assert.equal(p.views[0].name,'Continuity layout view');
      if(mode==='continuity-minimum')await settings('深色');
      await page.keyboard.press('Control+k');await page.locator('.paletteRow').first().waitFor();
      assert.match(await page.locator('.paletteRow').first().innerText(),/Continuity Beta.*最近使用/s);
      assert.equal(await page.locator('.palette').evaluate(e=>e.scrollWidth>e.clientWidth),false);
      await page.screenshot({path:resolve(`dist-win/environment-workspace-${mode}.png`)});await page.keyboard.press('Escape');
      console.log(`WORKSPACE_${mode.toUpperCase().replaceAll('-','_')}: PASS (normal persisted preferences; recent ordering; narrow theme/keyboard; no horizontal overflow)`);
      if(mode==='continuity-restart') {
        await page.evaluate(()=>{const key='fury.workspace.profiles:local',p=JSON.parse(localStorage.getItem(key));localStorage.setItem(key,JSON.stringify({...p,grouping:{version:99}}))});
        await reload();await button('保存恢复的分组偏好').waitFor();
        assert.equal(await button('重置工作台偏好').count(),0,'Group-only damage never offers a whole-workspace reset');
        await page.screenshot({path:resolve('dist-win/environment-workspace-group-recovery.png')});
        await button('保存恢复的分组偏好').click();
        const recovered=await prefs();assert.deepEqual(recovered.favorites,p.favorites);assert.deepEqual(recovered.columns,p.columns);assert.equal(recovered.views[0].name,p.views[0].name);
        await reload();await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:p.views[0].name,exact:true}).waitFor({state:'attached'});
        assert.equal(await button('保存恢复的分组偏好').count(),0);
        console.log('WORKSPACE_GROUP_RECOVERY_NATIVE: PASS (real persisted group corruption; targeted recovery control; favorites/columns/view preserved across reload)');
        await page.evaluate(()=>localStorage.setItem('fury.workspace.profiles:local','{unreadable-original'));
        await reload();await button('重置工作台偏好').waitFor();await page.locator('.sidebar').getByRole('button',{name:/^Continuity workspace/}).click();
        await row('Continuity Beta').getByRole('button',{name:'启动并切换',exact:true}).click();await row('Continuity Beta').getByRole('button',{name:'停止',exact:true}).waitFor({timeout:35000});
        await row('Continuity Beta').getByRole('button',{name:'停止',exact:true}).click();await row('Continuity Beta').getByRole('button',{name:'启动并切换',exact:true}).waitFor({timeout:20000});
        assert.equal(await page.evaluate(()=>localStorage.getItem('fury.workspace.profiles:local')),'{unreadable-original','A genuine successful launch never overwrites unreadable original preferences');
        await button('重置工作台偏好').click();assert.equal((await prefs()).version,1);
        console.log('WORKSPACE_UNREADABLE_ORIGINAL_NATIVE: PASS (real browser launch with damaged store; original bytes protected until explicit preference reset; browser identity unchanged)');
      }
    }
  } else if(mode==='groups-creation') {
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('完成').click();
    await page.locator('.sidebar').getByRole('button',{name:/^Creation workspace/}).click();
    const project=(await invoke('projects')).find(p=>p.name==='Creation workspace');
    const read=()=>invoke('profile_groups',{origin:'local',projectId:project.id,edit:null});
    const all=()=>invoke('profiles',{projectId:project.id,origin:'local'});
    const nav=page.getByRole('region',{name:'业务分组',exact:true});await nav.getByRole('button',{name:'新建分组',exact:true}).click();
    await nav.getByRole('textbox',{name:'分组名称',exact:true}).fill('Automatic group');await nav.getByRole('button',{name:'保存',exact:true}).click();
    await nav.getByRole('button',{name:/^Automatic group\s*0$/}).click();
    let group=(await read()).groups[0];
    await button('新建环境').click();const editor=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:'新建环境',exact:true})});
    await editor.locator('#p-name').fill('Created single fixture');assert.equal(await editor.getByRole('combobox',{name:'新环境所属分组'}).inputValue(),group.id);
    await editor.getByRole('tab',{name:'代理',exact:true}).click();
    await editor.getByRole('button',{name:'创建',exact:true}).click();await editor.waitFor({state:'hidden'});
    await wait(async()=> (await read()).members.length===1&&(await read()).members[0].group_id===group.id,'Normal single create automatically joins the current group');
    const bulk=async(label)=>{await page.getByRole('combobox').filter({hasText:'批量添加…'}).click();await page.getByRole('option',{name:label,exact:true}).click()};
    await bulk('批量创建…');const batch=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:/^批量创建/})});await batch.locator('#bp-count').fill('2');await batch.locator('#bp-pattern').fill('Created batch {n}');
    assert.equal(await batch.getByRole('combobox',{name:'新环境所属分组'}).inputValue(),group.id);await batch.getByRole('button',{name:'创建 2 个',exact:true}).click();
    await batch.getByText('已将 2 个新建环境归入所选分组。',{exact:true}).waitFor();await batch.getByRole('button',{name:'完成',exact:true}).click();
    await bulk('导入 CSV…');const csv=page.getByRole('dialog').filter({has:page.locator('#csv-text')});await csv.locator('#csv-text').fill('name,notes\nCreated CSV fixture,retained CSV note');
    await csv.getByRole('button',{name:'创建 1 个',exact:true}).click();await csv.getByText('已将 1 个新建环境归入所选分组。',{exact:true}).waitFor();await csv.getByRole('button',{name:'关闭',exact:true}).click();
    await bulk('从其他指纹浏览器导入…');const vendor=page.getByRole('dialog').filter({has:page.getByRole('heading',{name:/^从 .* 导入/})});await vendor.locator('#gl-vendor').click();await page.getByRole('option',{name:'AdsPower',exact:true}).click();await vendor.locator('#gl-base').fill(archive);
    await vendor.getByRole('button',{name:'显示环境',exact:true}).click();await vendor.getByRole('button',{name:'迁移 1 个',exact:true}).click();await vendor.getByText('已将 1 个新建环境归入所选分组。',{exact:true}).waitFor();await vendor.getByRole('button',{name:'关闭',exact:true}).click();
    assert.equal((await all()).length,5);
    await bulk('批量创建…');await batch.locator('#bp-count').fill('1');await batch.locator('#bp-pattern').fill('Created once recovery');
    const before=await read();await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:before.revision,change:{action:'delete',id:group.id}}});
    await batch.getByRole('button',{name:'创建 1 个',exact:true}).click();await batch.getByRole('button',{name:'仅重试归组',exact:true}).waitFor();
    assert.equal((await all()).length,6,'A failed post-create step still reports the already-created environment');
    const failed=await read();const recreated=await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:failed.revision,change:{action:'create',name:'Automatic group'}}});
    // The original target identity is gone: retry must neither create again
    // nor silently substitute a new same-named group.
    await batch.getByRole('button',{name:'仅重试归组',exact:true}).click();await wait(async()=>await batch.getByRole('button',{name:'仅重试归组',exact:true}).isEnabled(),'Grouping retry finishes with the original missing target preserved');
    assert.equal((await all()).length,6);assert.ok((await read()).members.every(m=>m.group_id===null));
    await page.screenshot({path:resolve('dist-win/environment-group-created-recovery-native.png')});await batch.getByRole('button',{name:'完成',exact:true}).click();await page.locator('#ask-confirm').click();
    const rows=await all(),extra=rows.find(p=>p.name==='Created once recovery 1');await invoke('delete_profile',{id:extra.id,origin:'local'});
    await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:(await read()).revision,change:{action:'assign',profile_ids:rows.filter(p=>p.id!==extra.id).map(p=>p.id),group_id:recreated.groups[0].id}}});
    console.log('GROUP_CREATION_NATIVE: PASS (normal single/batch/CSV/vendor default group and readback; missing-target recovery retains created IDs, never repeats creation and never substitutes a same-name group; normal explicit close)');
  } else if(mode.startsWith('groups')) {
    const invoke=(command,args={})=>page.evaluate(([command,args])=>window.__TAURI_INTERNALS__.invoke(command,args),[command,args]);
    if(mode==='groups'||mode==='groups-performance'||mode==='groups-preview'){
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
      await page.locator('.profileGroupDraft').getByRole('button',{name:'读取最新分组并复核',exact:true}).click();
      await wait(async()=>await page.locator('.profileGroupDraft').getByRole('button',{name:'保存',exact:true}).isEnabled(),'Fresh group revision permits reviewed retry');await saveDraft();
      await nav.getByRole('button',{name:'Daily work的分组操作',exact:true}).waitFor();
      await page.getByRole('combobox',{name:'分组排序',exact:true}).selectOption('manual:desc');
      assert.equal(await page.getByRole('button',{name:'上移Group 2',exact:true}).isDisabled(),true,'A reversed display never guesses a manual neighbour direction');
      await page.getByRole('combobox',{name:'分组排序',exact:true}).selectOption('manual:asc');
      await page.getByRole('button',{name:'上移Group 2',exact:true}).click();
      await wait(async()=>(await read()).groups[0].name==='Group 2','Native group order independently read back');
      const groupRow=name=>page.locator('tr[data-group]').filter({has:page.locator('strong').filter({hasText:new RegExp(`^${name}$`)})});
      const handle=name=>page.getByRole('button',{name:`调整${name}顺序`,exact:true});
      await handle('Group 10').dragTo(groupRow('Group 2'),{targetPosition:{x:16,y:8}});
      await wait(async()=>(await read()).groups[0].name==='Group 10','Real group drag writes the neighbour gap');
      await handle('Group 10').focus();await page.keyboard.press('End');
      await wait(async()=>(await read()).groups.at(-1).name==='Group 10','Group keyboard End moves to last business group, never after ungrouped');
      await handle('Group 10').focus();await page.keyboard.press('Home');
      await wait(async()=>(await read()).groups[0].name==='Group 10','Group keyboard Home moves to first business group');
      await page.getByRole('button',{name:'上移Group 2',exact:true}).click();
      await wait(async()=>(await read()).groups[0].name==='Group 2','Normal group control restores the initial test sequence');
      await nav.getByRole('button',{name:/^Group 10\s*4$/}).click();
      await page.getByRole('combobox',{name:'环境排序',exact:true}).selectOption('manual');
      const group=(await read()).groups.find(g=>g.name==='Group 10');
      let members=(await read()).members.filter(m=>m.group_id===group.id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));
      assert.deepEqual(await rowKeys(),members.map(m=>'local:'+m.profile_id));
      await page.getByRole('button',{name:'上移Account 10',exact:true}).click();
      await wait(async()=>{members=(await read()).members.filter(m=>m.group_id===group.id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));return JSON.stringify(await rowKeys())===JSON.stringify(members.map(m=>'local:'+m.profile_id))},'Neighbour profile order saved and rendered');
      const memberIds=async()=> (await read()).members.filter(m=>m.group_id===group.id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id)).map(m=>m.profile_id);
      const fixtureProfiles=await invoke('profiles',{projectId:project.id,origin:'local'}),account=fixtureProfiles.find(p=>p.name==='Account 10').id,peer=fixtureProfiles.find(p=>p.name==='Account 2').id;
      const beforeMenu=await read();
      const order=handle('Account 10');
      await order.focus();await page.keyboard.press('Enter');await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(()=>document.activeElement.closest('.profileOrderOptions')!==null),true);
      await page.keyboard.press('Escape');
      assert.ok(await order.evaluate(el=>document.activeElement===el&&!el.closest('details').open),'Escape returns to the row order control');
      assert.deepEqual(await read(),beforeMenu,'Dismissing the row menu keeps the original ranks and revision');
      console.log('GROUP_ORDER_MENU_KEYBOARD: PASS Escape returns to the same row without a write');
      await order.click();await page.getByRole('button',{name:'置底Account 10',exact:true}).click();
      await wait(async()=>(await memberIds()).at(-1)===account,'Ordinary bottom menu persists its gap');
      await handle('Account 10').focus();await page.keyboard.press('Home');
      await wait(async()=>(await memberIds())[0]===account,'Profile Home persists its gap');
      await wait(async()=>await handle('Account 10').evaluate(e=>document.activeElement===e),'Keyboard focus follows the same environment identity');
      await page.keyboard.press('End');await wait(async()=>(await memberIds()).at(-1)===account,'Profile End persists its gap');
      await handle('Account 10').dragTo(row('Account 2'),{targetPosition:{x:16,y:8}});
      await wait(async()=>{const ids=await memberIds();return ids.indexOf(account)+1===ids.indexOf(peer)},'Real profile drag moves before the target in its current group');
      let unchanged=(await read()).revision;
      await nav.getByRole('button',{name:/^全部分组/}).click();
      await handle('Account 10').dragTo(groupRow('Group 2'),{targetPosition:{x:16,y:8}});
      assert.equal((await read()).revision,unchanged,'Dragging never performs implicit cross-group assignment');
      await nav.getByRole('button',{name:/^Group 10\s*4$/}).click();
      const beginDrag=async()=>{await handle('Account 10').scrollIntoViewIfNeeded();const box=await handle('Account 10').boundingBox();await page.mouse.move(box.x+box.width/2,box.y+box.height/2);await page.mouse.down();await page.mouse.move(box.x+box.width/2+15,box.y+box.height/2+15,{steps:6});};
      await beginDrag();await page.keyboard.press('Escape');await page.mouse.up();
      assert.equal((await read()).revision,unchanged,'Escape cancels the real drag without writing');
      await beginDrag();
      const gesture=(await read());await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:gesture.revision,change:{action:'create',name:'Gesture peer'}}});
      const destination=await row('Account 2').boundingBox();await page.mouse.move(destination.x+24,destination.y+destination.height-8,{steps:8});await page.mouse.up();
      await page.getByText(/Account 10.*顺序修改尚未保存/).waitFor();
      assert.ok((await memberIds()).indexOf(account)<(await memberIds()).indexOf(peer),'A stale gesture retains intent, not a speculative reordered array');
      assert.equal(await button('重试已核对的排序').isDisabled(),true);
      await button('刷新分组').click();await wait(async()=>await button('重试已核对的排序').isEnabled(),'Explicit refresh enables a reviewed retry');await button('重试已核对的排序').click();
      await wait(async()=>(await memberIds()).at(-1)===account,'Reviewed retry resolves the preserved semantic target against the latest sequence');
      await nav.getByRole('button',{name:'Gesture peer的分组操作',exact:true}).click();await nav.getByRole('button',{name:'删除分组',exact:true}).click();await page.locator('#ask-confirm').click();
      await wait(async()=>!(await read()).groups.some(g=>g.name==='Gesture peer'),'Gesture peer fixture removed through normal controls');
      console.log('GROUP_ORDER_INTERACTION: PASS (real group/profile drag; menu top/bottom; keyboard Home/End with focus; escape/cross-group guards; stale gesture CAS and explicit reviewed retry)');
      await page.getByRole('button',{name:'状态',exact:true}).click();
      const liveStatus=(await invoke('profiles',{projectId:project.id,origin:'local'})).find(p=>p.id===account),stableKeys=await rowKeys();
      await handle('Account 10').focus();
      await invoke('patch_profile_metadata',{id:account,origin:'local',edit:{expected:{status:liveStatus.status,tags:liveStatus.tags,notes:liveStatus.notes},changes:{status:'aaa-fixture'}}});
      await row('Account 10').getByText('aaa-fixture',{exact:true}).waitFor();
      assert.deepEqual(await rowKeys(),stableKeys,'Live status values update without moving the keyboard interaction target');
      await page.getByText('正在操作列表，顺序更新将在操作结束后显示。',{exact:true}).waitFor();
      await search().focus();await wait(async()=>(await rowKeys())[0]==='local:'+account,'Leaving the list releases the waiting business sort');
      await invoke('patch_profile_metadata',{id:account,origin:'local',edit:{expected:{status:'aaa-fixture',tags:liveStatus.tags,notes:liveStatus.notes},changes:{status:liveStatus.status}}});
      await wait(async()=> !(await row('Account 10').innerText()).includes('aaa-fixture'),'The original status is independently restored');
      console.log('GROUP_ORDER_LIVE_FREEZE: PASS (real IPC status mutation/poll read; row contents current; focused order held; release applies sorted order; original annotation restored)');
      await page.getByRole('button',{name:'名称',exact:true}).click();
      let named=await rowKeys();await page.getByRole('button',{name:'名称',exact:true}).click();
      const descending=await rowKeys();assert.deepEqual(descending.slice(0,2),named.slice(-2),'Equal names retain persistent rank under descending business order');
      await reload();await page.locator('.sidebar').getByRole('button',{name:/^Group workspace/}).click();await nav.getByRole('button',{name:/^全部分组/}).waitFor();
      await wait(async()=>JSON.stringify(await rowKeys())===JSON.stringify(descending),'Reopening reads the saved group selection and sort after its scoped environment response');
      await search().fill('Account 10');assert.equal(await page.getByRole('button',{name:'上移Account 10',exact:true}).isDisabled(),true,'Filtered rows never guess a shared reorder');await search().fill('');
      await page.getByRole('checkbox',{name:'Account 10',exact:true}).check();
      const moveDialog=()=>page.getByRole('dialog',{name:'移动所选到分组…',exact:true});
      await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption('~ungrouped');
      assert.match(await moveDialog().innerText(),/原分组[\s\S]*Group 10[\s\S]*未分组/,'The preview names the exact source and destination before writing');
      await page.screenshot({path:resolve('dist-win/environment-group-move-preview-native.png')});
      let moveSnapshot=await read();const movePeer=moveSnapshot.groups.find(g=>g.name==='External peer');
      await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:moveSnapshot.revision,change:{action:'rename',id:movePeer.id,name:movePeer.name}}});
      await moveDialog().getByRole('button',{name:'确认移组',exact:true}).click();await moveDialog().getByText(/移组结果尚未确认/).waitFor();
      assert.equal((await read()).members.find(m=>m.profile_id===account).group_id,group.id,'A stale preview writes nothing');
      await moveDialog().getByRole('button',{name:'刷新后核对',exact:true}).click();await moveDialog().getByRole('button',{name:'确认移组',exact:true}).click();
      await wait(async()=>await page.getByRole('checkbox',{name:'Account 10',exact:true}).count()===0,'Moved profile leaves the selected group, not the project');
      await moveDialog().getByRole('button',{name:'恢复原分组',exact:true}).click();await page.locator('#ask-confirm').click();
      await moveDialog().getByText(/原分组已恢复并读回/).waitFor();
      assert.equal((await read()).members.find(m=>m.profile_id===account).group_id,group.id,'Ordinary undo independently restores the original group');
      await moveDialog().getByRole('button',{name:'关闭',exact:true}).click();
      await page.getByRole('checkbox',{name:'Account 10',exact:true}).check();
      await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption('~ungrouped');await moveDialog().getByRole('button',{name:'确认移组',exact:true}).click();
      await moveDialog().getByText(/移组已保存并读回/).waitFor();
      moveSnapshot=await read();await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:moveSnapshot.revision,change:{action:'rename',id:movePeer.id,name:movePeer.name}}});
      await moveDialog().getByText(/恢复已暂停，避免覆盖后续操作/).waitFor();
      assert.equal(await moveDialog().getByRole('button',{name:'恢复原分组',exact:true}).isDisabled(),true);
      await moveDialog().getByRole('button',{name:'刷新后核对',exact:true}).click();
      assert.equal(await moveDialog().getByRole('button',{name:'恢复原分组',exact:true}).isDisabled(),true,'Refresh must not rebase an undo over a later group edit');
      await moveDialog().getByRole('button',{name:'关闭',exact:true}).click();await page.locator('#ask-confirm').click();
      const independent=await read();const profiles=await invoke('profiles',{projectId:project.id,origin:'local'});
      const moved=profiles.find(p=>p.name==='Account 10');assert.equal(independent.members.find(m=>m.profile_id===moved.id).group_id,null);
      await nav.getByRole('button',{name:/^全部分组/}).click();
      await nav.getByRole('button',{name:'External peer的分组操作',exact:true}).click();await nav.getByRole('button',{name:'删除分组',exact:true}).click();
      await page.locator('#ask-confirm').click();await wait(async()=>!(await read()).groups.some(g=>g.name==='External peer'),'Normal group delete retains all environments');
      assert.equal((await invoke('profiles',{projectId:project.id,origin:'local'})).length,4);
      for(const name of ['Account 10','Account 2'])await page.getByRole('checkbox',{name,exact:true}).check();
      const multiBefore=await read(),multiTarget=multiBefore.groups.find(g=>g.name==='Group 2');
      await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption(multiTarget.id);await moveDialog().getByRole('button',{name:'确认移组',exact:true}).click();
      await moveDialog().getByText(/移组已保存并读回/).waitFor();await moveDialog().getByRole('button',{name:'恢复原分组',exact:true}).click();await page.locator('#ask-confirm').click();
      await moveDialog().getByText(/原分组已恢复并读回/).waitFor();
      for(const id of [account,peer])assert.equal((await read()).members.find(m=>m.profile_id===id).group_id,multiBefore.members.find(m=>m.profile_id===id).group_id,'Multi-source undo retains each original group');
      await moveDialog().getByRole('button',{name:'关闭',exact:true}).click();
      console.log('GROUP_MOVE_REVIEW_UNDO: PASS (normal preview; stale preview zero-write/refresh/retry; save/readback/undo; later edit disables undo even after refresh; multi-source restoration without changing browser data)');
      // The table stays focused and all four keys survive both external moves.
      // A freeze based on key presence alone would leave the row under the old heading.
      const currentHeading=()=>row('Account 10').evaluate(el=>{
        let header=el.previousElementSibling;
        while(header&&!header.hasAttribute('data-group')) header=header.previousElementSibling;
        return header?.querySelector('strong')?.textContent;
      });
      assert.equal(await currentHeading(),'未分组');
      await row('Account 2').getByRole('checkbox').focus();
      for(const [target,heading] of [[multiTarget.id,'Group 2'],[null,'未分组']]){
        await invoke('profile_groups',{origin:'local',projectId:project.id,edit:{expected_revision:(await read()).revision,change:{action:'assign',profile_ids:[account],group_id:target}}});
        await wait(async()=>await currentHeading()===heading,`Live group membership: ${heading}`);
        assert.equal((await rowKeys()).length,4);
        assert.ok(await row('Account 2').getByRole('checkbox').evaluate(el=>el===document.activeElement));
      }
      console.log('GROUP_ORDER_LIVE_MEMBERSHIP: PASS external move and return while focused with unchanged row count');
      await page.getByRole('button',{name:'折叠Group 10',exact:true}).click();
      assert.equal(await page.getByRole('checkbox',{name:'Account 2',exact:true}).count(),0);
      await page.screenshot({path:resolve('dist-win/environment-groups-workspace-native-dark.png')});
      console.log('GROUP_WORKSPACE_NATIVE: PASS (ordinary CRUD/conflict draft/retry; group and profile rank readback; selection move/delete preservation; filtered reorder guard; saved group sort; original table)');
    } else if(mode==='groups-overview') {
      await page.getByRole('button',{name:'展开Group 10',exact:true}).click();
      await page.locator('.sidebar nav').getByRole('button',{name:'环境',exact:true}).click();
      await wait(async()=> await page.locator('tr[data-project-section]').count()===3,'Master list shows three actual source/project partitions');
      await wait(async()=> await page.locator('tr[data-group] strong').filter({hasText:'分组待核对'}).count()===0,'All required metadata was actually read, including the no-project scope');
      const all=await invoke('profiles',{projectId:null,origin:null});
      assert.equal(new Set(await rowKeys()).size,6,'No duplicate profile rows from project headings');
      const observed=await page.locator('.tableWrap tbody').evaluate(body=>{let scope;return [...body.children].flatMap(row=>{if(row.dataset.projectSection)scope=row.dataset.projectSection;return row.dataset.profileKey?[[row.dataset.profileKey,scope]]:[]})});
      for(const profile of all)assert.equal(observed.find(([key])=>key==='local:'+profile.id)?.[1],`local:${profile.project_id??'~root'}:~project`,'Every visible row stays in its own project/source partition');
      await page.getByRole('checkbox',{name:'Overview peer',exact:true}).check();
      assert.ok(await selectAll.evaluate(el=>el.indeterminate));
      await page.getByRole('button',{name:'折叠Group workspace',exact:true}).click();
      assert.equal(await page.locator('tr[data-row]').count(),2,'Collapsing one project does not hide peers in other scopes');
      assert.equal(await page.getByRole('checkbox',{name:'Overview peer',exact:true}).isChecked(),false,'Collapsing a scope explicitly clears selection');
      assert.equal(await selectAll.evaluate(el=>el.indeterminate||el.checked),false);
      await selectAll.check();
      assert.match(await page.locator('.profileListCount').innerText(),/显示 2 \/ 共 6 个环境 · 已选 2 个/);
      assert.equal(await page.locator('tr[data-row].picked').count(),2);
      await selectAll.uncheck();
      assert.equal(await page.locator('.bulk').count(),0);
      console.log('GROUP_OVERVIEW_SELECTION: PASS partial, cleared on collapse, select only both visible rows out of six, clear all');
      await reload();await page.getByRole('button',{name:'展开Group workspace',exact:true}).waitFor();
      await page.getByRole('button',{name:'展开Group workspace',exact:true}).click();
      await search().fill('Overview peer');await wait(async()=> (await rowKeys()).length===1,'Master search retains source partitions and only matching rows');
      await selectAll.check();
      assert.match(await page.locator('.profileListCount').innerText(),/显示 1 \/ 共 6 个环境 · 已选 1 个/);
      await page.getByRole('button',{name:'折叠Other workspace',exact:true}).click();
      assert.match(await page.locator('.profileListCount').innerText(),/显示 0 \/ 共 6 个环境 · 已选 0 个/);
      assert.equal(await selectAll.evaluate(el=>el.indeterminate||el.checked),false);
      await page.getByRole('button',{name:'展开Other workspace',exact:true}).click();
      await selectAll.check();
      await page.evaluate(()=>{
        const observer=new MutationObserver(()=>{
          if(document.querySelectorAll('tr[data-row]').length!==6)return;
          observer.disconnect();
          window.selectionOnReset={bulk:!!document.querySelector('.bulk'),picked:document.querySelectorAll('tr[data-row].picked').length};
        });
        observer.observe(document.querySelector('.tableWrap tbody'),{childList:true,subtree:true});
      });
      await search().fill('');
      await wait(async()=> (await rowKeys()).length===6,'Clearing the filter restores all six rows');
      assert.deepEqual(await page.evaluate(()=>window.selectionOnReset),{bulk:false,picked:0},'No stale selection on the first unfiltered render');
      assert.equal(await page.locator('.bulk').count(),0);
      assert.equal(await selectAll.evaluate(el=>el.indeterminate||el.checked),false);
      console.log('GROUP_FILTER_SELECTION: PASS one match, all matches collapsed, clear on filter reset');
      await page.screenshot({path:resolve('dist-win/environment-group-overview-native.png')});
      await page.locator('.sidebar').getByRole('button',{name:/^Group workspace/}).click();await page.getByRole('button',{name:'折叠Group 10',exact:true}).click();
      console.log('GROUP_MASTER_OVERVIEW: PASS (actual two projects plus no-project source; metadata readback; single list/no duplicate rows; project collapse/reload; filter and ID selection; no cross-scope writes)');
    } else if(mode==='groups-minimum') {
      await settings('浅色');
      await page.getByRole('checkbox',{name:'Account 10',exact:true}).check();
      await page.getByRole('combobox',{name:'移动所选到分组…',exact:true}).selectOption((await read()).groups.find(g=>g.name==='Group 2').id);
      const narrowMove=page.getByRole('dialog',{name:'移动所选到分组…',exact:true});await narrowMove.waitFor();
      assert.equal(await narrowMove.evaluate(el=>{const box=el.getBoundingClientRect();return box.width<innerWidth&&box.height<innerHeight*.9}),true,'A one-row preview fits its contents at the native minimum size');
      await page.keyboard.press('Tab');assert.equal(await narrowMove.evaluate(el=>el.contains(document.activeElement)),true,'Keyboard stays inside the move preview');
      await page.screenshot({path:resolve('dist-win/environment-group-move-preview-native-light-900.png')});await page.keyboard.press('Escape');await narrowMove.waitFor({state:'hidden'});
      await page.getByRole('button',{name:'展开Group 10',exact:true}).focus();await page.keyboard.press('Enter');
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
    } else if(mode==='groups-performance') {
      const snapshot=await read();
      assert.equal(snapshot.groups.length,100);assert.equal(snapshot.members.length,10000);
      const group=snapshot.groups.find(g=>g.name==='Scale group 000');
      assert.equal(group.profile_count,1000);
      const count=page.locator('.profileListCount'),first=page.locator('tr[data-row] input[type=checkbox]').first();
      await count.filter({hasText:'10000 / 共 10000'}).waitFor();await first.waitFor();
      const results={};
      await page.evaluate(()=>{
        window.longTasks=[];
        window.groupDomPeak=0;
        window.groupDomObserver=new MutationObserver(()=>{window.groupDomPeak=Math.max(window.groupDomPeak,document.querySelectorAll('.tableWrap tr[data-row]').length)});
        window.groupDomObserver.observe(document.querySelector('.tableWrap tbody'),{childList:true});
        if(!PerformanceObserver.supportedEntryTypes.includes('longtask'))throw Error('Long task timing unavailable');
        window.observer=new PerformanceObserver(list=>window.longTasks.push(...list.getEntries().map(e=>e.duration)));
        window.observer.observe({type:'longtask'});
      });
      // Observe the specific DOM result before counting a paint opportunity.
      // Keep automation latency and the separate IPC readback out of feedback time.
      const measure=async(label,control,event,act,expected)=>{
        await control.evaluate(startGroupSample,{label,event,expected});
        await act();
        const elapsed=await page.evaluate(()=>window.__furyGroupSample);
        assert.ok(elapsed>0,`Missing ${label} event or DOM feedback`);(results[label]??=[]).push(elapsed);
      };
      for(let i=0;i<20;i++){
        const query=i%2?'':'Scale 00001';
        await measure('filter',search(),'input',()=>search().fill(query),query?1:10000);
      }
      const toggle=page.locator('tr[data-group]').filter({hasText:'Scale group 000'}).locator('button[aria-expanded]').first();
      for(let i=0;i<20;i++)await measure('collapse',toggle,'click',()=>toggle.click(),i%2?10000:9000);
      await nav.getByRole('button',{name:/^Scale group 000\s*1000$/}).click();
      await count.filter({hasText:'显示 1000 / 共 10000'}).waitFor();
      const sort=page.getByRole('combobox',{name:'环境排序',exact:true});
      for(let i=0;i<20;i++){
        const key=i%2?'name':'manual';
        await measure('sort',sort,'change',()=>sort.selectOption(key),key==='manual'?'Scale 00999':'Scale 00000');
        assert.equal(await page.locator('tr[data-row] [data-order-handle]').first().getAttribute('aria-disabled'),String(key!=='manual'));
      }
      const dialog=page.locator('.profileGroupMove'),picker=page.getByRole('combobox',{name:'移动所选到分组…',exact:true});
      const destination=snapshot.groups.find(g=>g.profile_count===0);
      const memberIds=(data,id)=>data.members.filter(m=>m.group_id===id).map(m=>m.profile_id).sort();
      const selected=memberIds(snapshot,group.id);
      assert.equal(selected.length,1000);
      for(let i=0;i<3;i++){
        await selectAll.check();
        await measure('movePreview',picker,'change',()=>picker.selectOption(destination.id));
        const scroller=dialog.locator('.profileGroupMoveRows');
        assert.equal(await scroller.locator('table').getAttribute('aria-rowcount'),'1001');
        assert.ok(await scroller.locator('[data-move-row]').count()<80,'Preview bounds the mounted rows');
        await scroller.focus();await page.keyboard.press('Control+End');
        await scroller.locator('[data-move-row][aria-rowindex="1001"]').waitFor();
        await page.keyboard.press('Control+Home');
        await scroller.locator('[data-move-row][aria-rowindex="2"]').waitFor();
        const confirm=dialog.getByRole('button',{name:'确认移组',exact:true});
        await measure('moveFeedback',confirm,'click',()=>confirm.click());
        await dialog.getByText(/移组已保存并读回/).waitFor();
        assert.deepEqual(memberIds(await read(),destination.id),selected);
        await dialog.getByRole('button',{name:'恢复原分组',exact:true}).click();await page.locator('#ask-confirm').click();
        await dialog.getByText(/原分组已恢复并读回/).waitFor();
        assert.deepEqual(memberIds(await read(),group.id),selected);
        await dialog.getByRole('button',{name:'关闭',exact:true}).click();
      }
      const peak=await page.evaluate(()=>{window.groupDomObserver.disconnect();return window.groupDomPeak});
      assert.ok(peak<80,`Virtual list reset mounted ${peak} profiles`);
      console.log('GROUP_VIRTUAL_DOM_PEAK',peak);
      const tasks=await page.evaluate(()=>{
        const pending=window.observer.takeRecords().map(entry=>entry.duration);
        window.observer.disconnect();return window.longTasks.concat(pending);
      });
      const stats=values=>{
        const ordered=[...values].sort((a,b)=>a-b),p=q=>Math.ceil(ordered[Math.ceil(q*ordered.length)-1]);
        return {n:values.length,first:Math.ceil(values[0]),p50:p(.5),p95:p(.95),max:p(1)};
      };
      const timings=Object.fromEntries(Object.entries(results).map(([key,values])=>[key,stats(values)]));
      console.log('GROUP_PERFORMANCE_MS',JSON.stringify({engine:browser.version(),timings,longTasks:tasks.length?stats(tasks):null}));
      assert.ok(timings.filter.p95<=300&&timings.sort.p95<=300,'Filtering and sorting p95 must be within 300ms');
      assert.ok(Math.max(timings.collapse.max,timings.movePreview.max,timings.moveFeedback.max)<=150,'Click feedback must be within 150ms');
      assert.ok(tasks.every(t=>t<=200),'Main thread exceeded 200ms');
    } else if(mode==='groups-preview') {
      const width=Number(archive),height=width===900?560:800;
      assert.deepEqual(await page.evaluate(()=>[innerWidth,innerHeight]),[width,height]);
      const before=await read(),destination=before.groups.find(g=>g.profile_count===0);
      await nav.getByRole('button',{name:/^全部分组/}).click();
      const count=page.locator('.profileListCount');
      await count.filter({hasText:'显示 10000 / 共 10000'}).waitFor();
      // The second heading is outside the initial slice, after 1,000 real rows.
      await page.locator('.tableWrap').evaluate((el,total)=>{
        const body=el.querySelector('tbody');
        el.scrollTop+=body.getBoundingClientRect().top-el.getBoundingClientRect().top+body.offsetHeight*1000/total;
      },before.members.length+before.groups.length+1);
      const fold=page.locator('tr[data-group]').filter({hasText:'Scale group 001'}).locator('button[aria-expanded]');
      await fold.scrollIntoViewIfNeeded();await fold.focus();
      await page.evaluate(()=>{
        const observe=ResizeObserver.prototype.observe;
        let attached=0;
        ResizeObserver.prototype.observe=function(target,...args){
          if(target.matches('.tableWrap table.grid'))attached++;
          return observe.call(this,target,...args);
        };
        window.finishFoldProbe=()=>{ResizeObserver.prototype.observe=observe;delete window.finishFoldProbe;return attached};
      });
      let attached;
      try {
        for(const [expanded,shown] of [['false',9000],['true',10000]]) {
          await page.keyboard.press('Enter');
          await count.filter({hasText:`显示 ${shown} / 共 10000`}).waitFor();
          const active=await page.evaluate(()=>{
            const el=document.activeElement,rect=el.getBoundingClientRect();
            return {name:el.getAttribute('aria-label'),expanded:el.getAttribute('aria-expanded'),
              hit:el.contains(document.elementFromPoint(rect.x+rect.width/2,rect.y+rect.height/2)),top:document.querySelector('.tableWrap').scrollTop};
          });
          assert.ok(active.expanded===expanded&&active.name?.endsWith('Scale group 001')&&active.hit&&active.top>0,`Lost fold target ${JSON.stringify(active)}`);
        }
      } finally {
        attached=await page.evaluate(()=>window.finishFoldProbe());
        console.log('GROUP_FOLD_OBSERVER_ATTACHMENTS',attached);
      }
      assert.equal(attached,0,'Changing the row count must reuse the existing table observer');
      console.log(`GROUP_FOLD_FOCUS: PASS ${width}x${height} second group, keyboard collapse/expand, pointer hit, stable observer`);
      await nav.getByRole('button',{name:/^Scale group 000\s*1000$/}).click();
      await page.locator('.profileListCount').filter({hasText:'显示 1000 / 共 10000'}).waitFor();
      const dialog=page.locator('.profileGroupMove'),picker=page.getByRole('combobox',{name:'移动所选到分组…',exact:true});
      for(const theme of ['浅色','深色']) {
        await settings(theme);await selectAll.check();await picker.selectOption(destination.id);
        const scroller=dialog.locator('.profileGroupMoveRows');
        const close=dialog.getByRole('button',{name:'关闭',exact:true});
        assert.equal(await scroller.locator('table').getAttribute('aria-rowcount'),'1001');
        try {
          for(const zoom of [1,1.5,2]) {
            await checkVirtualZoom(scroller,zoom,'tr[data-move-row]',1000);
            await scroller.focus();
            for(const [key,index,target] of [['End',1001,'last'],['Home',2,'first']]) {
              await page.keyboard.press(`Control+${key}`);
              await scroller.locator(`[aria-rowindex="${index}"]`).waitFor();
              assert.deepEqual(await scroller.evaluate(inspectMovePreview),{zoom,target});
            }
            await page.keyboard.press('Tab');
            assert.ok(await close.evaluate(el=>el===document.activeElement),'Tab must reach Close inside the preview');
          }
        } finally {await page.evaluate(()=>document.documentElement.style.zoom='')}
        await page.keyboard.press('Enter');await dialog.waitFor({state:'hidden'});
        assert.deepEqual(await read(),before,'Closing a preview must preserve the revision, groups and members');
      }
      console.log(`GROUP_PREVIEW_KEYBOARD: PASS ${width}x${height} both themes, 100/150/200% zoom, first/last name hit, Tab to Close, unchanged snapshot`);

    } else if(mode==='groups-scale') {
      assert.equal((await read()).groups.length,100,'One hundred actual persisted business groups, not synthetic DOM headings');
      const begin=performance.now();await button('刷新分组').click();
      await wait(async()=> (await page.locator('.profileListCount').innerText()).includes('10004'),'Full real 10k project read',25000);
      const rendered=await page.locator('tr[data-row]').count();assert.ok(rendered<100,'Same table virtualizes grouped rows');
      await search().fill('Scale 09999');await page.getByRole('checkbox',{name:'Scale 09999',exact:true}).waitFor();await search().fill('');
      await page.locator('.tableWrap').evaluate(e=>{e.scrollTop=e.scrollHeight});await page.getByRole('checkbox',{name:'Scale 09999',exact:true}).waitFor();
      console.log(`GROUP_WORKSPACE_10K: PASS (100 real groups; ${(performance.now()-begin).toFixed(0)}ms refresh/search/end flow; ${rendered} profile DOM rows; one virtual list)`);
      await nav.getByRole('button',{name:/^Scale group 000\s*1000$/}).click();
      await page.getByRole('combobox',{name:'环境排序',exact:true}).selectOption('manual');
      const virtualHandle=()=>page.getByRole('button',{name:'调整Scale 00000顺序',exact:true});
      await wait(async()=>await virtualHandle().getAttribute('aria-disabled')==='false','Manual sort is actually rendered and its complete-scope control is enabled before keyboard input');
      await checkBounds('Scale 00000',true,false);
      const rows=page.locator('tr[data-row]');
      const mountedName=entry=>entry.locator('input[type=checkbox]').getAttribute('aria-label');
      await checkBounds(await mountedName(rows.last()),false,false);
      try {
        for(const zoom of [1.5,2]) {
          await checkVirtualZoom(page.locator('.tableWrap'),zoom,'tr[data-row]',1001);
          await page.locator('.tableWrap').evaluate(el=>{el.scrollTop=el.scrollHeight});
          await row('Scale 00999').waitFor();
        }
      } finally {
        await page.locator('.tableWrap').evaluate(el=>{document.documentElement.style.zoom='';el.scrollTop=0});
      }
      await virtualHandle().waitFor();
      console.log('GROUP_ORDER_VIRTUAL_ZOOM: PASS 150/200% logical height, middle, last and return');
      const scaleId=(await invoke('profiles',{projectId:project.id,origin:'local'})).find(p=>p.name==='Scale 00000').id;
      const storedIndex=async()=>{const receipt=await read(),membership=receipt.members.find(m=>m.profile_id===scaleId),sequence=receipt.members.filter(m=>m.group_id===membership.group_id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));return {index:sequence.findIndex(m=>m.profile_id===scaleId),revision:receipt.revision};};
      for(let round=0;round<5;round++) {
        await virtualHandle().focus();await wait(async()=>await virtualHandle().evaluate(el=>document.activeElement===el),'Keyboard is actually focused on the named order handle');await page.keyboard.press('End');
        await wait(async()=>(await storedIndex()).index===999,'An independent Agent read confirms the actual End write before UI/focus acceptance');
        await wait(async()=>await page.locator('tr[data-row]').last().innerText().then(text=>text.includes('Scale 00000')),'Keyboard End reaches a persisted destination outside the original virtual slice');
        await wait(async()=>await virtualHandle().evaluate(el=>document.activeElement===el),'Focus follows the same ID across virtual slices');
        if(round===0){
          await checkBounds('Scale 00000',false,true);
          await checkBounds(await mountedName(rows.first()),false,false);
        }
        await page.keyboard.press('Home');
        await wait(async()=>(await storedIndex()).index===0,'An independent Agent read confirms the actual Home write before UI/focus acceptance');
        await wait(async()=>await page.locator('tr[data-row]').first().innerText().then(text=>text.includes('Scale 00000')),'Keyboard Home returns from the far virtual slice');
      }
      assert.ok(await page.locator('tr[data-row]').count()<100);
      console.log('GROUP_ORDER_VIRTUAL_FOCUS: PASS (1000-member actual group; five End/Home round trips cross virtual slices; persisted order and stable focus; bounded DOM)');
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
    const stages=page.getByRole('combobox',{name:'全部阶段',exact:true});
    await page.getByRole('checkbox',{name:'已打开（0）',exact:true}).waitFor();
    await stages.click();await page.getByRole('option',{name:'新建 (3)',exact:true}).click();
    assert.equal(await page.locator('.tableWrap tr[data-row]').count(),3);
    await button('清除筛选').click();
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
    await clearSelection();
    await stages.click();await page.getByRole('option',{name:'新建 (3)',exact:true}).waitFor();await page.keyboard.press('Escape');
    console.log('PROFILE_WORKSPACE_COUNTS: PASS open and stage totals, stage filter and undo refresh');
    await row('Workspace Alpha').getByRole('checkbox',{name:'Workspace Alpha',exact:true}).check();
    await search().fill('Workspace Beta');assert.equal(await page.locator('.bulk').count(),0,'Filter changes clear hidden selection');
    await stages.click();await page.getByRole('option',{name:'新建 (3)',exact:true}).waitFor();await page.keyboard.press('Escape');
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
    await clearSelection();await button('刷新').click();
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
      const columns=page.locator('.profileColumnMenu summary');
      const snapshot=()=>page.evaluate(()=>localStorage.getItem('fury.workspace.profiles:local'));
      const before=await snapshot();
      await columns.focus();await page.keyboard.press('Enter');await page.keyboard.press('Tab');
      assert.ok(await page.evaluate(()=>document.activeElement.matches('.profileColumnMenu input')));
      await page.keyboard.press('Escape');
      assert.ok(await columns.evaluate(el=>document.activeElement===el&&!el.parentElement.open),'Escape returns to Display columns');
      await page.keyboard.press('Space');await page.keyboard.press('Tab');
      await search().focus();assert.equal(await search().evaluate(e=>document.activeElement===e),true);
      assert.equal(await columns.evaluate(el=>el.parentElement.open),false,'Leaving the column menu keeps the toolbar clear');
      assert.equal(await snapshot(),before,'Dismissing the column menu keeps preferences unchanged');
      console.log(`WORKSPACE_COLUMN_KEYBOARD: PASS ${key} Escape, focus exit and unchanged preferences`);
      await page.screenshot({path:resolve(`dist-win/profile-workspace-minimum-${key}.png`)});
      await page.locator('.tableWrap tr[data-row]').first().getByRole('checkbox').check();await button('批量编辑标记').click();
      await page.getByRole('checkbox',{name:'修改备注'}).check();await page.locator('#annotations-notes').fill('Unsaved fixture');
      await page.locator('#annotations-notes').press('Escape');await page.locator('.askScrim #ask-confirm').click();await page.locator('.profileAnnotations').waitFor({state:'detached'});
      await clearSelection();
    }
    console.log('PROFILE_WORKSPACE_MINIMUM: PASS (dark/light 900x560, labeled controls, keyboard focus and no control overflow)');
  } else if(mode==='restart') {
    await search().waitFor();await page.getByRole('button',{name:'取消收藏：Workspace Alpha',exact:true}).waitFor();
    const view=await page.getByRole('combobox',{name:'保存的视图'}).getByRole('option',{name:'Daily work',exact:true}).getAttribute('value');await page.getByRole('combobox',{name:'保存的视图'}).selectOption(view);
    await wait(async()=>await page.locator('.tableWrap tr[data-row]').count()===1,'Restarted view waits for the scoped profile read');assert.equal(await page.locator('.tableWrap thead').getByRole('button',{name:'代理',exact:true}).count(),0);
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
    await page.evaluate(()=>{localStorage.setItem('fury.workspace.profiles:team:fixture-other','{"version":1,"favorites":[],"views":[],"columns":[],"sort":{"key":null,"dir":"asc"}}');localStorage.setItem('fury.workspace.profiles:local','{broken');});
    await reload();await button('重置工作台偏好').waitFor();await button('重置工作台偏好').click();await wait(async()=>await button('重置工作台偏好').count()===0,'Corrupt preference recovery affects presentation only');
    await page.evaluate(()=>{const key='fury.workspace.profiles:local';const prefs=JSON.parse(localStorage.getItem(key));prefs.views=[{id:'MISSING',name:'Deleted project',project:{id:'missing-project',origin:'local'},columns:prefs.columns,sort:prefs.sort,query:'',tag:'',stage:'',openOnly:false,favoritesOnly:false}];localStorage.setItem(key,JSON.stringify(prefs));});
    await reload();await wait(async()=>await page.locator('.profileListCount').innerText().then(text=>text.includes('10003')),'Actual rows loaded after reload',45000);await page.getByRole('combobox',{name:'保存的视图'}).selectOption('MISSING');await page.getByText('此视图关联的项目已删除或失去访问权限，未切换项目。',{exact:true}).waitFor();assert.match(await page.locator('.profileListCount').innerText(),/10003/);
    assert.ok(await button('更新视图').isDisabled(),'Missing projects cannot be overwritten by the current filters');
    assert.ok(await button('重命名视图').isEnabled());
    const views=page.getByRole('combobox',{name:'保存的视图'});
    const remove=button('删除视图');
    await remove.focus();await page.keyboard.press('Enter');await page.locator('#ask-confirm').press('Escape');
    await wait(()=>remove.evaluate(el=>document.activeElement===el),'Cancelling returns focus to Delete view');
    assert.equal(await views.inputValue(),'MISSING');
    await page.keyboard.press('Enter');await page.locator('#ask-confirm').press('Enter');
    await remove.waitFor({state:'detached'});
    assert.equal(await views.getByRole('option',{name:'Deleted project'}).count(),0);
    assert.ok(await views.evaluate(el=>document.activeElement===el),'Deletion returns focus to Saved views');
    console.log('WORKSPACE_VIEW_KEYBOARD: PASS cancel retains view and focus, delete returns to selector');
    assert.equal(await page.getByText('此视图关联的项目已删除或失去访问权限，未切换项目。',{exact:true}).count(),0);
    await page.evaluate(()=>{window.__workspaceSet=Storage.prototype.setItem;Storage.prototype.setItem=function(k,v){if(k.startsWith('fury.workspace.profiles:local'))throw new DOMException('Fixture quota','QuotaExceededError');return window.__workspaceSet.call(this,k,v)}});
    const trigger=page.locator('.profileFavorite').first();await trigger.click();await button('重试保存偏好').waitFor();assert.equal(await trigger.getAttribute('aria-pressed'),'true');
    await page.evaluate(()=>{Storage.prototype.setItem=window.__workspaceSet});await button('重试保存偏好').click();await wait(async()=>await button('重试保存偏好').count()===0,'Failed storage write recovers explicitly');
    assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:team:fixture-other')).favorites.length),0,'Other operator scope is not changed');
    console.log('PROFILE_WORKSPACE_PREFERENCES: PASS (corrupt/reset, missing project, saved view deletion, quota failure/window-only state/retry, other operator scope preserved)');
  }
  assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
  if(reloadAborts.length)console.log(`PASS explicit page reload cancelled ${reloadAborts.length} old requests; unexpected failures 0, page/console errors 0`);
} catch(error) {
  if(mode!=='groups-performance'&&mode!=='groups-preview')await page.screenshot({path:resolve('dist-win/profile-workspace-failed.png')});
  console.log('Fixture layout diagnostics:',await page.evaluate(()=>({size:[innerWidth,innerHeight],scroll:[document.querySelector('.tableWrap')?.scrollTop,document.querySelector('.tableWrap')?.scrollHeight],rows:[...document.querySelectorAll('tr[data-row] .name')].map(e=>e.textContent)})));
  if(mode==='groups-scale')console.log('VIRTUAL_FAILURE_BACKING_STATE',await page.evaluate(async()=>{const invoke=(command,args)=>window.__TAURI_INTERNALS__.invoke(command,args),projects=await invoke('projects',{}),project=projects.find(p=>p.name==='Group workspace'),rows=await invoke('profiles',{projectId:project.id,origin:'local'}),id=rows.find(p=>p.name==='Scale 00000').id,snapshot=await invoke('profile_groups',{projectId:project.id,origin:'local',edit:null}),member=snapshot.members.find(m=>m.profile_id===id),seq=snapshot.members.filter(m=>m.group_id===member.group_id).sort((a,b)=>a.rank-b.rank||a.profile_id.localeCompare(b.profile_id));return {index:seq.findIndex(m=>m.profile_id===id),group:member.group_id,events:window.__groupKeys,focus:document.activeElement?.outerHTML,status:[...document.querySelectorAll('[role="status"], [role="alert"]')].map(e=>e.textContent)}}));
  throw error;
} finally {await browser.close()}
