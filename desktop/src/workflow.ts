// SPDX-License-Identifier: AGPL-3.0-or-later
export type WorkflowType="text"|"number"|"boolean"|"list"|"secret";
export interface WorkflowInput { name:string;label:string;kind:WorkflowType;required:boolean;default?:unknown|null }
export type WorkflowAction=
  |{kind:"navigate";url:string}
  |{kind:"click";selector:string;timeout_ms:number}
  |{kind:"type";selector:string;text:string;clear:boolean;submit:boolean;timeout_ms:number}
  |{kind:"wait";milliseconds:number}
  |{kind:"read";selector:string;variable:string;sensitive:boolean;timeout_ms:number}
  |{kind:"branch";variable:string;equals:unknown;yes:WorkflowStep[];no:WorkflowStep[]}
  |{kind:"repeat";count:number;steps:WorkflowStep[]}
  |{kind:"for_each";variable:string;item:string;steps:WorkflowStep[]}
  |{kind:"assert";variable:string;equals:unknown}
  |{kind:"screenshot"};
export type WorkflowStep={id:string;label:string}&WorkflowAction;
export interface WorkflowScript {language:"javascript"|"python";source:string;entrypoint:"main";timeout_ms:number;use_credentials:boolean}
export interface ScriptRuntime {language:WorkflowScript["language"];path:string;sha256:string;version:string}
export interface ScriptTrust {revision:number;digest:string;source_digest:string;runtime:ScriptRuntime;created_ms:number}
export interface WorkflowGraph {script?:WorkflowScript;inputs:WorkflowInput[];outputs:string[];steps:WorkflowStep[]}
export interface WorkflowVersion {number:number;created_ms:number;digest:string;graph:WorkflowGraph}
export interface WorkflowFileSource {name:string;sha256:string}
export interface WorkflowImportPreview {name:string;notes:string;graph:WorkflowGraph;source:WorkflowFileSource}
export interface WorkflowDocument {source?:WorkflowFileSource;id:string;name:string;notes:string;revision:number;draft:WorkflowGraph;versions:WorkflowVersion[];next_version:number;trust_revision?:number;script_trust?:ScriptTrust}
export interface WorkflowEdit {name:string;notes:string;graph:WorkflowGraph;reset_trust:boolean}
export interface WorkflowRecovery {id:string;document_id:string;base_revision:number;revision:number;updated_ms:number;source?:WorkflowFileSource;content:WorkflowEdit}
export interface WorkflowRecoverySummary {id:string;revision:number;name:string;updated_ms:number;state:"new"|"available"|"changed"|"deleted"}
export interface WorkflowLibrary {items:WorkflowDocument[];recoveries:WorkflowRecoverySummary[]}
export interface WorkflowInvocation {id:string;version:number;bindings:Record<string,unknown>;debug:boolean;draft_revision?:number|null;digest?:string;definition?:WorkflowGraph}
export interface WorkflowSecret {id:string;name:string}
export interface WorkflowIssue {node:string|null;code:string}
export interface WorkflowStepResult {sequence:number;node:string;label:string;kind:WorkflowAction["kind"]|"script";path:string;state:string;started_ms:number;finished_ms:number|null;code:string|null;detail:string|null;image:boolean}
export interface WorkflowVariable {sensitive:boolean;value?:unknown}
export interface ScriptResult {language:WorkflowScript["language"];source_digest:string;runtime_version:string;runtime_sha256:string;trust_revision:number;logs:string;hidden:boolean}
export interface WorkflowTrace {script?:ScriptResult;task_id:string;run_id:string;workflow_id:string;version:number;digest:string;debug:boolean;state:string;started_ms:number;finished_ms:number|null;code:string|null;current:string|null;steps:WorkflowStepResult[];variables:Record<string,WorkflowVariable>;outputs:Record<string,WorkflowVariable>}
export interface WorkflowRunView {trace:WorkflowTrace|null;definition:WorkflowGraph;debug:boolean;state:string}
export interface WorkflowChoice {id:string;version:number;debug:boolean;revision:number;name:string;graph:WorkflowGraph}
export const workflowKinds:WorkflowAction["kind"][]=["navigate","click","type","wait","read","branch","repeat","for_each","assert","screenshot"];
export const emptyWorkflow=():WorkflowGraph=>({inputs:[],outputs:[],steps:[]});
export function workflowStep(kind:WorkflowAction["kind"],label:string):WorkflowStep {
  const base={id:crypto.randomUUID(),label};
  switch(kind){
    case "navigate":return {...base,kind,url:""};
    case "click":return {...base,kind,selector:"",timeout_ms:15000};
    case "type":return {...base,kind,selector:"",text:"",clear:true,submit:false,timeout_ms:15000};
    case "wait":return {...base,kind,milliseconds:1000};
    case "read":return {...base,kind,selector:"",variable:"result",sensitive:false,timeout_ms:15000};
    case "branch":return {...base,kind,variable:"",equals:"",yes:[],no:[]};
    case "repeat":return {...base,kind,count:2,steps:[]};
    case "for_each":return {...base,kind,variable:"",item:"item",steps:[]};
    case "assert":return {...base,kind,variable:"",equals:""};
    case "screenshot":return {...base,kind};
  }
}
export function workflowNodes(steps:WorkflowStep[]):WorkflowStep[] {
  return steps.flatMap(step=>[step,...(step.kind==="branch"?[...workflowNodes(step.yes),...workflowNodes(step.no)]:step.kind==="repeat"||step.kind==="for_each"?workflowNodes(step.steps):[])]);
}
export function editWorkflowSteps(steps:WorkflowStep[],id:string,edit:(step:WorkflowStep)=>WorkflowStep|null):WorkflowStep[] {
  return steps.flatMap(step=>{
    if(step.id===id){const result=edit(step);return result?[result]:[];}
    if(step.kind==="branch")return [{...step,yes:editWorkflowSteps(step.yes,id,edit),no:editWorkflowSteps(step.no,id,edit)}];
    if(step.kind==="repeat"||step.kind==="for_each")return [{...step,steps:editWorkflowSteps(step.steps,id,edit)}];
    return [step];
  });
}
export function moveWorkflowStep(steps:WorkflowStep[],id:string,delta:number):WorkflowStep[] {
  const index=steps.findIndex(step=>step.id===id);
  if(index>=0){const next=index+delta;if(next<0||next>=steps.length)return steps;const result=[...steps];const [step]=result.splice(index,1);result.splice(next,0,step);return result;}
  return steps.map(step=>step.kind==="branch"?{...step,yes:moveWorkflowStep(step.yes,id,delta),no:moveWorkflowStep(step.no,id,delta)}:
    step.kind==="repeat"||step.kind==="for_each"?{...step,steps:moveWorkflowStep(step.steps,id,delta)}:step);
}
export function reorderWorkflowStep(steps:WorkflowStep[],source:string,target:string):WorkflowStep[] {
  const from=steps.findIndex(s=>s.id===source),to=steps.findIndex(s=>s.id===target);
  if(from>=0&&to>=0)return moveWorkflowStep(steps,source,to-from);
  return steps.map(s=>s.kind==="branch"?{...s,yes:reorderWorkflowStep(s.yes,source,target),no:reorderWorkflowStep(s.no,source,target)}:
    s.kind==="repeat"||s.kind==="for_each"?{...s,steps:reorderWorkflowStep(s.steps,source,target)}:s);
}
export function renameWorkflowReferences(graph:WorkflowGraph,from:string,to:string):WorkflowGraph {
  if(!from||from===to)return graph;
  const text=(value:string)=>value.replaceAll(`{{${from}}}`,`{{${to}}}`);
  const walk=(steps:WorkflowStep[]):WorkflowStep[]=>steps.map(step=>{
    if(step.kind==="navigate")return {...step,url:text(step.url)};
    if(step.kind==="click"||step.kind==="type"||step.kind==="read")return {...step,selector:text(step.selector),...(step.kind==="type"?{text:text(step.text)}:{})};
    if(step.kind==="branch")return {...step,variable:step.variable===from?to:step.variable,yes:walk(step.yes),no:walk(step.no)};
    if(step.kind==="assert")return {...step,variable:step.variable===from?to:step.variable};
    if(step.kind==="repeat")return {...step,steps:walk(step.steps)};
    if(step.kind==="for_each")return {...step,variable:step.variable===from?to:step.variable,steps:step.item===from?step.steps:walk(step.steps)};
    return step;
  });
  return {...graph,steps:walk(graph.steps),outputs:graph.outputs.map(name=>name===from?to:name)};
}
export function workflowVariables(graph:WorkflowGraph,at:string|null=null):Array<{name:string;kind:WorkflowType;label:string}> {
  type Variable={name:string;kind:WorkflowType;label:string};
  type Scope={values:Map<string,Variable>;found:boolean};
  const walk=(steps:WorkflowStep[],incoming:Map<string,Variable>):Scope=>{
    let values=new Map(incoming);
    for(const step of steps){
      if(step.id===at)return {values,found:true};
      if(step.kind==="read"&&step.variable)values.set(step.variable,{name:step.variable,kind:step.sensitive?"secret":"text",label:step.label});
      if(step.kind==="branch"){
        const left=walk(step.yes,values);if(left.found)return left;const right=walk(step.no,values);if(right.found)return right;
        values=new Map([...left.values].filter(([key,v])=>right.values.get(key)?.kind===v.kind));
      }
      if(step.kind==="repeat"){const inner=walk(step.steps,values);if(inner.found)return inner;values=inner.values;}
      if(step.kind==="for_each"){
        const local=new Map(values);if(step.item)local.set(step.item,{name:step.item,kind:"text",label:step.label});
        const inner=walk(step.steps,local);if(inner.found)return inner;
      }
    }
    return {values,found:false};
  };
  return [...walk(graph.steps,new Map(graph.inputs.filter(i=>i.name).map(i=>[i.name,{name:i.name,kind:i.kind,label:i.label}]))).values.values()];
}
export function workflowBindings(graph:WorkflowGraph):Record<string,unknown>{
  return Object.fromEntries(graph.inputs.map(i=>[i.name,i.default??(i.kind==="list"?[]:i.kind==="boolean"?false:i.kind==="number"?0:i.kind==="secret"?null:"")]));
}
export function workflowBindingsValid(graph:WorkflowGraph,values:Record<string,unknown>):boolean{
  return graph.inputs.every(i=>{const v=values[i.name];
    if(i.required&&(v==null||v===""||Array.isArray(v)&&!v.length))return false;
    switch(i.kind){
      case "text":return typeof v==="string"&&v.length<=16384;
      case "number":return typeof v==="number"&&Number.isFinite(v);
      case "boolean":return typeof v==="boolean";
      case "list":return Array.isArray(v)&&v.length<=100&&v.every(x=>typeof x==="string"&&x.length<=2048);
      case "secret":return !i.required&&v==null||!!v&&typeof v==="object"&&"secret_id" in v&&typeof v.secret_id==="string"&&!!v.secret_id;
    }
  });
}
export function workflowTemplate(template:"visit"|"form"|"loop",label:(key:string)=>string):WorkflowGraph{
  const graph=emptyWorkflow(),input=(name:string,kind:WorkflowType):WorkflowInput=>({name,label:label("wf.input."+name),kind,required:true,default:null});
  if(template==="loop"){
    graph.inputs=[input("urls","list")];const each=workflowStep("for_each",label("wf.kind.for_each"));
    if(each.kind==="for_each"){each.variable="urls";const go=workflowStep("navigate",label("wf.kind.navigate"));if(go.kind==="navigate")go.url="{{item}}";each.steps=[go,workflowStep("wait",label("wf.kind.wait"))];}
    graph.steps=[each];return graph;
  }
  graph.inputs=[input("url","text")];const go=workflowStep("navigate",label("wf.kind.navigate"));if(go.kind==="navigate")go.url="{{url}}";graph.steps=[go];
  if(template==="form"){
    graph.inputs.push(input("text","text"));const fill=workflowStep("type",label("wf.kind.type"));if(fill.kind==="type"){fill.selector="#name";fill.text="{{text}}";}
    const click=workflowStep("click",label("wf.kind.click"));if(click.kind==="click")click.selector="button[type=submit]";graph.steps.push(fill,click);
  }
  const read=workflowStep("read",label("wf.kind.read"));if(read.kind==="read"){read.selector="h1";read.variable="title";}graph.steps.push(read);graph.outputs=["title"];return graph;
}

export function scriptWorkflow(language:WorkflowScript["language"]):WorkflowGraph {
 return {inputs:[{name:"url",label:"URL",kind:"text",required:true,default:null}],outputs:["result"],steps:[],script:{language,entrypoint:"main",timeout_ms:60000,use_credentials:false,
 source:language==="javascript"?`async function main(context) {
  await context.browser.navigate({url: context.inputs.url});
  const title = await context.browser.read({selector: "h1"});
  console.log("Completed");
  return {result: title};
}`:`def main(context):
    context["browser"].navigate({"url": context["inputs"]["url"]})
    title = context["browser"].read({"selector": "h1"})
    print("Completed")
    return {"result": title}
`}};
}
