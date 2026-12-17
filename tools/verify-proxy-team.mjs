// SPDX-License-Identifier: AGPL-3.0-or-later
// Actual native transport and disposable team server; no supplier credentials.
import assert from 'node:assert/strict';
import {join} from 'node:path';
import {homedir} from 'node:os';
import {pathToFileURL} from 'node:url';
import {createServer} from 'node:http';
import {verifyEntry} from './cookie-native.mjs';
const {chromium}=await import(pathToFileURL(process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs')));
const [endpoint,serverBase,memberEndpoint]=process.argv.slice(2);
const transport={dropNext:false,receipts:true,submitted:0};
// Add ordinary server latency so all contenders reach transfer before the
// first remote save finishes. Forward to the real authenticated server.
const latency=createServer(async(req,res)=>{
  try {
    const chunks=[];for await(const chunk of req)chunks.push(chunk);
    const saving=req.method==='POST'&&req.url==='/v1/proxies';
    if(saving){
      transport.submitted++;
      if(transport.holdNext){transport.holdNext=false;transport.entered();await new Promise(resolve=>transport.release=resolve);}
      await new Promise(resolve=>setTimeout(resolve,500));
    }
    const body=Buffer.concat(chunks);
    const response=await fetch(serverBase+req.url,{method:req.method,headers:{'Content-Type':'application/json',...(req.headers.authorization?{Authorization:req.headers.authorization}:{})},body:body.length?body:undefined});
    const result=Buffer.from(await response.arrayBuffer());
    if(saving&&response.ok&&transport.dropNext){
      transport.dropNext=false;res.writeHead(503);res.end('{}');return;
    }
    if(req.url==='/v1/me'&&!transport.receipts&&response.ok){
      const me=JSON.parse(result);delete me.proxy_import_receipts;
      res.writeHead(200,{'Content-Type':'application/json'});res.end(JSON.stringify(me));return;
    }
    res.writeHead(response.status,{'Content-Type':'application/json'});res.end(result);
  }catch{res.writeHead(502);res.end('{}');}
});
await new Promise(resolve=>latency.listen(0,'127.0.0.1',resolve));
const base=`http://127.0.0.1:${latency.address().port}`;
const browser=await chromium.connectOverCDP(endpoint);
const memberBrowser=await chromium.connectOverCDP(memberEndpoint);
const page=browser.contexts()[0].pages()[0], memberPage=memberBrowser.contexts()[0].pages()[0];
await verifyEntry(page);await verifyEntry(memberPage);
const errors=[];
for(const p of [page,memberPage]) {
  p.on('pageerror',error=>errors.push(error.message));
  p.on('console',message=>{if(message.type()==='error')errors.push(message.text());});
}
const call=async(p,command,args={})=>p.evaluate(async([command,args])=>{
  try{return {ok:true,value:await window.__TAURI_INTERNALS__.invoke(command,args)};}
  catch(error){return {ok:false,status:error.status,code:error.code};}
},[command,args]);
const invoke=async(command,args={},p=page)=>{
  const result=await call(p,command,args);
  assert.ok(result.ok,`${command} status=${result.status} code=${result.code}`);
  return result.value;
};
let token;
const rest=async(method,path,body,expected=200,auth=token)=>{
  const response=await fetch(base+path,{method,headers:{'Content-Type':'application/json',...(auth?{Authorization:`Bearer ${auth}`}:{})},body:body?JSON.stringify(body):undefined});
  assert.equal(response.status,expected,`${method} ${path}`);
  return response.status===204?null:response.json();
};
const config={provider:'bestgo',url:'http://global.rrp.bestgo.work:8089/gen?count=2',allow_http:true,response:'text',json_path:'',fields:['host','port','username','password']};
const scope='team-source-fixture',common={provider:'bestgo',origin:'team',scope};
const source=(action,extra={},p=page)=>invoke('proxy_source',{params:{...common,action,...extra}},p);
try {
  await page.waitForLoadState('domcontentloaded');await memberPage.waitForLoadState('domcontentloaded');
  assert.equal(await page.evaluate(()=>'__TAURI_INTERNALS__'in window),true);
  await invoke('signup',{url:base,email:'proxy-owner@example.test',password:'native-fixture-password',orgName:'Source fixture'});
  token=(await rest('POST','/v1/auth/login',{email:'proxy-owner@example.test',password:'native-fixture-password'},200,null)).token;
  const snapshot=await source('fetch',{request_id:crypto.randomUUID(),config});
  assert.doesNotMatch(JSON.stringify(snapshot),/exit-user|exit-pass/);
  const params={source_id:snapshot.source_id,protocol:'auto',selected:[1],name_prefix:'Team source'};
  const concurrent=await Promise.all(Array.from({length:4},()=>source('import',params)));
  const rows=await rest('GET','/v1/proxies');
  console.log(`TEAM_SOURCE_CONCURRENT: ${concurrent.flatMap(r=>r.saved).length} new saves; ${rows.length} inventory rows`);
  assert.equal(rows.length,1,'Concurrent imports of one pinned supplier row must create exactly one team proxy');
  assert.equal(concurrent.flatMap(r=>r.saved).length,1);
  assert.doesNotMatch(JSON.stringify(rows),/exit-user|exit-pass|password|wrapped_dek|credentials_enc/);
  const preview=await source('preview',{...params,selected:undefined});
  assert.deepEqual(preview.rows.map(row=>row.line),[2],'Only acknowledged lines leave this operator preview');
  const checked=await invoke('check_proxy',{url:'',proxyId:rows[0].id,origin:'team',checkerUrl:'http://check.invalid/json'});
  assert.equal(checked.ok,true,'Stored team ciphertext is decrypted natively through the saved front route');
  assert.equal(checked.ip,'203.0.113.42');
  const posts=transport.submitted;
  transport.receipts=false;
  const outdated=await call(page,'proxy_source',{params:{...common,action:'import',...params,selected:[2]}});
  assert.equal(outdated.ok,false);assert.equal(outdated.code,'src.teamUpgrade');
  assert.equal(transport.submitted,posts,'An old team server receives no unsafe import');
  assert.deepEqual((await source('preview',params)).rows.map(row=>row.line),[2]);
  transport.receipts=true;
  transport.dropNext=true;
  const lost=await source('import',{...params,selected:[2]});
  assert.equal(lost.saved.length,0);assert.equal(lost.rejected.length,1);
  const afterLost=await rest('GET','/v1/proxies');
  assert.equal(afterLost.length,2,'The server committed before the confirmation was lost');
  assert.deepEqual((await source('preview',params)).rows.map(row=>row.line),[2],'Unconfirmed imports remain available to retry');
  const second=afterLost.find(row=>row.id!==rows[0].id);
  const sealedBefore=await rest('GET',`/v1/proxies/${second.id}/credentials`);
  const recovered=await source('import',{...params,selected:[2]});
  assert.equal(recovered.saved.length,0);assert.equal(recovered.skipped.length,1);
  assert.equal(recovered.skipped[0].id,second.id);
  assert.equal((await rest('GET','/v1/proxies')).length,2);
  assert.deepEqual(await rest('GET',`/v1/proxies/${second.id}/credentials`),sealedBefore,'Retry preserves original encrypted credentials');
  assert.deepEqual((await source('preview',params)).rows,[]);
  console.log('TEAM_SOURCE_RECOVERY: PASS (lost confirmation retries the original saved record; ciphertext and inventory preserved; old server retains preview without submission)');
  const invitation=await invoke('invite',{email:'proxy-member@example.test',role:'member'});
  const member=await invoke('enrol',{url:base,code:invitation.code,password:'native-member-password',createsOrg:false,emailProof:null},memberPage);
  const memberSnapshot=await source('fetch',{request_id:crypto.randomUUID(),config},memberPage);
  const denied=await call(memberPage,'proxy_source',{params:{...common,action:'import',source_id:memberSnapshot.source_id,protocol:'http',selected:[1]}});
  assert.equal(denied.ok,false);assert.equal(denied.code,'err.noOrgKeySeal');
  assert.equal((await source('preview',{source_id:memberSnapshot.source_id,protocol:'http'},memberPage)).rows.length,2,'Denied import retains all preview rows');
  assert.equal((await rest('GET','/v1/proxies')).length,2);
  console.log('TEAM_SOURCE_PERMISSION: PASS (member without key/right cannot import; preview and owner inventory preserved)');
  const project=await rest('POST','/v1/projects',{name:'Source import rights'});
  await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view','edit_proxy'],expires_at:null});
  const members=await invoke('org_members');
  const record=members.members.find(row=>row.user_id===member.user_id);
  assert.ok(record?.public_key,'The owner uses the real member public key');
  await invoke('hand_over_key',{userId:member.user_id,publicKey:record.public_key});
  await invoke('logout',{},memberPage);
  await invoke('login',{email:'proxy-member@example.test',password:'native-member-password'},memberPage);
  const memberImport=await source('import',{source_id:memberSnapshot.source_id,protocol:'http',selected:[1]},memberPage);
  assert.equal(memberImport.saved.length,1,'The authorised member can import their pinned preview');
  assert.equal((await rest('GET','/v1/proxies')).length,3);
  const checkArgs={url:'',proxyId:memberImport.saved[0].id,origin:'team',checkerUrl:'http://check.invalid/json'};
  const hidden=await call(memberPage,'check_proxy',checkArgs);
  assert.equal(hidden.ok,false);assert.equal(hidden.status,403,'Import rights never grant stored-secret access');
  const ownerCheck=await invoke('check_proxy',checkArgs);
  assert.equal(ownerCheck.ok,true);assert.equal(ownerCheck.ip,'203.0.113.42');
  await rest('POST',`/v1/projects/${project.id}/grants`,{user_id:member.user_id,permissions:['view'],expires_at:null});
  const revoked=await source('import',{source_id:memberSnapshot.source_id,protocol:'http',selected:[2]},memberPage);
  assert.equal(revoked.saved.length,0);assert.equal(revoked.rejected.length,1);
  assert.deepEqual((await source('preview',{source_id:memberSnapshot.source_id,protocol:'http'},memberPage)).rows.map(row=>row.line),[2]);
  assert.equal((await rest('GET','/v1/proxies')).length,3);
  console.log('TEAM_SOURCE_MEMBER: PASS (real key handoff/grant allow sealed import; owner checks member record, member secret access denied; revoked edit right retains remaining preview)');
  const switchSnapshot=await source('fetch',{request_id:crypto.randomUUID(),config});
  const held=new Promise(resolve=>transport.entered=resolve);
  transport.holdNext=true;
  const activeImport=source('import',{source_id:switchSnapshot.source_id,protocol:'http',selected:[1]});
  await held;
  const queuedImport=source('import',{source_id:switchSnapshot.source_id,protocol:'http',selected:[2]});
  // The second native invocation is queued on the import lock before sign-in.
  await page.waitForTimeout(100);
  try {
    await invoke('signup',{url:base,email:'switched-owner@example.test',password:'switched-native-password',orgName:'Different source team'});
  } finally {transport.release();}
  await Promise.all([activeImport,queuedImport]);
  const switchedToken=(await rest('POST','/v1/auth/login',{email:'switched-owner@example.test',password:'switched-native-password'},200,null)).token;
  const switchedRows=await rest('GET','/v1/proxies',undefined,200,switchedToken);
  console.log(`TEAM_SOURCE_ACCOUNT_SWITCH: ${switchedRows.length} records in the new team`);
  assert.equal(switchedRows.length,0,'Queued supplier imports must retain the original team and key when sign-in changes');
  assert.equal((await rest('GET','/v1/proxies')).length,5,'Both pre-switch imports stay with their original team');
  console.log('TEAM_SOURCE_ACCOUNT_SWITCH: PASS (active and queued imports pin the original server/session/key before waiting; new team stays empty)');
  assert.deepEqual(errors,[]);
  console.log('PROXY_TEAM_SOURCE_NATIVE: PASS (actual native crypto/server/vault; pinned concurrent import, encrypted check, independent member deny and preview preservation)');
} finally {
  transport.release?.();
  await invoke('logout',{},memberPage).catch(()=>{});await invoke('logout').catch(()=>{});
  await memberBrowser.close();await browser.close();
  await new Promise(resolve=>latency.close(resolve));
}
