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
