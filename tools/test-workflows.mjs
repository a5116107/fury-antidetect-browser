// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import test from 'node:test';
const ts=(await import(pathToFileURL(resolve('desktop/node_modules/typescript/lib/typescript.js')))).default;
const code=ts.transpileModule(readFileSync('desktop/src/workflow.ts','utf8'),{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText;
const {workflowStep,workflowVariables,workflowNodes,editWorkflowSteps,moveWorkflowStep,reorderWorkflowStep,renameWorkflowReferences,workflowTemplate,workflowBindings,workflowBindingsValid,scriptWorkflow}=await import('data:text/javascript;base64,'+Buffer.from(code).toString('base64'));
const label=k=>k;
const recoveryCode=ts.transpileModule(readFileSync('desktop/src/workflowRecovery.ts','utf8'),{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText;
const {WorkflowRecoveryWriter}=await import('data:text/javascript;base64,'+Buffer.from(recoveryCode).toString('base64'));
const modelCode=ts.transpileModule(readFileSync('desktop/src/model.ts','utf8'),{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText;
const {modelRepairSource,modelScriptDiff}=await import('data:text/javascript;base64,'+Buffer.from(modelCode).toString('base64'));
test('model repair accepts only complete source JSON within the UTF-8 script limit',()=>{
 const source='export async function main(ctx) { return {result:2}; }\n';
 assert.equal(modelRepairSource(JSON.stringify({source})),source);
 for(const value of [null,[],true,1,'source',{},{source:''},{source:' \n'},{source:1},{source:null},{source:'a\0b'},{source,tools:[]}])assert.equal(modelRepairSource(JSON.stringify(value)),null);
 for(const text of ['```json\n'+JSON.stringify({source})+'\n```','{"source":"unfinished',JSON.stringify({source})+' trailing'])assert.equal(modelRepairSource(text),null);
 assert.equal(modelRepairSource(JSON.stringify({source:'界'.repeat(16384)})),'界'.repeat(16384));
 assert.equal(modelRepairSource(JSON.stringify({source:'界'.repeat(16385)})),null,'The limit counts bytes, not JavaScript characters');
});
test('script diff retains exact changed text, CRLF and final-newline differences',()=>{
 assert.equal(modelScriptDiff('a\nb\nc\n','a\nB\nc\n'),'@@ -2,1 +2,1 @@\n a\n-b\n+B\n c\n ');
 assert.equal(modelScriptDiff('a\r\nb\r\n','a\nb\n'),'@@ -1,2 +1,2 @@\n-a␍\n-b␍\n+a\n+b\n ');
 assert.equal(modelScriptDiff('a','a\n'),'@@ -2,0 +2,1 @@\n a\n+');
 assert.equal(modelScriptDiff('a\n','a'),'@@ -2,1 +2,0 @@\n a\n-');
 assert.equal(modelScriptDiff('one\nold\nkept\nremoved\nend','one\nnew\nkept\nadded\nend'),'@@ -2,3 +2,3 @@\n one\n-old\n-kept\n-removed\n+new\n+kept\n+added\n end');
});
const defer=()=>{let resolve;const promise=new Promise(r=>resolve=r);return {promise,resolve};};
const content=name=>({name,notes:'',graph:{steps:[],inputs:[],outputs:[]},reset_trust:false});
const document={id:'original',revision:2,name:'Saved',notes:'',draft:content('').graph,versions:[]};
test('one recovery writer serializes delayed autosave and discard without reviving discarded input',async()=>{
 const started=defer(),gate=defer(),calls=[];let active;
 const call=async(action,params)=>{calls.push(action);if(action==='recovery.open'){started.resolve();await gate.promise;active={id:'buffer',revision:1,content:params.content};return {recovery:active};}
  assert.equal(params.revision,active.revision);active=undefined;return {};};
 const writer=new WorkflowRecoveryWriter(call,document);
 const checkpoint=writer.checkpoint(content('Unsaved'));await started.promise;
 const discard=writer.discard();assert.deepEqual(calls,['recovery.open']);gate.resolve();await checkpoint;await discard;
 assert.deepEqual(calls,['recovery.open','recovery.discard']);assert.equal(active,undefined);
});
test('slow persistence coalesces queued automatic checkpoints to the newest input',async()=>{
 const started=defer(),gate=defer(),names=[];let revision=0;
 const call=async(action,params)=>{names.push(params.content.name);if(action==='recovery.open'){started.resolve();await gate.promise;}return {recovery:{id:'buffer',revision:++revision,content:params.content}};};
 const writer=new WorkflowRecoveryWriter(call,document),first=writer.checkpoint(content('First'));await started.promise;
 const middle=writer.checkpoint(content('Middle')),latest=writer.checkpoint(content('Latest'));gate.resolve();await Promise.all([first,middle,latest]);
 assert.deepEqual(names,['First','Latest'],'Obsolete intermediate edits do not produce extra writes or block explicit save');
});
test('save consumes the newest recovery once, retains input on failure, and follows the new document revision',async()=>{
 const calls=[];let revision=0,fail=true;
 const call=async(action,params)=>{calls.push([action,params]);if(action.startsWith('recovery.'))return {recovery:{id:'buffer',revision:++revision,content:params.content}};
  assert.equal(params.recovery_revision,revision);if(fail){fail=false;throw {code:'wf.changed'};}
  return {id:'original',items:[{...document,revision:3,name:'Latest'}],recoveries:[]};};
 const writer=new WorkflowRecoveryWriter(call,document);
 await writer.checkpoint(content('First'));await assert.rejects(writer.commit(content('Latest')),e=>e.code==='wf.changed');
 const result=await writer.commit(content('Latest'));assert.equal(result.document.revision,3);
 assert.deepEqual(calls.map(c=>c[0]),['recovery.open','recovery.save','save','save'],'Identical content reuses its retained revision on retry');
 await writer.checkpoint(content('Next edit'));assert.equal(calls.at(-1)[1].base_revision,3);
});
test('stale recovery can be copied without changing another editor buffer and deliberate discard can close',async()=>{
 const calls=[];const stale={id:'stale',revision:1,content:content('Old')};
 const call=async(action,params)=>{calls.push([action,params]);if(action==='recovery.save'||action==='recovery.discard')throw {code:'wf.recoveryChanged'};
  if(action==='recovery.open')return {recovery:{id:'independent',revision:1,content:params.content}};
  assert.equal(params.recovery_id,'independent');return {id:'copy',items:[{...document,id:'copy',revision:1}],recoveries:[{id:'stale',revision:2}]};};
 const writer=new WorkflowRecoveryWriter(call,document,stale);
 const result=await writer.commit(content('Current local input'),true);assert.equal(result.id,'copy');assert.equal(result.recoveries[0].id,'stale');
 assert.equal(calls.find(c=>c[0]==='recovery.open')[1].document_id,'');
 await new WorkflowRecoveryWriter(call,document,stale).discard();
});
test('an unchanged cached recovery consumed elsewhere still allows explicit save as a new workflow',async()=>{
 let opens=0;const draft=content('Kept local input'),stale={id:'consumed',revision:1,content:draft};
 const call=async(action,params)=>{
  if(action==='recovery.open'){opens++;return {recovery:{id:'new-buffer',revision:1,content:params.content}};}
  if(params.recovery_id==='consumed')throw {code:'wf.recoveryMissing'};
  return {id:'copy',items:[{...document,id:'copy',revision:1}],recoveries:[]};
 };
 const result=await new WorkflowRecoveryWriter(call,document,stale).commit(draft,true);
 assert.equal(result.id,'copy');assert.equal(opens,1);
});
test('moving a nested node preserves branch ownership and current node identities',()=>{
 const first=workflowStep('wait','First'),second=workflowStep('wait','Second'),other=workflowStep('navigate','Other');
 const branch={...workflowStep('branch','Condition'),yes:[first,second],no:[other]};
 const moved=moveWorkflowStep([branch],second.id,-1);
 assert.deepEqual(moved[0].yes.map(s=>s.id),[second.id,first.id]);assert.equal(moved[0].no[0],other);
 assert.deepEqual(reorderWorkflowStep(moved,first.id,other.id),moved,'Drag cannot move across branches or create a cycle');
 assert.deepEqual(reorderWorkflowStep(moved,first.id,second.id)[0].yes.map(s=>s.id),[first.id,second.id]);
 const edited=editWorkflowSteps(moved,second.id,s=>({...s,milliseconds:700}));assert.equal(edited[0].yes[0].milliseconds,700);
 assert.equal(workflowNodes(editWorkflowSteps(edited,branch.id,()=>null)).length,0,'Removing a parent removes all owned children');
});
test('variable picker reflects path sources, branches and loop item scope',()=>{
 const read=name=>({...workflowStep('read',name),variable:name});
 const start=workflowStep('navigate','start');
 const yes=read('both'),no=read('both'),partial=read('partial'),loopStep=workflowStep('navigate','loop item');
 const each={...workflowStep('for_each','List'),variable:'urls',item:'item',steps:[loopStep,read('local')]};
 const graph={inputs:[{name:'urls',label:'URLs',kind:'list'}],outputs:[],steps:[start,{...workflowStep('branch','branch'),yes:[yes,partial],no:[no]},each]};
 assert.deepEqual(workflowVariables(graph,start.id).map(v=>v.name),['urls']);
 assert.deepEqual(workflowVariables(graph,loopStep.id).map(v=>v.name),['urls','both','item']);
 assert.deepEqual(workflowVariables(graph).map(v=>v.name),['urls','both'],'One branch and loop-local outputs do not escape their scope');
});
test('all product templates have unique real nodes and no implicit destination',()=>{
 for(const name of ['visit','form','loop']){
  const graph=workflowTemplate(name,label),nodes=workflowNodes(graph.steps),ids=nodes.map(n=>n.id);
  assert.equal(ids.length,new Set(ids).size);
  assert.ok(nodes.length>0);assert.ok(!JSON.stringify(graph).includes('https://'));
  const inputs=workflowBindings(graph);assert.equal(workflowBindingsValid(graph,inputs),false);
 }
 const graph={inputs:[{name:'secret',kind:'secret',required:true},{name:'count',kind:'number',required:true}],outputs:[],steps:[]};
 assert.equal(workflowBindingsValid(graph,{secret:'PLAINTEXT',count:3}),false);
 assert.equal(workflowBindingsValid(graph,{secret:{secret_id:crypto.randomUUID()},count:'3'}),false);
 assert.equal(workflowBindingsValid(graph,{secret:{secret_id:crypto.randomUUID()},count:3}),true);
});
test('renaming a variable updates exact references and outputs without changing literal data',()=>{
 const graph=workflowTemplate('visit',label);graph.outputs=['title'];
 graph.steps.push({...workflowStep('type','Fill'),selector:'#title',text:'{{title}} / {{titleExtra}} / title'});
 const renamed=renameWorkflowReferences(graph,'title','pageTitle');
 assert.deepEqual(renamed.outputs,['pageTitle']);assert.equal(renamed.steps.at(-1).text,'{{pageTitle}} / {{titleExtra}} / title');
 assert.equal(renamed.steps.at(-1).selector,'#title');
 const nested={...workflowStep('for_each','List'),variable:'urls',item:'title',steps:[{...workflowStep('navigate','Open'),url:'{{title}}'}]};
 const scoped=renameWorkflowReferences({...graph,steps:[nested]},'title','pageTitle');
 assert.equal(scoped.steps[0].steps[0].url,'{{title}}','Another loop item shadows this variable');
});

test('script templates use the original graph, an explicit input and no built-in destination',()=>{
 for(const language of ['javascript','python']){
  const graph=scriptWorkflow(language);assert.deepEqual(graph.steps,[]);assert.equal(graph.script.language,language);
  assert.equal(graph.script.entrypoint,'main');assert.equal(graph.script.use_credentials,false);
  assert.equal(graph.script.source.includes('https://'),false);assert.deepEqual(graph.outputs,['result']);
  assert.equal(workflowBindingsValid(graph,workflowBindings(graph)),false);
  assert.equal(workflowBindingsValid(graph,{url:'http://fixture.invalid/'}),true);
 }
});
