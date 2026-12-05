// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs the real build entry with bounded in-memory process/filesystem fixtures.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {dirname,join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {runInNewContext} from 'node:vm';
const path=new URL('../desktop/scripts/sidecar.mjs',import.meta.url);
const source=readFileSync(path,'utf8').replace(/^import [^\r\n]*\r?\n/gm,'').replaceAll('import.meta.url',JSON.stringify(path.href));
const artifact=(executable,extra={})=>JSON.stringify({reason:'compiler-artifact',target:{name:'fury-agent',kind:['bin']},executable,...extra});
function run(output,{failure=false,altered=false,triple='x86_64-pc-windows-msvc'}={}){
 const files=new Map([['/actual-cache/profile/agent.exe',Buffer.from('new-source')]]),copies=[],messages=[];
 const execFileSync=(name,args)=>{
  if(name==='rustc')return `rustc fixture\nhost: ${triple}\n`;
  assert.equal(name,'cargo');assert.ok(args.includes('--message-format=json'));
  if(failure)throw Object.assign(new Error('fixture build failed'),{status:7,stdout:output});
  return output;
 };
 let error=null;
 try{runInNewContext(source,{execFileSync,createHash,dirname,join,fileURLToPath,
  mkdirSync(){},readFileSync:name=>{assert.ok(files.has(name),`No unreported path read: ${name}`);return files.get(name)},
  copyFileSync:(from,to)=>{assert.ok(files.has(from));copies.push({from,to});files.set(to,Buffer.from(altered?'changed-copy':files.get(from)))},
  console:{log:message=>messages.push(message),error:message=>messages.push(message)},process:{env:{},exit:status=>{throw Object.assign(new Error('exit'),{status})}},
 })}catch(failed){error=failed}
 return {copies,messages,error};
}
for(const triple of ['x86_64-pc-windows-msvc','x86_64-unknown-linux-gnu']){
 const result=run(artifact('/actual-cache/profile/agent.exe'),{triple});assert.equal(result.error,null);assert.equal(result.copies.length,1);
 assert.equal(result.copies[0].from,'/actual-cache/profile/agent.exe');assert.ok(result.messages.some(m=>m.startsWith('==> sidecar SHA-256: ')));
}
for(const output of ['',artifact(null),artifact('/actual-cache/profile/agent.exe',{target:{name:'other',kind:['bin']}}),'not-json']){
 const result=run(output);assert.ok(result.error);assert.deepEqual(result.copies,[],'Invalid or absent build receipt never copies a stale executable');
}
const failed=run(JSON.stringify({reason:'compiler-message',message:{rendered:'exact compiler failure'}}),{failure:true});
assert.equal(failed.error.status,7);assert.deepEqual(failed.copies,[]);assert.ok(failed.messages.includes('exact compiler failure'));
assert.ok(!failed.messages.some(m=>m.includes('compiler-artifact')),'Failure shows the diagnostic, not the full artifact inventory');
assert.match(run(artifact('/actual-cache/profile/agent.exe'),{altered:true}).error.message,/does not match/);
console.log('SIDECAR_ENTRY: PASS (actual script; Windows/Linux output naming; emitted cache path; SHA match; missing/wrong/malformed artifact rejected; failed build retains old sidecar and renders diagnostic; tampered copy rejected)');
