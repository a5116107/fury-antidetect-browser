// SPDX-License-Identifier: AGPL-3.0-or-later
// Render maintained React components, then inspect their real headless DOM.
// This is a component regression, not authenticated native application evidence.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
import {homedir} from 'node:os';
import {dirname,join,resolve} from 'node:path';
import {fileURLToPath,pathToFileURL} from 'node:url';

const root=resolve(dirname(fileURLToPath(import.meta.url)),'..');
const require=createRequire(join(root,'desktop/package.json'));
const {build}=require('esbuild');
const core=process.argv[2];
assert.ok(core,'Pass the existing qualified Chromium executable');
const playwright=process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs');
const {chromium}=await import(pathToFileURL(playwright));
const source=readFileSync(join(root,'desktop/src/components/Users.tsx'),'utf8');
const roster=JSON.parse('['+source.match(/const ALL_PERMS: Perm\[\] = \[([\s\S]*?)\];/)[1].replace(/,\s*$/,'')+']');
const defaults=JSON.parse('['+source.match(/const MEMBER_PERMS = \[([\s\S]*?)\]/)[1]+']');
assert.ok(roster.includes('reset_profile'),'The original project/role permission picker includes explicit reset');
assert.ok(!defaults.includes('reset_profile'),'Admission never grants reset by default');

