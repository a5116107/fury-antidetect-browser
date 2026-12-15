// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {startGroupSample, summarizeGroupTimeline} from './group-interaction-timing.mjs';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { runInNewContext } from 'node:vm';
const require=createRequire(new URL('../desktop/package.json',import.meta.url));
const ts=require('typescript');
assert.throws(()=>summarizeGroupTimeline([]),/advancing timestamps/);
assert.throws(()=>summarizeGroupTimeline([{type:'RenderingFrame',startTime:0,endTime:0}]),/advancing timestamps/);
const timeline=summarizeGroupTimeline([{type:'RenderingFrame',startTime:1,endTime:1.04,children:[{type:'FunctionCall',startTime:1.01,endTime:1.03}]},{type:'EventDispatch',data:{type:'click'},startTime:2,endTime:2.25}]);
assert.deepEqual(timeline.dispatchMax,{click:250});
assert.equal(timeline.records,2);assert.equal(timeline.timedRecords,3);assert.equal(timeline.maximum,250);assert.equal(timeline.over200,1);
console.log('WEBKIT_TIMELINE_VALIDATION: PASS rejects empty/zero clocks; nested records and >200ms detected');
{
 const source=readFileSync(new URL('../desktop/src/csv.ts',import.meta.url),'utf8');
 const code=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
 const csv={};runInNewContext(code,{exports:csv});
 assert.deepEqual(Array.from(csv.SECRET_FIELDS),['proxy','password','totp','cookies','token','email_password']);
 const text='name,proxy,password\nRetained,http://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080,LOGIN_SECRET';
 const rows=csv.parseCsv(text);
 assert.equal(rows[1][1],'http://ACCOUNT-session-A:CSV_PROXY_SECRET@gateway.invalid:1080');
 assert.equal(rows[1][2],'LOGIN_SECRET','Preview classification never changes the source data');
 assert.deepEqual(Array.from(csv.mapHeader(rows[0])),['name','proxy','password']);
 assert.equal(csv.SECRET_FIELDS.includes('notes'),false);
 console.log('CSV_PREVIEW_CLASSIFICATION: PASS proxy and login secrets protected; original import cells and non-secret notes unchanged');
}
{
 const source=readFileSync(new URL('../desktop/src/profileStartup.ts',import.meta.url),'utf8');
 const code=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
 const result={};runInNewContext(code,{exports:result});
 assert.equal(result.invalidStartupUrl([]),null);
 for(const value of ['https://example.test/path?q=--remote-debugging-port#literal','http://localhost:8080','about:blank','example.test','https://bücher.test','https://example.test/a b'])assert.equal(result.invalidStartupUrl([value]),null);
 for(const value of ['--remote-debugging-port=9222','-profile','/prefetch:1','\\\\fixture/share','https://example.test/\n--no-proxy-server','https://example.test/\t',' https://example.test'])assert.equal(result.invalidStartupUrl(['https://keep.test',value]),2);
 console.log('STARTUP_INPUT_FEEDBACK: PASS (normal navigation retained; options/controls identify the exact item; shared backend remains authoritative)');
}

{
 const source=readFileSync(new URL('../desktop/src/api.ts',import.meta.url),'utf8');
 const code=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText;
 for(const native of [false,true]){
  const calls=[],storage=new Map([['fury.token','fixture-session']]),module={};
  let allowed=true;
  runInNewContext(code,{exports:module,window:native?{__TAURI_INTERNALS__:{}}:{},navigator:{platform:'Fixture'},crypto:{randomUUID:()=> 'fixture-machine'},
   localStorage:{getItem:key=>storage.get(key)??null,setItem:(key,value)=>storage.set(key,value),removeItem:key=>storage.delete(key)},
   require:()=>({invoke:async(command,args)=>{calls.push({command,args});return {running:true,run_id:'fixture-run',state:'activated',launched:false}}}),
   fetch:async(path,args)=>{calls.push({path,args});return {ok:allowed,status:allowed?200:403,json:async()=>allowed?{restrictions:{deny_cdp:true}}:{error:'denied',missing_permission:'launch'}}},
  });
  const result=await module.api.switchProfile('fixture-profile',false,'team');
  assert.equal(result.state,native?'activated':'lease_acquired');assert.equal(result.running,native);
  assert.equal(calls.length,1,'Switch uses exactly one authoritative adapter');
  if(native){assert.equal(calls[0].command,'switch_profile');assert.equal(calls[0].args.profileId,'fixture-profile')}
  else{
   assert.equal(calls[0].path,'/v1/profiles/fixture-profile/lock');assert.equal(calls[0].args.headers.Authorization,'Bearer fixture-session');
   assert.equal(JSON.parse(calls[0].args.body).force,false);assert.equal(result.restrictions.deny_cdp,true);
   allowed=false;await assert.rejects(module.api.switchProfile('fixture-profile'),error=>error.status===403);
  }
 }
 console.log('PROFILE_SWITCH_TRANSPORTS: PASS (native controlled switch; development browser retains authenticated lease-only semantics and real denial; no false OS activation)');
}
const sortSource=readFileSync(new URL('../desktop/src/sort.ts',import.meta.url),'utf8');
const sortJs=ts.transpileModule(sortSource,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ES2022}}).outputText
  .replace('from "react"',`from ${JSON.stringify(pathToFileURL(require.resolve('react')).href)}`);
