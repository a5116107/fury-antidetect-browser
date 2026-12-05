// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual packaged Cookie import controls and independent browser readback.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {homedir} from 'node:os';
import {join,resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,id,width]=process.argv.slice(2),browser=await chromium.connectOverCDP(endpoint),page=browser.contexts()[0].pages()[0];
const previewRequests=[];page.on('request',r=>{if(r.url().endsWith('/manage_cookies')){try{const b=JSON.parse(r.postData()||'{}'),op=b.operation;if(op?.action==='import_preview')previewRequests.push({offset:op.offset??0,hasToken:!!op.token,expires:op.token?.expires_at,hash:createHash('sha256').update(JSON.stringify(op.input)).digest('hex')});}catch{}}});
const errors=[],failed=[];page.on('pageerror',e=>errors.push(e.message));page.on('console',m=>{if(m.type()==='error')errors.push(m.text())});page.on('requestfailed',r=>failed.push(r.failure()?.errorText));
const invoke=(command,args={})=>page.evaluate(([c,a])=>window.__TAURI_INTERNALS__.invoke(c,a),[command,args]);
const button=name=>page.getByRole('button',{name,exact:true});
try{
 await page.waitForLoadState('domcontentloaded');
 const entry=readFileSync(new URL('../desktop/dist/index.html',import.meta.url),'utf8').match(/src="\/assets\/([^"]+)"/)[1];
 assert.ok((await page.locator('script[type=module]').getAttribute('src')).endsWith('/assets/'+entry));
 await page.getByRole('button',{name:/^(设置|Settings)$/}).click();await page.getByRole('combobox',{name:/^(语言|Language)$/}).selectOption('zh');await button('深色').click();await button('完成').click();
 assert.equal(await page.evaluate(()=>document.documentElement.dataset.theme),'dark');
 const profile=(await invoke('profiles')).find(p=>p.id===id);assert.ok(profile);
 await page.locator('#profile-search').fill(profile.name);
 const row=page.locator('tr[data-row]').filter({has:page.getByRole('checkbox',{name:profile.name,exact:true})});
 if(!(await row.getByRole('checkbox').isChecked()))await row.getByRole('checkbox').check();
 await button('网站与数据').click();
 const modal=page.getByRole('dialog').filter({has:page.locator('#ck-title')}),mButton=name=>modal.getByRole('button',{name,exact:true});
 await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();
 const input=page.locator('#cookie-import-input');
 await input.fill('Cookie: discarded=NATIVE_DISCARDED_SECRET');
 await modal.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'取消',exact:true}).click();
 assert.ok((await input.inputValue()).includes('NATIVE_DISCARDED_SECRET'));
 await modal.getByRole('tab').first().click();
 await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'丢弃草稿',exact:true}).click();
 await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();assert.equal(await input.inputValue(),'','Discarding a tab draft releases the secret input');
 await input.fill('Cookie: native_import_a=NATIVE_SECRET; native_import_b=SECOND_SECRET');
 await mButton('预览导入').click();await modal.getByText('共识别 2 条记录',{exact:true}).waitFor();
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isDisabled(),true);
 await page.locator('#cookie-import-target').fill('https://www.check.invalid/');await mButton('预览导入').click();
 await modal.getByRole('checkbox',{name:'确认导入所选 2 条，并更新其中匹配的已有记录。',exact:true}).waitFor();
 assert.equal(await mButton('导入 2 条').isDisabled(),true);assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('NATIVE_SECRET'));
 await modal.getByRole('checkbox',{name:'确认导入所选 2 条，并更新其中匹配的已有记录。',exact:true}).check();await mButton('导入 2 条').click();
 await modal.getByText('导入已核对',{exact:true}).waitFor();
 const exported=await invoke('export_cookies',{id,origin:'local'});
 assert.equal(exported.cookies.find(c=>c.name==='native_import_a')?.value,'NATIVE_SECRET');
 assert.equal(exported.cookies.find(c=>c.name==='native_import_a')?.domain,'www.check.invalid');assert.equal(exported.cookies.find(c=>c.name==='native_import_a')?.session,true);
 assert.equal(await input.inputValue(),'','Successful input secrets are released from the editor');assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true,'Async import keeps keyboard focus in the panel');
 // Content detection wins over extension. Upload a fixture through the actual
 // browser file input, not an invented file read API or a DOM data mutation.
 const text=JSON.stringify([{name:'native_file',value:'FILE_SECRET_FIRST',domain:'check.invalid',path:'/'},{name:'native_file',value:'FILE_SECRET_LAST',domain:'check.invalid',path:'/'},{name:'bad',value:'BAD_SECRET',domain:'.com'}]);
 await modal.locator('input[type=file]').setInputFiles({name:'cookies.txt',mimeType:'text/plain',buffer:Buffer.from(text)});
 await mButton('预览导入').click();await modal.getByText('共识别 3 条记录',{exact:true}).waitFor();
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isDisabled(),true);
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 2 条',exact:true}).isChecked(),true);
 assert.equal(await modal.getByRole('checkbox',{name:'选择第 3 条',exact:true}).isDisabled(),true);
 assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('FILE_SECRET'));
 await mButton('关闭').click();const confirm=page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'});
 await confirm.getByRole('button',{name:'取消',exact:true}).click();assert.ok((await input.inputValue()).includes('FILE_SECRET_LAST'),'Cancel close preserves draft');
 await page.screenshot({path:resolve(`dist-win/cookie-import-native-preview-${width}.png`)});
 await modal.getByRole('checkbox',{name:'确认导入所选 1 条，并更新其中匹配的已有记录。',exact:true}).check();
 await mButton('导入 1 条').click();await modal.getByText('导入已核对',{exact:true}).waitFor();
 const second=await invoke('export_cookies',{id,origin:'local'});assert.equal(second.cookies.find(c=>c.name==='native_file')?.value,'FILE_SECRET_LAST');
 assert.equal(second.cookies.find(c=>c.name==='native_import_a')?.value,'NATIVE_SECRET','Unrelated keys retained');
 // 10k input stays off the React parsing path and renders a single 100-row page.
 const large=JSON.stringify(Array.from({length:10000},(_,i)=>({name:'native_bulk_'+i,value:'BULK_SECRET',domain:'host'+i+'.invalid',path:'/'})));
 await input.fill(large);const start=Date.now();await mButton('预览导入').click();await modal.getByText('共识别 10000 条记录',{exact:true}).waitFor();
 const elapsed=Date.now()-start;assert.equal(await modal.locator('.cookieImportTable tbody tr').count(),100);
 await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).uncheck();
 await mButton('下一页').click();await modal.getByRole('checkbox',{name:'选择第 101 条',exact:true}).waitFor();
 await mButton('上一页').click();assert.equal(await modal.getByRole('checkbox',{name:'选择第 1 条',exact:true}).isChecked(),false,'Pagination retains explicit exclusions');
 assert.equal(await mButton('导入 9999 条').isDisabled(),true);
 assert.ok(!(await modal.locator('.cookieImportTable').innerText()).includes('BULK_SECRET'));
 if(width==='900'){assert.equal(await page.evaluate(()=>innerWidth),900);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);}
 await mButton('重新预览').focus();await page.keyboard.press('Tab');assert.equal(await page.evaluate(()=>!!document.activeElement.closest('[role=dialog]')),true);
 await page.screenshot({path:resolve(`dist-win/cookie-import-native-large-${width}.png`)});
 await mButton('关闭').click();await page.getByRole('dialog').filter({hasText:'放弃未保存的 Cookie 修改？'}).getByRole('button',{name:'丢弃草稿',exact:true}).click();
 await button('设置').click();await button('浅色').click();await button('完成').click();
 assert.equal(await page.evaluate(()=>document.documentElement.dataset.theme),'light');
 await button('网站与数据').click();await modal.getByRole('tab',{name:'导入 / 导出',exact:true}).click();assert.equal(await input.inputValue(),'');
 await page.screenshot({path:resolve(`dist-win/cookie-import-native-light-${width}.png`)});await mButton('关闭').click();
 assert.deepEqual(errors,[]);assert.deepEqual(failed,[]);
 console.log(`COOKIE_IMPORT_NATIVE_${width}: PASS (current packaged entry; actual header/file recognition; missing target; duplicate/invalid states; explicit selection/confirmation; independent browser readback; no expiry invention; draft cancel/discard; 10k ${elapsed}ms with 100 rows and retained pagination selection; theme/keyboard/no overflow)`);
}catch(error){console.log('COOKIE_IMPORT_PREVIEW_REQUEST_IDENTITIES',JSON.stringify(previewRequests));await page.screenshot({path:resolve('dist-win/cookie-import-native-failed.png')});throw error}finally{await browser.close()}
