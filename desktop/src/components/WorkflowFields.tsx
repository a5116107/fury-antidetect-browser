// SPDX-License-Identifier: AGPL-3.0-or-later
import { useI18n,type Key } from "../i18n";
import { renameWorkflowReferences,workflowVariables,type WorkflowGraph,type WorkflowInput,type WorkflowSecret,type WorkflowType } from "../workflow";

export function WorkflowBindings({graph,value,onChange,secrets,disabled=false}:{graph:WorkflowGraph;value:Record<string,unknown>;onChange:(v:Record<string,unknown>)=>void;secrets:WorkflowSecret[];disabled?:boolean}){
 const {t}=useI18n();
 return <section className="wfBindings"><h3>{t("wf.bindings")}</h3>{!graph.inputs.length&&<p className="taskHint">{t("wf.noInputs")}</p>}
  {graph.inputs.map((input,index)=>{const current=value[input.name];const update=(next:unknown)=>onChange({...value,[input.name]:next});const label=input.label||input.name;
   return <label key={index} htmlFor={`wf-binding-${index}`}><span>{label}{input.required&&<span aria-hidden="true"> *</span>}</span>
    {input.kind==="secret"?<select id={`wf-binding-${index}`} disabled={disabled} value={current&&typeof current==="object"&&"secret_id" in current?String(current.secret_id):""} onChange={e=>update(e.target.value?{secret_id:e.target.value}:null)}><option value="">{t(input.required?"wf.chooseSecret":"wf.optionalSecret")}</option>{secrets.map(s=><option value={s.id} key={s.id}>{s.name}</option>)}</select>:
     input.kind==="boolean"?<select id={`wf-binding-${index}`} disabled={disabled} value={String(current??false)} onChange={e=>update(e.target.value==="true")}><option value="false">{t("task.no")}</option><option value="true">{t("task.yes")}</option></select>:
     input.kind==="list"?<><textarea id={`wf-binding-${index}`} disabled={disabled} rows={3} value={Array.isArray(current)?current.join("\n"):""} onChange={e=>update(e.target.value.split(/\r?\n/).filter(v=>v.trim()))}/><small>{t("wf.listHint")}</small></>:
     <input id={`wf-binding-${index}`} disabled={disabled} type={input.kind==="number"?"number":"text"} maxLength={16384} value={typeof current==="number"||typeof current==="string"?current:""} onChange={e=>update(input.kind==="number"&&e.target.value!==""?Number(e.target.value):e.target.value)}/>}
   </label>;
  })}
 </section>;
}
export function WorkflowIO({graph,onChange,disabled=false}:{graph:WorkflowGraph;onChange:(g:WorkflowGraph)=>void;disabled?:boolean}){
 const {t}=useI18n();const tr=(key:string)=>t(key as Key);
 const update=(index:number,change:Partial<WorkflowInput>)=>{
  const next={...graph,inputs:graph.inputs.map((v,i)=>i===index?{...v,...change}:v)};
  onChange(change.name!=null?renameWorkflowReferences(next,graph.inputs[index].name,change.name):next);
 };
 const variables=workflowVariables(graph);
 return <div className="wfIO"><div className="wfSectionHead"><h3>{t("wf.inputs")}</h3><button disabled={disabled||graph.inputs.length>=30} onClick={()=>{
  let n=graph.inputs.length+1;while(graph.inputs.some(i=>i.name===`input${n}`))n++;
  onChange({...graph,inputs:[...graph.inputs,{name:`input${n}`,label:`${t("wf.inputLabel")} ${n}`,kind:"text",required:true,default:null}]});
 }}>{t("wf.addInput")}</button></div>
 {graph.inputs.map((input,index)=><fieldset className="wfInputCard" key={index} disabled={disabled}><legend>{input.label||input.name||`${index+1}`}</legend>
  <div className="wfFieldGrid"><label>{t("wf.inputName")}<input value={input.name} maxLength={64} spellCheck={false} onChange={e=>update(index,{name:e.target.value})}/></label>
  <label>{t("wf.inputLabel")}<input value={input.label} maxLength={120} onChange={e=>update(index,{label:e.target.value})}/></label></div>
  <small className="taskHint">{t("wf.nameHint")}</small>
  <label>{t("wf.inputType")}<select value={input.kind} onChange={e=>update(index,{kind:e.target.value as WorkflowType,default:null})}>{["text","number","boolean","list","secret"].map(kind=><option value={kind} key={kind}>{tr(`wf.type.${kind}`)}</option>)}</select></label>
  <label className="taskConsent"><input type="checkbox" checked={input.required} onChange={e=>update(index,{required:e.target.checked})}/><span>{t("wf.required")}</span></label>
  {input.kind!=="secret"&&<label>{t("wf.default")}{input.kind==="boolean"?<select value={String(input.default??false)} onChange={e=>update(index,{default:e.target.value==="true"})}><option value="false">{t("task.no")}</option><option value="true">{t("task.yes")}</option></select>:
   input.kind==="list"?<textarea rows={3} value={Array.isArray(input.default)?input.default.join("\n"):""} onChange={e=>update(index,{default:e.target.value.split(/\r?\n/).filter(v=>v.trim())})}/>:
   <input type={input.kind==="number"?"number":"text"} value={typeof input.default==="string"||typeof input.default==="number"?input.default:""} onChange={e=>update(index,{default:input.kind==="number"?e.target.value===""?null:Number(e.target.value):e.target.value})}/>}</label>}
  <button className="ghost danger" onClick={()=>onChange({...graph,inputs:graph.inputs.filter((_,i)=>i!==index),outputs:graph.outputs.filter(name=>name!==input.name)})}>{t("wf.removeInput")}</button>
 </fieldset>)}
 <section className="wfOutputs"><h3>{t("wf.outputs")}</h3><p className="taskHint">{t("wf.outputsHint")}</p>
 {graph.script?<label>{t("script.outputNames")}<input aria-label={t("script.outputNames")} disabled={disabled} value={graph.outputs.join(", ")} onChange={e=>onChange({...graph,outputs:e.target.value.trim()?e.target.value.split(",").map(s=>s.trim()):[]})}/><small>{t("script.outputHint")}</small></label>:variables.map(variable=><label className="taskConsent" key={variable.name}><input type="checkbox" disabled={disabled} checked={graph.outputs.includes(variable.name)} onChange={e=>onChange({...graph,outputs:e.target.checked?[...graph.outputs,variable.name]:graph.outputs.filter(v=>v!==variable.name)})}/><span>{variable.name}<small>{variable.label} · {tr(`wf.type.${variable.kind}`)}</small></span></label>)}
 {!graph.script&&!variables.length&&<p className="taskHint">{t("wf.noOutputs")}</p>}</section>
 </div>;
}