const {sortRows}=await import(`data:text/javascript;base64,${Buffer.from(sortJs).toString('base64')}`);
const sortFixture=[{id:'c',name:'Same',rank:null},{id:'a',name:'Same',rank:20},{id:'b',name:'Same',rank:10},{id:'missing',name:'',rank:5}];
for(const dir of ['asc','desc']){
 const sorted=sortRows(sortFixture,{key:'name',dir},p=>p.name,p=>[p.rank,p.id]);
 assert.deepEqual(sorted.map(p=>p.id),['b','a','c','missing']);
 assert.deepEqual(sortRows([...sortFixture].reverse(),{key:'name',dir},p=>p.name,p=>[p.rank,p.id]).map(p=>p.id),sorted.map(p=>p.id));
}
assert.deepEqual(sortRows([{id:'10',name:'Account 10'},{id:'2',name:'Account 2'},{id:'bad',name:''}],{key:'name',dir:'asc'},p=>p.name,p=>[p.id]).map(p=>p.id),['2','10','bad']);
assert.deepEqual(sortRows([{id:'missing',date:NaN},{id:'known',date:10}],{key:'date',dir:'desc'},p=>p.date,p=>[p.id]).map(p=>p.id),['known','missing']);
assert.deepEqual(sortRows([{id:'A',name:'same'},{id:'a',name:'same'}],{key:'name',dir:'asc'},p=>p.name,p=>[p.id]),sortRows([{id:'a',name:'same'},{id:'A',name:'same'}],{key:'name',dir:'asc'},p=>p.name,p=>[p.id]));
console.log('PASS persistent-rank tie chain independent of direction/input order; natural names; exact identities; missing/invalid values last');
const groupsSource=readFileSync(new URL('../desktop/src/profileGroups.ts',import.meta.url),'utf8');
const groupJs=ts.transpileModule(groupsSource,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ES2022}}).outputText;
const {profileSections,overviewSections,completeGroupScope,reorderChange,groupRef,reconcileWorkspaceGroups,orderedGroupNodes}=await import(`data:text/javascript;base64,${Buffer.from(groupJs).toString('base64')}`);
const source=readFileSync(new URL('../desktop/src/profileWorkspace.ts',import.meta.url),'utf8');
const js=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ES2022}}).outputText;
const {newWorkspacePrefs,sanitizeWorkspace,profileKey,profileListScope,matchingProfiles,metadataOf,applyMetadata,metadataValid,sameMetadata,viewNameValid,recordProfileUse,groupViewPreferences}=await import(`data:text/javascript;base64,${Buffer.from(js).toString('base64')}`);
assert.notEqual(profileListScope('operator',{id:'same',origin:'local'}),profileListScope('operator',{id:'same',origin:'team'}));
assert.notEqual(profileListScope('operator',null),profileListScope('other',null));
assert.notEqual(profileListScope('operator',{id:'same',origin:'local'}),profileListScope('operator',null));
const profile=(id,origin='local')=>({id,origin,name:`Profile ${id}`,tags:['alpha'],status:'new',notes:'memo',persona_id:'win11',proxy:null,running:false,lock:null});
assert.notEqual(profileKey(profile('SAME')),profileKey(profile('SAME','team')));
const rows=[profile('1'),profile('1','team'),{...profile('2'),tags:[],status:'',running:true}];
const filters={query:'',tag:'',stage:'',openOnly:false,favoritesOnly:true};
assert.deepEqual(matchingProfiles(rows,filters,new Set(['team:1'])).map(profileKey),['team:1']);
assert.equal(matchingProfiles(rows,{...filters,favoritesOnly:false,query:'memo'},new Set()).length,3);
assert.equal(matchingProfiles(rows,{...filters,favoritesOnly:false,tag:'\0none',stage:'\0none'},new Set()).length,1);
console.log('PASS origin-qualified favorites, notes search, empty tags/stage and filter scoping');
const prefs=newWorkspacePrefs();
prefs.favorites=['local:1','local:1'];
prefs.views=[{...filters,id:'VIEW',name:'Daily',project:null,columns:['proxy','notes'],sort:{key:'name',dir:'desc'}}];
assert.deepEqual(sanitizeWorkspace(prefs).favorites,['local:1']);
assert.equal(sanitizeWorkspace(prefs).views[0].sort.dir,'desc');
for(const raw of [{},null,{...prefs,columns:['secret']},{...prefs,views:[...prefs.views,...prefs.views]},{...prefs,sort:{key:'unknown',dir:'asc'}}])assert.throws(()=>sanitizeWorkspace(raw));
assert.equal(viewNameValid('界'.repeat(27)),false);
assert.equal(viewNameValid(' Daily '),true);
const fullViews=Array.from({length:30},(_,i)=>({...prefs.views[0],id:`v${i}`,name:`View ${i}`}));
assert.equal(sanitizeWorkspace({...prefs,views:fullViews}).views.length,30);
assert.throws(()=>sanitizeWorkspace({...prefs,views:[...fullViews,...prefs.views]}));
assert.throws(()=>sanitizeWorkspace({...prefs,views:[...prefs.views,{...prefs.views[0],id:'other',name:' DAILY '}]}));
console.log('PASS bounded persisted view/column/sort contract and corrupt/duplicate/UTF-8 recovery');
const {grouping:ignoredGrouping,...legacy}=prefs;
const migrated=sanitizeWorkspace(legacy);
assert.deepEqual(migrated.favorites,sanitizeWorkspace(prefs).favorites);
assert.deepEqual(migrated.views[0],sanitizeWorkspace(prefs).views[0]);
assert.equal(migrated.grouping.version,1);
assert.equal(migrated.version,1,'Keep the outer format readable by old clients');
migrated.grouping={version:1,sort:{key:'manual',dir:'desc'},selected:'local:project-a:group-a',collapsed:['local:project-a:group-a','local:project-a:group-a'],profileSorts:{'local:project-a:group-a':{key:'name',dir:'asc'}},recentProfiles:['local:1','team:1','local:1']};
migrated.views[0].grouping=structuredClone(migrated.grouping);
const roundtrip=sanitizeWorkspace(JSON.parse(JSON.stringify(migrated)));
assert.deepEqual(roundtrip.grouping.collapsed,['local:project-a:group-a']);
assert.deepEqual(roundtrip.grouping.recentProfiles,['local:1','team:1']);
assert.equal(roundtrip.views[0].grouping.sort.key,'manual');
for(const bad of [null,{version:9},{...migrated.grouping,collapsed:['shared:other']},{...migrated.grouping,profileSorts:{'__proto__':{key:'name',dir:'asc'}}},{...migrated.grouping,profileSorts:{'local:x':{key:'unknown',dir:'asc'}}}]){
 let recovered=false;const restored=sanitizeWorkspace({...migrated,grouping:bad},()=>{recovered=true;});
 assert.equal(recovered,true);assert.deepEqual(restored.favorites,migrated.favorites);assert.deepEqual(restored.columns,migrated.columns);assert.equal(restored.grouping.selected,null);
}
let viewRecovery=0;
const damagedView={...roundtrip.views[0],grouping:{version:99}};
const recoveredView=sanitizeWorkspace({...roundtrip,views:[damagedView]},()=>viewRecovery++);
assert.equal(viewRecovery,1);
assert.equal('grouping' in recoveredView.views[0],false,'A damaged view must not reset the active group layout');
assert.deepEqual(recoveredView.views[0],prefs.views[0]);
assert.deepEqual(recoveredView.grouping,roundtrip.grouping);
assert.deepEqual(sanitizeWorkspace(recoveredView,()=>assert.fail('Recovered view needs no second repair')),recoveredView);
console.log('PASS additive versioned group preferences, old-format compatibility, saved-view roundtrip and group-only corruption recovery');
let recent=recordProfileUse(newWorkspacePrefs(),profile('same'),100);
recent=recordProfileUse(recent,profile('same','team'),200);
recent=recordProfileUse(recent,profile('same'),300);
assert.deepEqual(recent.grouping.recentProfiles,['local:same','team:same']);
assert.deepEqual(recent.grouping.recentUsedAt,{'local:same':300,'team:same':200});
for(let i=0;i<55;i++)recent=recordProfileUse(recent,profile(String(i)),400+i);
assert.equal(recent.grouping.recentProfiles.length,50);
assert.equal(Object.keys(recent.grouping.recentUsedAt).length,50);
assert.equal(recent.grouping.recentProfiles[0],'local:54');
assert.equal(recent.grouping.recentUsedAt['local:same'],undefined);
assert.throws(()=>recordProfileUse(recent,profile('bad'),NaN));
const savedGrouping=groupViewPreferences(recent.grouping);
assert.equal('recentProfiles' in savedGrouping,false);
assert.equal('recentUsedAt' in savedGrouping,false);
const legacyHistory=sanitizeWorkspace({...migrated,views:[{...migrated.views[0],grouping:migrated.grouping}]});
assert.deepEqual(legacyHistory.grouping.recentProfiles,['local:1','team:1']);
assert.deepEqual(legacyHistory.grouping.recentUsedAt,{});
assert.equal('recentProfiles' in legacyHistory.views[0].grouping,false);
assert.deepEqual(sanitizeWorkspace({...recent,grouping:{...recent.grouping,recentUsedAt:{'local:54':-1}}}).favorites,recent.favorites);
console.log('PASS personal recent references/timestamps, 50-item cap, origin identity, legacy unknown time and history-free saved views');
const before=metadataOf(rows[0]);
assert.equal(metadataValid({status:'ready'}),true);assert.equal(metadataValid({}),false);
assert.equal(metadataValid({tags:['']}),false);assert.equal(metadataValid({notes:'x'.repeat(8193)}),false);
assert.equal(metadataValid({proxy_id:'OTHER'}),false);
const after=applyMetadata(before,{status:' ready ',tags:['alpha',' alpha ','beta']});
assert.deepEqual(after,{status:'ready',tags:['alpha','beta'],notes:'memo'});
assert.equal(sameMetadata(applyMetadata(after,before),before),true);
console.log('PASS partial annotation changes, normalization, limits and exact undo snapshots');
const many=Array.from({length:10000},(_,i)=>profile(String(i)));
const start=performance.now();const matching=matchingProfiles(many,{...filters,favoritesOnly:false,query:'Profile 9999'},new Set());
assert.equal(matching.length,1);
console.log(`PASS 10k pure filter: ${(performance.now()-start).toFixed(2)}ms; native render still verified separately`);
console.log('PROFILE_WORKSPACE_LOGIC: PASS');
const project={id:'project',origin:'team',name:'Project',profile_count:3};
const groupedRows=['one','two','three'].map(id=>({...profile(id,'team'),project_id:'project'}));
const groupData={revision:3,groups:[{id:'g10',name:'Group 10',rank:1,profile_count:1,created_at:'2026-01-01'}, {id:'g2',name:'Group 2',rank:2,profile_count:1,created_at:'invalid'}],members:[{profile_id:'one',group_id:'g10',rank:1},{profile_id:'two',group_id:'g2',rank:2},{profile_id:'three',group_id:null,rank:3}]};
const deletedRef=groupRef(project,'deleted'),validRef=groupRef(project,'g10'),foreignRef='local:other:keep';
let recovery=recordProfileUse(newWorkspacePrefs(),profile('unknown-to-project'),123);
recovery.favorites=['local:keep','shared:unavailable'];
recovery.grouping={...recovery.grouping,selected:deletedRef,collapsed:[deletedRef,validRef,foreignRef,groupRef(project,'~project')],profileSorts:{[deletedRef]:{key:'name',dir:'asc'},[validRef]:{key:'manual',dir:'asc'},[foreignRef]:{key:'proxy',dir:'desc'}}};
recovery.views=[{...filters,id:'recover',name:'Saved recovery',project,columns:[],sort:{key:null,dir:'asc'},grouping:groupViewPreferences(recovery.grouping)}];
const repaired=reconcileWorkspaceGroups(recovery,project,groupData);
assert.equal(repaired.grouping.selected,null);
assert.deepEqual(repaired.grouping.collapsed,[validRef,foreignRef,groupRef(project,'~project')]);
assert.equal(repaired.grouping.profileSorts[deletedRef],undefined);
assert.equal(repaired.views[0].grouping.selected,null);
assert.deepEqual(repaired.favorites,recovery.favorites);
assert.deepEqual(repaired.grouping.recentProfiles,recovery.grouping.recentProfiles);
assert.deepEqual(repaired.grouping.recentUsedAt,recovery.grouping.recentUsedAt);
assert.equal(reconcileWorkspaceGroups(repaired,project,groupData),repaired,'Unchanged snapshot is a write-free no-op');
assert.deepEqual(recovery.grouping.collapsed[0],deletedRef,'Never mutate the input preferences');
console.log('PASS authoritative exact-project group reference recovery; other sources, favorites and unavailable recent references preserved');
assert.equal(completeGroupScope(project,groupData,groupedRows),true);
assert.equal(completeGroupScope(project,groupData,[...groupedRows,{...profile('foreign'),project_id:'project'}]),false);
assert.equal(completeGroupScope(project,{...groupData,members:groupData.members.slice(1)},groupedRows),false);
assert.equal(completeGroupScope(project,{...groupData,members:[groupData.members[0],groupData.members[0],groupData.members[2]]},groupedRows),false);
let presentation=newWorkspacePrefs().grouping;
assert.deepEqual(profileSections(project,groupData,groupedRows,presentation).map(g=>g.id),['g2','g10',null]);
presentation={...presentation,sort:{key:'created',dir:'desc'},collapsed:[groupRef(project,'g10')],profileSorts:{[groupRef(project,'g10')]:{key:'manual',dir:'asc'}}};
let sections=profileSections(project,groupData,groupedRows,presentation);
assert.deepEqual(sections.map(g=>g.id),['g10','g2',null]);
assert.equal(sections[0].collapsed,true);assert.equal(sections[0].sort.key,'manual');
sections=profileSections(project,groupData,groupedRows.slice(0,1),presentation);
assert.equal(sections.find(g=>g.id==='g2').total,1);assert.equal(sections.find(g=>g.id==='g2').profiles.length,0);
const ranked={revision:1,groups:['a','b','c'].map((id,i)=>({id,rank:(i+1)*1024})),members:['x','y','z'].map((profile_id,i)=>({profile_id,group_id:'a',rank:(i+1)*1024}))};
assert.deepEqual(reorderChange(ranked,{kind:'group',id:'c',position:'up'}),{action:'reorder_group',id:'c',previous_id:'a',next_id:'b'});
assert.deepEqual(reorderChange(ranked,{kind:'group',id:'a',position:'bottom'}),{action:'reorder_group',id:'a',previous_id:'c',next_id:null});
assert.deepEqual(reorderChange(ranked,{kind:'profile',id:'z',group_id:'a',position:'top'}),{action:'reorder_profiles',profile_ids:['z'],group_id:'a',previous_id:null,next_id:'x'});
assert.deepEqual(reorderChange(ranked,{kind:'profile',id:'z',group_id:'a',position:{id:'y',edge:'before'}}),{action:'reorder_profiles',profile_ids:['z'],group_id:'a',previous_id:'x',next_id:'y'});
assert.equal(reorderChange(ranked,{kind:'group',id:'a',position:'up'}),null);
assert.equal(reorderChange(ranked,{kind:'group',id:'b',position:{id:'a',edge:'after'}}),null,'Dropping in the current slot is a true no-op');
assert.throws(()=>reorderChange(ranked,{kind:'profile',id:'z',group_id:'c',position:'top'}),/groups.changed/,'Never move a profile across a group by reordering');
assert.throws(()=>reorderChange(ranked,{kind:'group',id:'a',position:{id:'missing',edge:'before'}}),/groups.changed/);
assert.deepEqual(groupData.members.map(m=>m.rank),[1,2,3],'Presentation never writes shared ranks');
const orphan={...profile('orphan'),project_id:null},localScope={origin:'local',id:null,name:'No project'};
const overview=overviewSections([{project,data:groupData},{project:localScope,data:null}], [...groupedRows,orphan],[...groupedRows,orphan],newWorkspacePrefs().grouping);
assert.deepEqual(overview.filter(s=>s.projectHeader).map(s=>s.origin),['team','local']);
assert.deepEqual(overview.filter(s=>!s.projectHeader).flatMap(s=>s.profiles).map(profileKey).sort(),[...groupedRows,orphan].map(profileKey).sort(),'Master view partitions without duplicating rows');
assert.equal(overview.at(-1).unavailable,true,'Missing metadata never fabricates ungrouped membership');
const collapsed=overviewSections([{project,data:groupData}],groupedRows,groupedRows,{...newWorkspacePrefs().grouping,collapsed:[groupRef(project,'~project')]});
assert.equal(collapsed.length,1);assert.equal(collapsed[0].projectHeader,true);assert.equal(collapsed[0].collapsed,true);
console.log('GROUP_PRESENTATION_LOGIC: PASS (scope completeness; natural/created/manual groups; ungrouped last; collapsed/filter counts; per-group sort; full-sequence neighbours)');