const compiled=await build({absWorkingDir:join(root,'desktop'),bundle:true,platform:'node',format:'cjs',write:false,
  jsx:'automatic',stdin:{resolveDir:join(root,'desktop'),loader:'tsx',contents:`
import React from 'react';
import {renderToStaticMarkup} from 'react-dom/server';
import {ProfileTable} from './src/components/ProfileTable';
import {ProfileDialog} from './src/components/ProfileDialog';
import {AccessRoles} from './src/components/AccessRoles';
export function render(kind,permissions,language){
 globalThis.localStorage={getItem:()=>language,setItem:()=>{}};
 globalThis.document={documentElement:{lang:language,dir:'ltr'}};
 const profile={id:'01900000-0000-7000-8000-000000000001',origin:'team',name:'Reset fixture',project_id:'fixture-project',project_name:'Fixture',
   notes:'',tags:[],status:'',persona_id:'win11-rtx4060-1920x1080',fp_seed:'0123456789abcdef',overrides:{},
   proxy_id:null,proxy:null,timezone:'Etc/UTC',languages:['en'],start_urls:[],allow_no_proxy:false,
   last_opened_at:null,permissions,lock:null};
 const noop=()=>{};
 if(kind==='table')return renderToStaticMarkup(<ProfileTable profiles={[profile]} me={null} thisMachine='fixture' local={false} native={true} busy={false}
   onSwitch={noop} onStop={noop} onEdit={noop} healthScope='fixture' selected={new Set()} selectedCount={0} onToggle={noop} onToggleAll={noop} showProject={false}/>);
 if(kind==='dialog')return renderToStaticMarkup(<ProfileDialog projectId='fixture-project' teamProjects={[]} editing={profile} origin='team' canChoose={false}
   onClose={noop} onSaved={async()=>{}} identityScope='fixture'/>);
 return renderToStaticMarkup(<AccessRoles roles={[{id:'fixture-role',name:'Fixture reset role',permissions:['view','reset_profile'],grants:1}]}
   allPerms={['view','reset_profile']} onChanged={async()=>{}}/>);
}
`}});
const module={exports:{}};
new Function('require','module','exports',compiled.outputFiles[0].text)(require,module,module.exports);
const interactive=await build({absWorkingDir:join(root,'desktop'),bundle:true,platform:'browser',format:'iife',write:false,
 jsx:'automatic',stdin:{resolveDir:join(root,'desktop'),loader:'tsx',contents:`
import React from 'react';
import {createRoot} from 'react-dom/client';
import {ProfileIdentity} from './src/components/ProfileIdentity';
import {api} from './src/api';
localStorage.setItem('fury.language','zh');
window.fixtureCalls=[];
api.identityStatus=async()=>({seed:'0123456789abcdef',version:'fixture-version',records:[]});
api.prepareIdentity=async(id,origin,request)=>{
 window.fixtureCalls.push(['prepare',request]);
 return {plan:{operation_id:'fixture-operation',profile_id:id,mode:request.mode,expected_version:'fixture-version',
   next_seed:'fedcba9876543210',fields:[],copy:null},reset:{phase:'prepared',version:'fixture-data',files:1,bytes:5,pending_cookies:false},result:null};
};
api.resetIdentity=async(id,origin,request)=>{
 window.fixtureCalls.push(['reset',request]);
 return {operation_id:request.operation_id,profile_id:id,target_id:id,mode:'reset',seed:'fedcba9876543210',version:'next-version',state:'applied'};
};
api.confirmIdentity=async()=>{throw new Error('Reset-only fixture must not dispatch a fingerprint commit')};
createRoot(document.getElementById('fixture')).render(<ProfileIdentity profile={{id:'fixture-profile',name:'Reset fixture',origin:'team',permissions:['view','reset_profile'],overrides:{}}}
 scope='fixture' onBusy={()=>{}} onSeed={()=>{}}/>);
`}});
const browser=await chromium.launch({executablePath:resolve(core),headless:true,chromiumSandbox:true});
try{
 const page=await browser.newPage();
 for(const [language,identity,advanced,save,label] of [
  ['en','Regenerate fingerprint','Advanced','Save','Permanently reset browser data and identity'],
  ['zh','重新生成指纹','高级','保存','永久清空浏览器数据并更换身份'],
 ]){
  await page.setContent(module.exports.render('table',['view','reset_profile'],language));
  assert.equal(await page.getByRole('button',{name:identity,exact:true}).count(),1,'Reset-only member reaches the original identity entry');
  await page.setContent(module.exports.render('table',['view'],language));
  assert.equal(await page.getByRole('button',{name:identity,exact:true}).count(),0,'View never grants identity changes');
  await page.setContent(module.exports.render('dialog',['view','reset_profile'],language));
  const selected=page.getByRole('tab',{selected:true});
  assert.ok((await selected.textContent()).includes(advanced),'Reset-only dialog opens Advanced');
  assert.ok(await page.getByRole('button',{name:save,exact:true}).isDisabled(),'Reset is not edit_profile');
  const tabs=page.getByRole('tab');
  for(const tab of await tabs.all()){
   if((await tab.textContent()).includes(advanced))assert.ok(await tab.isEnabled());
   else assert.ok(await tab.isDisabled(),'Other editing/credential tabs remain disabled');
  }
  await page.setContent(module.exports.render('role',[],language));
  assert.ok((await page.locator('body').textContent()).includes(label),'Saved access roles use a translated permission label');
  console.log('RESET_PERMISSION_REACT_'+language.toUpperCase()+': PASS (actual component DOM; explicit picker/default exclusion; reset-only identity entry; disabled save/other tabs; role label)');
 }
 await page.route('http://127.0.0.1:10991/**',route=>route.fulfill({contentType:'text/html',body:'<!doctype html><html><body><div id="fixture"></div></body></html>'}));
 await page.goto('http://127.0.0.1:10991/');
 await page.addScriptTag({content:interactive.outputFiles[0].text});
 const reset=page.getByRole('radio',{name:'彻底清空浏览器数据并更换身份',exact:true});
 await reset.waitFor();
 assert.ok(await reset.isChecked(),'Reset-only member defaults to its authorized mode');
 assert.ok(await page.getByRole('radio',{name:'替换当前环境指纹',exact:true}).isDisabled());
 assert.ok(await page.getByRole('radio',{name:'创建新身份副本（推荐）',exact:true}).isDisabled());
 await page.getByRole('button',{name:'预览指纹变化',exact:true}).click();
 const apply=page.getByRole('button',{name:'永久清空数据并更换身份',exact:true});
 await apply.waitFor();
 assert.ok(await apply.isDisabled(),'Preview is not destructive authorization');
 const consent=page.getByRole('checkbox',{name:'我单独确认永久删除所列浏览器数据和待应用 Cookie，再更换此环境身份；此操作不保留数据恢复点。',exact:true});
 assert.ok(!await consent.isChecked());
 await consent.focus();await page.keyboard.press('Space');await apply.click();
 await page.getByText('浏览器数据已清空，身份已更换；未创建数据恢复点。',{exact:true}).waitFor();
 const calls=await page.evaluate(()=>window.fixtureCalls);
 assert.deepEqual(calls.map(call=>call[0]),['prepare','reset']);
 assert.equal(calls[0][1].mode,'reset');
 assert.deepEqual(calls[1][1],{operation_id:'fixture-operation',expected_version:'fixture-version',ack:true,data_version:'fixture-data',erase_data:true});
 console.log('RESET_PERMISSION_COMPONENT_CONFIRM: PASS (maintained React component; reset-only default; copy/replace disabled; independent unchecked consent; exact reset DTO; synthetic API, not native/server acceptance)');
}finally{
 await browser.close();
 console.log('RESET_PERMISSION_BROWSER_CLEANUP: PASS (owned headless browser closed; no native or real team authority claimed)');
}
