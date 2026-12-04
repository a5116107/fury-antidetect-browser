// SPDX-License-Identifier: AGPL-3.0-or-later
// EW02 verifies only the isolated HTML prototype, not production functionality.
import assert from 'node:assert/strict';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import {existsSync,readdirSync,readFileSync} from 'node:fs';

const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const cache=join(process.env.LOCALAPPDATA,'ms-playwright');
const executablePath=readdirSync(cache).filter(n=>/^chromium-\d+$/.test(n)).sort((a,b)=>Number(b.split('-')[1])-Number(a.split('-')[1]))
 .flatMap(n=>[join(cache,n,'chrome-win64/chrome.exe'),join(cache,n,'chrome-win/chrome.exe')]).find(existsSync);
assert.ok(executablePath,'Reuse an installed Playwright browser; no download');
const source=resolve('docs/project/prototypes/environment-workspace.html');
const browser=await chromium.launch({executablePath,headless:true});
const errors=[],failed=[],remote=[];
const page=await browser.newPage({viewport:{width:1280,height:800}});
page.on('pageerror',e=>errors.push(e.message));
page.on('console',m=>{if(m.type()==='error')errors.push(m.text());});
page.on('requestfailed',r=>failed.push(r.url()));
page.on('request',r=>{if(/^https?:/.test(r.url()))remote.push(r.url());});
const button=(name,root=page)=>root.getByRole('button',{name,exact:true});
const modal=()=>page.getByRole('dialog');
const preview=async value=>{await page.locator('#preview-page').selectOption(value);};
const reset=async()=>{await button('重置演示').click();};
const profiles=()=>page.locator('tr[data-profile]');
try{
 await page.goto(pathToFileURL(source).href);
 await reset();
 await button('快速切换 Ctrl K').click();
 await modal().getByRole('textbox',{name:'搜索要切换的环境'}).fill('美国店铺 02');
 await modal().getByRole('button',{name:/美国店铺 02/}).click();
 await preview('switch');
 assert.match(await page.locator('#active-name').innerText(),/美国店铺 02/);
 await preview('environments');
 assert.match(await page.locator('tr[data-profile="p1"]').innerText(),/运行中/,'Switch preserves original running environment');
 assert.match(await page.locator('tr[data-profile="p2"]').innerText(),/运行中/);
 await page.keyboard.press('Control+k');
 await modal().getByRole('textbox',{name:'搜索要切换的环境'}).fill('独立测试');
 await page.keyboard.press('Enter');
 await preview('switch');
 assert.match(await page.locator('#active-name').innerText(),/独立测试环境/);
 await page.keyboard.press('Control+k');await page.keyboard.press('Escape');
 assert.equal(await page.locator('#sheet').evaluate(e=>e.open),false);
 console.log('EW02_SWITCH: PASS (button / Ctrl K / Enter / Escape; running and stopped; original session retained)');

 await reset();await preview('groups');
 await page.getByRole('textbox',{name:'新分组名称'}).fill('回归分组');
 await button('新建分组').click();
 await page.reload();await preview('groups');
 await button('重命名 回归分组').click();await modal().getByRole('textbox',{name:'分组名称'}).fill('交付分组');
 await button('保存名称',modal()).click();
 assert.equal(await button('删除 交付分组').count(),1);
 await preview('environments');
 await page.getByRole('checkbox',{name:'选择 美国店铺 02'}).check();
 await page.getByRole('textbox',{name:'搜索环境'}).fill('独立测试');
 assert.match(await page.locator('.selection').innerText(),/隐藏项/);
 await button('移到分组').click();
 await modal().locator('#move-group').selectOption({label:'交付分组'});
 await button('确认移组',modal()).click();
 await page.getByRole('textbox',{name:'搜索环境'}).fill('');
 const moved=page.locator('.group-section').filter({has:page.getByRole('button',{name:/交付分组/,exact:false})});
 assert.match(await moved.innerText(),/美国店铺 02/);
 await preview('groups');await button('删除 交付分组').click();await button('删除分组，保留环境',modal()).click();
 await preview('environments');
 assert.equal(await profiles().count(),5,'Deleting a group preserves all environments');
 await page.locator('#group-sort').selectOption('name-desc');
 const before=await page.locator('.group-header h2 button').allTextContents();
 await preview('groups');
 const first=(await page.locator('.rank-row strong').allTextContents())[0];
 await button('下移 '+first).click();await preview('environments');
 assert.equal(await page.locator('#group-sort').inputValue(),'manual');
 const after=await page.locator('.group-header h2 button').allTextContents();
 assert.notEqual(before[0],after[0],'Manual move starts from the actual visible sorted order');
 assert.match(after.at(-1),/未分组/);
 await page.locator('#profile-sort').selectOption('name');
 const names=await page.locator('.primary-name').allTextContents();
 assert.ok(names.indexOf('新加坡内容 2')<names.indexOf('新加坡内容 10'),'Natural numeric ordering');
 await page.locator('#profile-sort').selectOption('manual');
 await button('上移环境 新加坡内容 10').click();
 const manualNames=await page.locator('.primary-name').allTextContents();
 assert.ok(manualNames.indexOf('新加坡内容 10')<manualNames.indexOf('新加坡内容 2'));
 await page.getByRole('textbox',{name:'搜索环境'}).fill('新加坡内容 10');
 assert.equal(await button('上移环境 新加坡内容 10').isDisabled(),true,'Filtered manual reorder is disabled');
 await page.getByRole('textbox',{name:'搜索环境'}).fill('');
 await page.reload();
 assert.equal(await page.locator('#group-sort').inputValue(),'manual');
 assert.deepEqual(await page.locator('.primary-name').allTextContents(),manualNames,'Group and profile manual order persists');
 console.log('EW02_GROUPS: PASS (create / rename / persisted order / hidden selection / move / safe delete / numeric order)');

 await reset();await preview('cookies');
 assert.equal(await button('显示示例值').count(),1,'Reset restores masked values');
 assert.equal(await page.getByText('demo-session-not-a-real-token',{exact:true}).count(),0,'Secret values masked');
 await button('编辑 preferences shop.example.test').click();
 await modal().getByRole('textbox',{name:'Cookie 值'}).fill('en-US');
 await button('保存 Cookie',modal()).click();
 await page.reload();await preview('cookies');
 await button('显示示例值').click();assert.equal(await page.getByText('en-US',{exact:true}).count(),1);
 await button('导入').click();
 await modal().getByRole('textbox',{name:'Cookie 内容'}).fill('{"bad":true}');
 assert.equal(await button('导入有效项',modal()).isDisabled(),true);
 await modal().getByRole('textbox',{name:'Cookie 内容'}).fill('[{"name":"newCookie","value":"fixture","domain":"shop.example.test","path":"/"}]');
 assert.match(await modal().locator('#import-preview').innerText(),/JSON Cookie/);
 await button('导入有效项',modal()).click();
 await button('导入').click();
 await modal().getByRole('textbox',{name:'Cookie 内容'}).fill('headercookie=value');
 assert.equal(await button('导入有效项',modal()).isDisabled(),true);
 await modal().getByRole('textbox',{name:'导入目标站点'}).fill('shop.example.test');
 assert.match(await modal().locator('#import-preview').innerText(),/Cookie 请求头/);
 await button('导入有效项',modal()).click();
 await button('导入').click();
 await modal().getByRole('textbox',{name:'Cookie 内容'}).fill('shop.example.test\tFALSE\t/\tTRUE\t0\tnetscape\tfixture');
 assert.match(await modal().locator('#import-preview').innerText(),/Netscape/);
 await button('导入有效项',modal()).click();
 await page.getByRole('button',{name:'shop.example.test',exact:true}).click();
 await button('导出当前范围').click();
 const downloadPromise=page.waitForEvent('download');await button('保存示例 JSON',modal()).click();
 const download=await downloadPromise;assert.equal(download.suggestedFilename(),'fury-example-cookies.json');
 const content=JSON.parse(readFileSync(await download.path(),'utf8'));
 assert.equal(content.cookies.length,5);assert.ok(content.cookies.every(c=>c.domain==='shop.example.test'));
 await button('删除 newCookie shop.example.test').click();await button('确认删除此 Cookie',modal()).click();
 assert.equal(await page.getByText('newCookie',{exact:true}).count(),0);
 console.log('EW02_COOKIES: PASS (masked edit/reload; JSON/header/Netscape autodetection; invalid preview; scoped export/delete)');

 await reset();await preview('sites');
 await button('查看 shop.example.test').click();assert.match(await modal().innerText(),/当前标签/);
 await button('查看此站 Cookie',modal()).click();assert.equal(await page.getByRole('heading',{name:'Cookie',exact:true}).count(),1);
 await preview('cleanup');assert.equal(await page.locator('[data-clean-type="httpCache"]').isDisabled(),true);
 await button('预览清理范围').click();
 await page.locator('[data-clean-type="local"]').check();
 assert.equal(await button('确认清理示例数据').count(),0,'Changing scope invalidates plan');
 await button('预览清理范围').click();await button('确认清理示例数据').click();
 await preview('cookies');assert.equal(await page.getByText('shop.example.test',{exact:true}).count(),0);
 assert.ok(await page.getByText('help.example.test',{exact:true}).count()>0,'Other site retained');
 console.log('EW02_CLEANUP: PASS (history/current tabs separated; unsupported HTTP cache disabled; plan invalidation; other site retained)');

 await reset();await preview('reseed');
 assert.equal(await button('预览变化').count(),0,'Running environment guarded');
 await button('停止此示例环境').click();await button('停止并继续预览',modal()).click();
 await page.getByRole('radio',{name:/替换当前指纹/}).check();await button('预览变化').click();
 assert.equal(await page.getByRole('radio',{name:/替换当前指纹/}).isChecked(),true,'Choice survives preview');
 assert.equal(await button('确认重新生成').isDisabled(),true);
 await page.locator('#confirm-seed').check();await button('确认重新生成').click();
 assert.equal(await page.locator('[data-seed]').innerText(),'1702');
 await button('恢复上次指纹').click();assert.equal(await page.locator('[data-seed]').innerText(),'701');
 await page.getByRole('radio',{name:/创建新身份副本/}).check();await button('预览变化').click();
 await page.locator('#confirm-seed').check();await button('确认重新生成').click();
 await preview('cookies');assert.equal(await page.locator('tr[data-cookie]').count(),0,'New identity has no inherited cookies');
 console.log('EW02_RESEED: PASS (running guard; preview; explicit confirmation; replacement/recovery; clean identity copy)');

 await reset();
 let checked=0;
 for(const theme of ['dark','light']){
  if(await page.locator('html').getAttribute('data-theme')!==theme)await page.locator('#theme').click();
  for(const size of [{width:900,height:560},{width:1280,height:800},{width:640,height:480}]){
   await page.setViewportSize(size);
   for(const which of ['environments','groups','switch','reseed','cookies','sites','cleanup']){
    await preview(which);
    for(const state of ['normal','empty','loading','error']){
     await page.locator('#preview-state').selectOption(state);
     assert.ok(await page.locator('#screen').innerText());
     assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),[which,state,theme,size.width,'horizontal overflow'].join('/'));
     if(state!=='normal'){
      await button(state==='loading'?'取消等待':state==='error'?'重新读取':'返回示例').click();
      assert.equal(await page.locator('#preview-state').inputValue(),'normal');
     }
     checked++;
    }
    if(size.width===900&&['environments','cookies','cleanup'].includes(which)){
     await page.locator('#preview-state').selectOption('normal');
     await page.waitForFunction(()=>!document.querySelector('#feedback').textContent);
     await page.screenshot({path:resolve('dist-win/environment-workspace-'+which+'-'+theme+'-900.png'),fullPage:true});
    }
   }
  }
 }
 await reset();await page.setViewportSize({width:900,height:560});
 await button('快速切换 Ctrl K').focus();await page.keyboard.press('Enter');
 assert.equal(await page.getByRole('dialog').isVisible(),true);
 await page.keyboard.press('Escape');assert.equal(await button('快速切换 Ctrl K').evaluate(e=>e===document.activeElement),true);
 await page.emulateMedia({reducedMotion:'reduce'});await preview('groups');
 for(const theme of ['dark','light']){
 if(await page.locator('html').getAttribute('data-theme')!==theme)await page.locator('#theme').click();
 const ratios=await page.evaluate(()=>{
  const parse=x=>{const c=document.createElement('canvas').getContext('2d');c.fillStyle=x;const v=c.fillStyle;return v.match(/[a-f\d]{2}/gi).map(h=>parseInt(h,16)/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);};
  const lum=x=>{const [r,g,b]=parse(x);return .2126*r+.7152*g+.0722*b;};
  const vars=getComputedStyle(document.documentElement),ratio=(a,b)=>{const l1=lum(vars.getPropertyValue(a).trim()),l2=lum(vars.getPropertyValue(b).trim());return (Math.max(l1,l2)+.05)/(Math.min(l1,l2)+.05);};
  return [ratio('--text','--panel'),ratio('--muted','--panel'),ratio('--accent','--accent-bg')];
 });
 assert.ok(ratios.every(r=>r>=4.5),'Text and accent contrast pass current theme');
 }
 await page.setViewportSize({width:1280,height:800});
 for(const zoom of [1.5,2]){
  await page.evaluate(value=>document.documentElement.style.zoom=String(value),zoom);
  for(const which of ['environments','cookies','cleanup']){
   await preview(which);
   assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),'Zoom '+zoom+' / '+which);
  }
 }
 await page.evaluate(()=>document.documentElement.style.zoom='');
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);assert.deepEqual(remote,[]);
 console.log('EW02_VISUAL: PASS ('+checked+' page/state/theme/size combinations; keyboard focus; reduced motion; contrast; 6 screenshots; errors=0; remote requests=0)');
}catch(error){
 await page.screenshot({path:resolve('dist-win/environment-workspace-failure.png'),fullPage:true}).catch(()=>{});
 throw error;
}finally{await browser.close();}