if(process.argv.includes('--hooks')) {
 const {join}=await import('node:path'),{homedir}=await import('node:os');
 const playwrightIndex=process.env.FURY_PLAYWRIGHT||join(homedir(),'AppData/Roaming/npm/node_modules/agent-browser/node_modules/playwright-core/index.mjs');
 const {chromium}=await import(pathToFileURL(playwrightIndex));
 {
  const {wsServer}=createRequire(pathToFileURL(playwrightIndex))('./lib/utilsBundle.js');
  const {createServer}=await import('node:http'),{spawn}=await import('node:child_process');
  const server=new wsServer({noServer:true});let scenario='valid';
  const http=createServer((req,res)=>res.end('<input onclick="window.open(\'/socket/1/1/WebPage\')">'));
  http.on('upgrade',(req,socket,head)=>server.handleUpgrade(req,socket,head,peer=>server.emit('connection',peer)));
  server.on('connection',peer=>{
   peer.send(JSON.stringify({method:'Target.targetCreated',params:{targetInfo:{targetId:'fixture',type:'page'}}}));
   peer.on('message',raw=>{
    const outer=JSON.parse(raw),inner=JSON.parse(outer.params.message);
    if(scenario==='closed'){peer.close();return}
    if(inner.method==='Timeline.stop')peer.send(JSON.stringify({method:'Target.dispatchMessageFromTarget',params:{targetId:'fixture',message:JSON.stringify({method:'Timeline.eventRecorded',params:{record:{type:'RenderingFrame',startTime:scenario==='zero'?0:1,endTime:scenario==='zero'?0:1.25}}})}}));
    peer.send(JSON.stringify({method:'Target.dispatchMessageFromTarget',params:{targetId:'fixture',message:JSON.stringify({id:inner.id,...(scenario==='error'?{error:{code:-1,message:'fixture failure'}}:{result:{}})})}}));
   });
  });
  await new Promise(resolve=>http.listen(0,'127.0.0.1',resolve));
  try {
   for(const value of ['valid','zero','error','closed']) {
    scenario=value;
    const child=spawn(process.execPath,[fileURLToPath(new URL('./group-interaction-timing.mjs',import.meta.url)),'--trace-webkit','http://127.0.0.1:'+http.address().port],{stdio:['pipe','pipe','pipe']});
    let stdout='',stderr='',sent=false;
    child.stdout.on('data',data=>{stdout+=data;if(stdout.includes('WEBKIT_GROUP_TRACE_READY')&&!sent){sent=true;child.stdin.end('stop\n')}});
    child.stderr.on('data',data=>stderr+=data);
    const timeout=setTimeout(()=>child.kill(),12000);
    const exit=await new Promise(resolve=>child.on('close',resolve));clearTimeout(timeout);
    if(value==='valid') {assert.equal(exit,0,stderr);const result=JSON.parse(stdout.trim().split('\n').at(-1));assert.equal(result.maximum,250);assert.equal(result.over200,1)}
    else assert.equal(exit,1,value+': '+stderr);
    console.log('WEBKIT_TRACE_ENTRYPOINT: PASS',value);
   }
  } finally {for(const client of server.clients)client.terminate();server.close();await new Promise(resolve=>http.close(resolve));}
 }
 const {build}=require('esbuild');
 const bundle=await build({stdin:{contents:`
  import React,{StrictMode,useLayoutEffect} from 'react';
  import {createRoot} from 'react-dom/client';
  import {flushSync} from 'react-dom';
  import {useProfileWorkspace} from './src/useProfileWorkspace';
  import {useProfileGroups} from './src/useProfileGroups';
  import {api} from './src/api';
  function GroupProbe({scope}) {
    const groups=useProfileGroups(scope,{id:'project',origin:'local'},true);
    useLayoutEffect(()=>{window.groups=groups});
    return null;
  }
  window.renderGroups=(scope,read)=>{
    api.profileGroups=read;
    flushSync(()=>root.render(<StrictMode><GroupProbe scope={scope}/></StrictMode>));
  };
  import {applyBackupPreferences} from './src/backup';
  window.applyBackupPreferences=applyBackupPreferences;
  import {ProfileViews} from './src/components/ProfileViews';
  import {EMPTY_PROFILE_FILTERS} from './src/profileWorkspace';
  function Probe({scope,filters,projects,active}) {
    const store=useProfileWorkspace(scope);
    useLayoutEffect(()=>{window.activeWorkspace=store});
    return <ProfileViews key={scope} prefs={store.prefs} filters={filters} projects={projects} active={active} disabled={false}
      onApply={v=>{window.applied.push(v.id);return window.acceptView}} onChange={store.update} error={store.error} onReset={store.reset} onRetry={store.retry}/>;
  }
  const root=createRoot(document.getElementById('root'));
  window.applied=[];window.acceptView=true;
  window.renderWorkspace=(scope,filters={},projects=[],active=null)=>flushSync(()=>root.render(<StrictMode><Probe scope={scope} projects={projects} active={active} filters={{...EMPTY_PROFILE_FILTERS,...filters}}/></StrictMode>));
  window.unmountWorkspace=()=>flushSync(()=>root.unmount());
 `,resolveDir:fileURLToPath(new URL('../desktop/',import.meta.url)),loader:'tsx'},jsx:'automatic',bundle:true,write:false,format:'iife',platform:'browser',define:{'process.env.NODE_ENV':'"development"'}});
 const browser=await chromium.launch({channel:'msedge',headless:true});
 try {
  const page=await browser.newPage();const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await page.route('https://workspace.fixture/**',route=>route.fulfill({contentType:'text/html',body:'<div id="root"></div>'}));
  await page.goto('https://workspace.fixture/');await page.addScriptTag({content:bundle.outputFiles[0].text});
  const outcome=await page.evaluate(async base=>{
   const key=scope=>`fury.workspace.profiles:${scope}`,read=scope=>JSON.parse(localStorage.getItem(key(scope)));
   localStorage.setItem(key('A'),JSON.stringify(base));
   const flush=async()=>new Promise(resolve=>setTimeout(resolve,0));
   window.renderWorkspace('A');await flush();
   const old=window.activeWorkspace;
   old.update(p=>({...p,favorites:[...p.favorites,'local:first']}));await flush();
   window.renderWorkspace('B');await flush();
   const b=window.activeWorkspace, initialA=localStorage.getItem(key('A'));
   const rejectedAway=[old.update(p=>({...p,favorites:[]})),old.retry(),old.reset()];
   if(rejectedAway.some(Boolean)||localStorage.getItem(key('A'))!==initialA)throw Error('Stale A callback wrote after B');
   if(b.prefs.favorites.length)throw Error('B inherited A favorites');
   b.update(p=>({...p,favorites:['team:second']}));await flush();
   window.renderWorkspace('A');await flush();
   const returned=window.activeWorkspace;
   const rejectedReturn=[old.update(p=>({...p,favorites:[]})),old.retry(),old.reset(),b.update(p=>({...p,favorites:[]}))];
   if(rejectedReturn.some(Boolean))throw Error('A -> B -> A revived a stale callback');
   if(returned.prefs.favorites.join()!=='local:first')throw Error('A favorites were lost');
   // Same-turn updates and a later confirmation both consume current state.
   returned.update(p=>({...p,favorites:[...p.favorites,'local:concurrent']}));
   returned.update(p=>({...p,columns:['notes']}));await flush();
   if(read('A').favorites.length!==2||read('A').columns.join()!=='notes')throw Error('Functional edit replaced newer preferences');
   const {update, prefs:{favorites:beforeFold,grouping:{treeCollapsed:branches}}}=window.activeWorkspace;
   window.activeWorkspace.update(p=>({...p,grouping:{...p.grouping,collapsed:['local:p:g']}}));await flush();
   if(window.activeWorkspace.prefs.favorites!==beforeFold)throw Error('Folding a group invalidated the favorite filter cache');
   if(window.activeWorkspace.update!==update || window.activeWorkspace.prefs.grouping.treeCollapsed!==branches)throw Error('Table fold invalidated the navigation tree');
   update(p=>({...p,grouping:{...p.grouping,treeCollapsed:['local:p:parent']}}));await flush();
   const after=read('A').grouping;
   if(after.treeCollapsed.join()!=='local:p:parent'||after.collapsed.join()!=='local:p:g')throw Error('Navigation lost newer table folds');
   window.activeWorkspace.update(p=>({...p,favorites:[...p.favorites,'local:first']}));await flush();
   if(window.activeWorkspace.prefs.favorites!==beforeFold)throw Error('Normalized unchanged favorites invalidated the filter cache');
   window.activeWorkspace.update(p=>({...p,grouping:{...p.grouping,collapsed:[]}}));await flush();
   const actualSet=Storage.prototype.setItem;
   Storage.prototype.setItem=function(k,v){if(k===key('A'))throw new DOMException('Fixture quota','QuotaExceededError');return actualSet.call(this,k,v)};
   window.activeWorkspace.update(p=>({...p,favorites:[...p.favorites,'local:window-only']}));await flush();
   if(window.activeWorkspace.error!=='pw.storageFailed'||read('A').favorites.length!==2)throw Error('Failed write lost its window-only state');
   if(window.activeWorkspace.update(p=>({...p,columns:['unknown']})))throw Error('Invalid change was accepted');
   await flush();
   if(window.activeWorkspace.error!=='pw.storageFailed')throw Error('Invalid change hid a pending retry');
   Storage.prototype.setItem=actualSet;window.activeWorkspace.retry();await flush();
   if(read('A').favorites.length!==3||window.activeWorkspace.error)throw Error('Retry did not save latest state');
   const corrupt={...base,favorites:['local:preserved'],columns:['notes'],grouping:{version:99}};
   localStorage.setItem(key('C'),JSON.stringify(corrupt));window.renderWorkspace('C');await flush();
   if(window.activeWorkspace.error!=='pw.groupingInvalid')throw Error('Grouping damage was misclassified');
   window.activeWorkspace.reset();await flush();
   if(read('C').favorites.join()!=='local:preserved'||read('C').columns.join()!=='notes')throw Error('Group recovery erased independent preferences');
   const view={id:'broken',name:'Daily',query:'keep',tag:'',stage:'',openOnly:false,favoritesOnly:false,project:null,columns:base.columns,sort:base.sort,grouping:{version:99}};
   const grouped={...base,grouping:{...base.grouping,sort:{key:'manual',dir:'desc'},collapsed:['local:p:g']},views:[view]};
   const raw=JSON.stringify(grouped);localStorage.setItem(key('view'),raw);window.renderWorkspace('view');await flush();
   if(window.activeWorkspace.error!=='pw.groupingInvalid'||localStorage.getItem(key('view'))!==raw)throw Error('Damaged view changed storage on read');
   window.activeWorkspace.reset();await flush();
   const repaired=read('view');
   if('grouping' in repaired.views[0]||repaired.views[0].query!=='keep'||repaired.grouping.sort.key!=='manual'||repaired.grouping.collapsed[0]!=='local:p:g')throw Error('Damaged view replaced valid workspace groups');
   localStorage.setItem(key('damaged'),'{unreadable-original');window.renderWorkspace('damaged');await flush();
   if(window.activeWorkspace.error!=='pw.storageInvalid')throw Error('Unreadable original is not flagged');
   window.activeWorkspace.update(p=>({...p,grouping:{...p.grouping,recentProfiles:['local:successful-use']}}));await flush();
   if(localStorage.getItem(key('damaged'))!=='{unreadable-original')throw Error('Automatic activity overwrote the unreadable original before explicit recovery');
   window.activeWorkspace.reset();await flush();
   if(window.activeWorkspace.error||read('damaged').version!==1)throw Error('Explicit reset did not recover the unreadable store');
   const legacy='fury.sort.profiles',sort=JSON.stringify({key:'name',dir:'desc'});
   window.applyBackupPreferences({[legacy]:sort,[key('team:example')]:'unexpected','fury.sort.retired':'obsolete'});
   if(localStorage.getItem(key('team:example'))!==null||localStorage.getItem('fury.sort.retired')!==null)throw Error('Restore leaked non-local preferences');
   window.renderWorkspace('team:example');await flush();
   window.activeWorkspace.update(p=>({...p,columns:['notes']}));await flush();
   if(window.activeWorkspace.prefs.sort.key!==null||localStorage.getItem(legacy)!==sort)throw Error('Team consumed local sort');
   localStorage.setItem(key('local'),'');window.renderWorkspace('local');await flush();
   if(window.activeWorkspace.error!=='pw.storageInvalid'||localStorage.getItem(key('local'))!==''||localStorage.getItem(legacy)!==sort)throw Error('Empty original overwritten by legacy migration');
   window.renderWorkspace('A');await flush();localStorage.removeItem(key('local'));
   Storage.prototype.setItem=function(k,v){if(k===key('local'))throw new DOMException('Fixture quota','QuotaExceededError');return actualSet.call(this,k,v)};
   window.renderWorkspace('local');await flush();
   if(window.activeWorkspace.error!=='pw.storageFailed'||window.activeWorkspace.prefs.sort.dir!=='desc'||localStorage.getItem(legacy)!==sort)throw Error('Migration write failure discarded valid sort');
   window.activeWorkspace.update(p=>({...p,columns:['notes']}));await flush();
   Storage.prototype.setItem=actualSet;window.activeWorkspace.retry();await flush();
   if(window.activeWorkspace.error||read('local').sort.key!=='name'||read('local').columns.join()!=='notes'||localStorage.getItem(legacy)!==null)throw Error('Retry did not finish migration with latest changes');
   window.renderWorkspace('A');await flush();localStorage.removeItem(key('local'));localStorage.setItem(legacy,sort);
   const actualRemove=Storage.prototype.removeItem;
   Storage.prototype.removeItem=function(k){if(k===legacy)throw new DOMException('Fixture busy','SecurityError');return actualRemove.call(this,k)};
   window.renderWorkspace('local');await flush();Storage.prototype.removeItem=actualRemove;
   if(window.activeWorkspace.error||window.activeWorkspace.prefs.sort.key!=='name'||read('local').sort.dir!=='desc')throw Error('Legacy cleanup failure masked a persisted migration');
   window.renderWorkspace('A');await flush();localStorage.setItem(legacy,'broken');
   window.renderWorkspace('local');await flush();
   if(window.activeWorkspace.error||window.activeWorkspace.prefs.sort.dir!=='desc')throw Error('Stale sort overrode a committed workspace');
   window.activeWorkspace.update(p=>({...p,columns:['notes']}));await flush();
   if(localStorage.getItem(legacy)!==null||read('local').sort.dir!=='desc')throw Error('Local save failed to retire stale sort');
   window.renderWorkspace('A');await flush();localStorage.removeItem(key('local'));localStorage.setItem(legacy,'');
   window.renderWorkspace('local');await flush();
   if(window.activeWorkspace.error!=='pw.storageInvalid'||window.activeWorkspace.retry()||localStorage.getItem(legacy)!==''||localStorage.getItem(key('local'))!==null)throw Error('Unreadable legacy was silently replaced');
   window.activeWorkspace.reset();await flush();
   if(window.activeWorkspace.error||read('local').sort.key!==null||localStorage.getItem(legacy)!==null)throw Error('Explicit reset did not recover invalid legacy sort');
   window.renderWorkspace('A');await flush();localStorage.removeItem(key('local'));localStorage.setItem(legacy,sort);
   const actualGet=Storage.prototype.getItem;
   Storage.prototype.getItem=function(k){if(k===legacy)throw new DOMException('Fixture busy','SecurityError');return actualGet.call(this,k)};
   window.renderWorkspace('local');await flush();
   const blocked=window.activeWorkspace;
   if(blocked.error!=='pw.readFailed'||blocked.reset()||blocked.retry())throw Error('Transient legacy access offered destructive recovery');
   Storage.prototype.getItem=actualGet;
   if(read('local')!==null||localStorage.getItem(legacy)!==sort)throw Error('Legacy access error discarded original');
   blocked.retry();await flush();
   if(window.activeWorkspace.error||read('local').sort.dir!=='desc'||localStorage.getItem(legacy)!==null)throw Error('Read retry did not finish legacy migration');
   Storage.prototype.getItem=function(k){if(k===key('damaged'))throw new DOMException('Fixture busy','SecurityError');return actualGet.call(this,k)};
   window.renderWorkspace('damaged');await flush();
   const pendingRead=window.activeWorkspace;
   Storage.prototype.getItem=actualGet;localStorage.setItem(key('damaged'),'broken');
   if(pendingRead.error!=='pw.readFailed'||pendingRead.retry())throw Error('Corrupted retry reported success');
   await flush();
   if(window.activeWorkspace.error!=='pw.storageInvalid'||localStorage.getItem(key('damaged'))!=='broken')throw Error('Read retry replaced damaged preferences');
   window.renderWorkspace('local');await flush();
   if(pendingRead.retry()||pendingRead.reset()||window.activeWorkspace.error)throw Error('Stale recovery reached the next workspace');
   const closed=window.activeWorkspace;window.unmountWorkspace();
   if(closed.update(p=>({...p,favorites:[]}))||closed.retry()||closed.reset())throw Error('Unmounted callbacks still write');
   if(read('B').favorites.join()!=='team:second')throw Error('Another operator preference was modified');
   return 'A/B/A and unmount fence; latest functional writes; quota retry; group-only recovery; unreadable-original protection; legacy read retry and migration, damaged retry and stale callbacks; StrictMode';
  },newWorkspacePrefs());
  assert.deepEqual(errors,[]);console.log(`WORKSPACE_SCOPE_HOOKS: PASS (${outcome})`);
  await page.reload();await page.addScriptTag({content:bundle.outputFiles[0].text});
  await page.evaluate(()=>{
   localStorage.setItem('fury.language','zh');
   localStorage.removeItem('fury.workspace.profiles:local');
   window.applyBackupPreferences({'fury.sort.profiles':JSON.stringify({key:'name',dir:'desc'})});
   const original=Storage.prototype.setItem;
   Storage.prototype.setItem=function(k,v){
    if(k==='fury.workspace.profiles:local')throw new DOMException('Fixture quota','QuotaExceededError');
    return original.call(this,k,v);
   };
   window.releaseQuota=()=>{Storage.prototype.setItem=original};
   window.renderWorkspace('local');
  });
  page.setDefaultTimeout(5000);
  const alert=page.getByRole('alert');
  await page.getByText('显示列',{exact:true}).click();
  const notes=page.getByRole('checkbox',{name:'备注'});
  await notes.check();
  await page.evaluate(()=>window.renderWorkspace('local',{query:'界'.repeat(167)}));
  await page.getByRole('button',{name:'保存视图',exact:true}).click();
  await alert.filter({hasText:'500'}).waitFor();
  assert.equal(await page.getByRole('dialog').count(),0);
  await page.evaluate(()=>window.renderWorkspace('local'));
  await alert.filter({hasText:'500'}).waitFor({state:'detached'});
  await page.evaluate(()=>window.releaseQuota());
  await alert.getByRole('button',{name:'重试保存偏好'}).click();
  await alert.waitFor({state:'detached'});
  await page.reload();await page.addScriptTag({content:bundle.outputFiles[0].text});
  await page.evaluate(()=>window.renderWorkspace('local'));
  await page.getByText('显示列',{exact:true}).click();
  assert.equal(await notes.isChecked(),true);
  assert.deepEqual(await page.evaluate(()=>window.activeWorkspace.prefs.sort),{key:'name',dir:'desc'});
  await page.evaluate(()=>{localStorage.setItem('fury.workspace.profiles:damaged','');window.renderWorkspace('damaged')});
  await alert.getByRole('button',{name:'重置工作台偏好'}).click();
  await alert.waitFor({state:'detached'});
  assert.equal(await page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:damaged')).version),1);
  assert.deepEqual(errors,[]);console.log('WORKSPACE_RECOVERY_CONTROLS: PASS (Chinese retry, notes and sort after reload, explicit reset)');
  const setFilters=filters=>page.evaluate(value=>window.renderWorkspace('local',value),filters);
  const stored=()=>page.evaluate(()=>JSON.parse(localStorage.getItem('fury.workspace.profiles:local')));
  const button=name=>page.getByRole('button',{name,exact:true});
  const submitName=async name=>{
   await page.getByPlaceholder('视图名称').fill(name);
   await page.locator('#ask-confirm').click();
  };
  const limit='界'.repeat(166)+'ab';
  await setFilters({query:limit});
  await page.evaluate(()=>window.activeWorkspace.update(p=>({...p,favorites:['local:keep']})));
  await button('保存视图').click();await submitName('保留的视图');
  const original=await stored();
  assert.equal(original.views[0].query,limit);
  for(const filters of [{query:limit+'c'},{tag:'x'.repeat(161)},{stage:'界'.repeat(54)}]){
   await setFilters(filters);
   await button('更新视图').click();
   assert.equal(await button('重置工作台偏好').count(),0,'A rejected edit must not offer to erase saved data');
   await alert.filter({hasText:'500'}).waitFor();
   assert.deepEqual(await stored(),original);
   await button('保存视图').click();
   assert.equal(await page.getByRole('dialog').count(),0);
   assert.deepEqual(await stored(),original);
  }
  await button('重命名视图').click();await submitName('已重命名');
  assert.equal((await stored()).views[0].query,limit);
  assert.equal((await stored()).views[0].name,'已重命名');
  await setFilters({query:'更正',tag:'x'.repeat(160),stage:'y'.repeat(160)});
  await button('更新视图').click();await alert.waitFor({state:'detached'});
  const corrected=await stored();
  assert.equal(corrected.views[0].query,'更正');assert.equal(corrected.views[0].id,original.views[0].id);
  assert.deepEqual(corrected.favorites,['local:keep']);assert.deepEqual(corrected.columns,original.columns);
  await page.reload();await page.addScriptTag({content:bundle.outputFiles[0].text});await setFilters({});
  assert.deepEqual(await page.evaluate(()=>window.activeWorkspace.prefs),corrected);
  console.log('WORKSPACE_VIEW_EDIT: PASS (UTF-8 limits, create/update/rename, retained favorites and reload)');
  const rejected=await page.evaluate(()=>window.activeWorkspace.update(p=>({...p,columns:['unknown']})));
  assert.equal(rejected,false);
  assert.equal(await page.evaluate(()=>window.activeWorkspace.reset()),false);
  assert.equal(await page.evaluate(()=>window.activeWorkspace.update(p=>({...p,grouping:{version:99}}))),false);
  assert.deepEqual(await stored(),corrected);
  assert.equal(await button('重置工作台偏好').count(),0);
  await alert.filter({hasText:'已保留之前的偏好'}).waitFor();
  await page.getByText('显示列',{exact:true}).click();await notes.uncheck();
  await alert.waitFor({state:'detached'});
  assert.equal((await stored()).columns.includes('notes'),false);
  assert.deepEqual((await stored()).views,corrected.views);
  assert.deepEqual(errors,[]);console.log('WORKSPACE_INVALID_EDIT: PASS (old preferences unchanged, subsequent write accepted)');
  await page.evaluate(()=>{
   window.renderWorkspace('away');
   const get=Storage.prototype.getItem;
   Storage.prototype.getItem=function(k){if(k==='fury.workspace.profiles:local')throw new DOMException('Fixture busy','SecurityError');return get.call(this,k)};
   window.restoreReads=()=>{Storage.prototype.getItem=get};
   window.renderWorkspace('local');
  });
  assert.equal(await button('重置工作台偏好').count(),0,'Temporary read error must not offer reset');
  assert.equal(await page.evaluate(()=>window.activeWorkspace.update(p=>({...p,columns:[]}))),false);
  assert.ok(await button('保存视图').isDisabled());
  const retryRead=button('重试读取偏好');await retryRead.click();await retryRead.waitFor();
  await page.evaluate(()=>window.restoreReads());
  const preserved=await stored();
  assert.deepEqual(preserved.views,corrected.views);assert.deepEqual(preserved.favorites,['local:keep']);
  await retryRead.focus();await page.keyboard.press('Enter');await alert.waitFor({state:'detached'});
  assert.deepEqual(await page.evaluate(()=>window.activeWorkspace.prefs),preserved);
  assert.deepEqual(await stored(),preserved);
  assert.deepEqual(errors,[]);console.log('WORKSPACE_READ_RETRY: PASS (no reset, repeated failure, keyboard retry, views and favorites preserved)');
  const ref={id:'same',origin:'team'},other={id:'same',origin:'local'};
  const view={...corrected.views[0],project:ref};
  const legacyView={...view,project:{...ref,name:'Old project',profile_count:12,permissions:['obsolete']}};
  const originalPrefs={...preserved,views:[legacyView]};
  await page.evaluate(p=>{
   window.renderWorkspace('away');
   localStorage.setItem('fury.workspace.profiles:local',JSON.stringify(p));
   window.renderWorkspace('local');
  },originalPrefs);
  assert.deepEqual(await stored(),originalPrefs,'Loading a legacy view must not write to storage');
  assert.deepEqual(await page.evaluate(()=>window.activeWorkspace.prefs.views[0].project),ref,'Saved views keep only project identity');
  const showProjects=projects=>page.evaluate(({projects,other})=>window.renderWorkspace('local',{query:'different'},projects,other),{projects,other});
  const select=page.getByRole('combobox',{name:'保存的视图'});
  await showProjects([other]);await select.selectOption(view.id);
  await alert.filter({hasText:'未切换项目'}).waitFor();
  assert.equal(await button('更新视图').isDisabled(),true,'Unavailable view must not be rebound to the active project');
  assert.deepEqual(await page.evaluate(()=>window.applied),[]);
  await button('重命名视图').click();await submitName('原项目');
  assert.deepEqual((await stored()).views,[{...view,name:'原项目'}]);
  assert.ok(await button('更新视图').isDisabled());
  await showProjects([other,ref]);
  assert.equal(await select.inputValue(),'','Restored project needs an explicit selection');
  await page.evaluate(()=>{window.acceptView=false});await select.selectOption(view.id);
  assert.equal(await select.inputValue(),'');
  await page.evaluate(()=>{window.acceptView=true});await select.selectOption(view.id);
  assert.equal(await select.inputValue(),view.id);assert.ok(await button('更新视图').isEnabled());
  await showProjects([other]);await alert.filter({hasText:'未切换项目'}).waitFor();
  assert.ok(await button('更新视图').isDisabled());
  const focused=control=>control.evaluate(el=>document.activeElement===el);
  const beforeCancel=await stored();
  const remove=button('删除视图');
  await remove.focus();await page.keyboard.press('Enter');
  await page.locator('#ask-confirm').press('Escape');
  await page.waitForFunction(()=>document.activeElement?.textContent==='删除视图');
  assert.deepEqual(await stored(),beforeCancel,'Cancel retains the unavailable view and selection');
  assert.equal(await select.inputValue(),view.id);
  await page.keyboard.press('Enter');await page.locator('#ask-confirm').press('Enter');
  await alert.waitFor({state:'detached'});
  assert.deepEqual(await stored(),{...beforeCancel,views:[]});
  assert.ok(await focused(select),'Removing the Delete button returns focus to Saved views');
  assert.deepEqual(errors,[]);console.log('WORKSPACE_MISSING_PROJECT: PASS (origin + ID, rename, explicit reapply, cancellation, removal and delete)');
  await page.evaluate(views=>window.activeWorkspace.update(p=>({...p,views})),fullViews.slice(0,29));
  await button('保存视图').click();await submitName(' Daily ');
  const full=await stored();assert.equal(full.views.length,30);assert.equal(full.views.at(-1).name,'Daily');
  await button('保存视图').click();await submitName('Overflow');
  await alert.filter({hasText:'30'}).waitFor();assert.deepEqual(await stored(),full);
  await button('重命名视图').click();await submitName(' VIEW 1 ');
  await alert.filter({hasText:'30'}).waitFor();assert.deepEqual(await stored(),full);
  await button('重命名视图').click();await submitName(' DAILY ');await alert.waitFor({state:'detached'});
  full.views.at(-1).name='DAILY';assert.deepEqual(await stored(),full);
  assert.deepEqual(errors,[]);console.log('WORKSPACE_VIEW_CAP: PASS (30 accepted, 31 rejected, duplicate rejected, case-only rename at capacity)');
  await page.reload();await page.addScriptTag({content:bundle.outputFiles[0].text});
  await page.evaluate(async()=>{
    const frame=()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    const pending=[];
    const request=(_id,_origin,edit)=>new Promise((resolve,reject)=>pending.push({edit,resolve,reject}));
    const data=revision=>({revision,groups:[],members:[]});
    window.renderGroups('A',request);
    if(!window.groups.loading||!pending.length)throw Error('Missing initial group load');
    for(const call of pending.splice(0))call.resolve(data(1));
    await frame();
    const first=window.groups,slow=first.refresh(true);
    void first.refresh(true);await frame();
    if(window.groups.loading||pending.length!==1)throw Error('A poll disabled controls or overlapped a pending read');
    const read=pending.shift(),save=first.apply({action:'create',name:'Group'});
    const write=pending.shift();
    if(write?.edit.expected_revision!==1)throw Error('Missing group revision during a poll');
    write.resolve(data(2));await save;read.resolve(data(1));await slow;await frame();
    if(window.groups.data.revision!==2||window.groups.saving)throw Error('A late poll replaced a successful edit');
    const manual=window.groups.refresh();void window.groups.refresh(true);await frame();
    if(!window.groups.loading||pending.length!==1)throw Error('A poll displaced a manual refresh');
    pending.shift().reject({status:503});await manual;await frame();
    if(window.groups.data.revision!==2||window.groups.error?.status!==503)throw Error('Transient read failure lost the last snapshot');
    const denied=window.groups.refresh();pending.shift().reject({status:403});await denied;await frame();
    if(window.groups.data||window.groups.error?.status!==403)throw Error('Access loss retained group data');
    window.renderGroups('B',request);
    void first.refresh();
    if(pending.length!==1)throw Error('A stale group refresh displaced the current scope');
    pending.shift().resolve(data(3));await frame();
    if(window.groups.data?.revision!==3||window.groups.loading)throw Error('Wrong scope after a stale group refresh');
    const other=window.groups;
    const delayedWrite=other.apply({action:'create',name:'Another group'});
    const oldWrite=pending.shift();
    window.renderGroups('A',request);
    if(pending.length!==1)throw Error('The previous scope blocked a group read');
    pending.shift().resolve(data(4));await frame();
    oldWrite.resolve(data(5));
    if(await delayedWrite!==null)throw Error('A late edit escaped its group scope');
    void first.refresh();void first.apply({action:'create',name:'Old callback'});
    if(pending.length||window.groups.data?.revision!==4)throw Error('Old callbacks reactivated after switching back');
    const conflict=window.groups.apply({action:'create',name:'Conflict'});
    pending.shift().reject({status:409});await conflict;await frame();
    if(window.groups.error?.status!==409||window.groups.saving)throw Error('Group conflict was not available for review');
    void window.groups.refresh(true);
    if(pending.length)throw Error('A poll acknowledged an unresolved group conflict');
    const retry=window.groups.refresh();
    pending.shift().reject({status:503});await retry;await frame();
    void window.groups.refresh(true);
    if(pending.length||window.groups.error?.status!==503)throw Error('A failed review resumed polling');
    window.renderGroups('B',request);
    const abandoned=pending.shift();
    window.renderGroups('A',request);
    if(pending.length!==1)throw Error('An abandoned conflict blocked the returning group scope');
    pending.shift().resolve(data(6));abandoned.reject({status:403});await frame();
    const returned=window.groups;
    if(returned.error||returned.loading||returned.data?.revision!==6)throw Error('A late read affected the returning group scope');
    window.unmountWorkspace();
    void returned.refresh();void returned.apply({action:'create',name:'Unmounted callback'});
    if(pending.length)throw Error('Unmounted group callback issued a request');
  });
  assert.deepEqual(errors,[]);console.log('GROUP_REFRESH_HOOKS: PASS slow poll, write, manual read, transient error, access loss, conflict review and scope re-entry');
  const timing=await browser.newPage();
  try {
    await timing.setContent('<input id="profile-search"><p class="profileListCount">Showing 0 / 10000 profiles</p>');
    await timing.locator('input').evaluate(startGroupSample,{label:'filter',event:'input',expected:1});
    assert.equal(await timing.evaluate(()=>window.__furyGroupSample),null,'Arming without an event records no sample');
    await timing.evaluate(()=>{
      document.querySelector('input').dispatchEvent(new Event('input',{bubbles:true}));
      setTimeout(()=>{document.querySelector('p').textContent='Showing 1 / 10000 profiles'},180);
    });
    const elapsed=await timing.evaluate(()=>window.__furyGroupSample);
    assert.ok(elapsed>=180 && elapsed<2000,`Wait for the actual DOM feedback: ${elapsed}`);
    const readyAt=await timing.evaluate(()=>window.__furyGroupLast.readyAt);
    assert.ok(readyAt>=180 && readyAt<elapsed,'Report the DOM-ready frame separately from the following frame');
    await timing.locator('input').evaluate(startGroupSample,{label:'filter',event:'input',expected:2});
    await timing.locator('input').dispatchEvent('input');
    assert.equal(await timing.evaluate(()=>window.__furyGroupSample),null,'A missing DOM result times out instead of passing');
    assert.equal(await timing.evaluate(()=>window.__furyGroupLast.seq),2);
    assert.equal(await timing.evaluate(()=>window.__furyGroupLast.readyAt),null);
    console.log('GROUP_TIMING_OBSERVER: PASS event required, delayed DOM counted, missing result times out, sequence advances');
  } finally {await timing.close()}
 } finally {await browser.close()}
}

const treeData={...groupData,groups:[
 {...groupData.groups[0],id:'root',name:'Root',rank:1024,parent_id:null},
 {...groupData.groups[0],id:'child',name:'Child',rank:2048,parent_id:'root'},
 {...groupData.groups[0],id:'leaf',name:'Leaf',rank:1024,parent_id:'child'},
 {...groupData.groups[0],id:'second',name:'Second',rank:1024,parent_id:'root'},
 {...groupData.groups[0],id:'other',name:'Other',rank:2048,parent_id:null},
]};
const nodePrefs={...newWorkspacePrefs().grouping,sort:{key:'manual',dir:'asc'}};
const treeNodes=orderedGroupNodes(treeData,nodePrefs);
assert.deepEqual(treeNodes.map(n=>[n.id,n.depth,n.path]),[
 ['root',0,'Root'],['second',1,'Root / Second'],['child',1,'Root / Child'],['leaf',2,'Root / Child / Leaf'],['other',0,'Other']]);
assert.deepEqual(treeNodes.map(n=>n.subtreeCount),[4,1,2,1,1]);
assert.deepEqual(treeNodes[0].children.map(n=>n.id),['second','child']);
assert.equal(treeNodes[0].children[1].children[0],treeNodes[3]);
assert.ok(treeData.groups.every(g=>g.profile_count===1 && !('children' in g)));
assert.deepEqual(reorderChange(treeData,{kind:'group',id:'child',position:'top'}),{action:'reorder_group',id:'child',previous_id:null,next_id:'second'});
assert.throws(()=>reorderChange(treeData,{kind:'group',id:'child',position:{id:'other',edge:'after'}}),/groups.changed/);
assert.equal(orderedGroupNodes({...treeData,groups:treeData.groups.map(g=>g.id==='root'?{...g,parent_id:'leaf'}:g)}).length,0);
const treePrefs={...newWorkspacePrefs(),grouping:{...newWorkspacePrefs().grouping,treeCollapsed:[groupRef(project,'root')]}};
assert.deepEqual(sanitizeWorkspace(treePrefs).grouping.treeCollapsed,treePrefs.grouping.treeCollapsed);
assert.deepEqual(groupViewPreferences(treePrefs.grouping).treeCollapsed,treePrefs.grouping.treeCollapsed);
assert.deepEqual(sanitizeWorkspace({...treePrefs,grouping:{...treePrefs.grouping,treeCollapsed:['bad']}}).grouping.treeCollapsed??[],[]);
const treeRepaired=reconcileWorkspaceGroups({...treePrefs,grouping:{...treePrefs.grouping,treeCollapsed:[deletedRef,validRef]}},project,groupData);
assert.deepEqual(treeRepaired.grouping.treeCollapsed,[validRef]);
console.log('GROUP_TREE_LOGIC: PASS depth-first sibling sorts/path selectors; cross-parent reorder rejected; cyclic tree not flattened; independent branch collapse survives preferences/views and exact-scope repair');
