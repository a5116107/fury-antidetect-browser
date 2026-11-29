// SPDX-License-Identifier: AGPL-3.0-or-later
import {useState} from "react";
import {useI18n,type Key} from "../i18n";
import {workflowKinds,workflowVariables,type WorkflowAction,type WorkflowGraph,type WorkflowIssue,type WorkflowStep} from "../workflow";

export function WorkflowAddStep({onAdd,disabled,label}:{onAdd:(kind:WorkflowAction["kind"])=>void;disabled:boolean;label?:string}){
 const {t}=useI18n();const [kind,setKind]=useState<WorkflowAction["kind"]>("navigate");
 return <div className="wfAddStep"><select aria-label={label||t("wf.add")} value={kind} disabled={disabled} onChange={e=>setKind(e.target.value as typeof kind)}>{workflowKinds.map(k=><option key={k} value={k}>{t(`wf.kind.${k}` as Key)}</option>)}</select><button disabled={disabled} onClick={()=>onAdd(kind)}>{label||t("wf.add")}</button></div>;
}
interface ListProps {steps:WorkflowStep[];selected:string|null;issues:WorkflowIssue[];disabled:boolean;depth?:number;canAdd:boolean;
 onSelect:(id:string)=>void;onMove:(id:string,delta:number)=>void;onDrop:(source:string,target:string)=>void;onRemove:(id:string)=>void;
 onAdd:(kind:WorkflowAction["kind"],parent?:string,slot?:"yes"|"no"|"steps")=>void}
export function WorkflowStepList(props:ListProps){
 const {steps,selected,issues,disabled,depth=1,canAdd,onSelect,onMove,onDrop,onRemove,onAdd}=props;const {t}=useI18n();
 return <ol className="wfStepList">{steps.map((step,index)=>{
  const issue=issues.find(i=>i.node===step.id);
  const summary=step.kind==="navigate"?step.url:"selector" in step?step.selector:step.kind==="wait"?`${step.milliseconds} ms`:step.kind==="branch"||step.kind==="assert"||step.kind==="for_each"?step.variable:step.kind==="repeat"?`${step.count} ×`:"";
  const nested=(children:WorkflowStep[],slot:"yes"|"no"|"steps")=><div className={`wfBranch ${slot}`}><h4>{t(step.kind==="branch"?`wf.branch.${slot}` as Key:"wf.steps")}</h4><WorkflowStepList {...props} steps={children} depth={depth+1}/><WorkflowAddStep label={t("wf.addHere")} disabled={disabled||!canAdd||depth>=8} onAdd={kind=>onAdd(kind,step.id,slot)}/></div>;
  return <li key={step.id} className={`wfStep${selected===step.id?" selected":""}${issue?" invalid":""}`} data-step-id={step.id} onDragOver={e=>{if(!disabled)e.preventDefault();}} onDrop={e=>{e.preventDefault();e.stopPropagation();const source=e.dataTransfer.getData("application/x-fury-workflow-step");if(source&&!disabled)onDrop(source,step.id);}}>
   <div className="wfStepHead"><button className="wfDrag" draggable={!disabled} disabled={disabled} aria-label={t("wf.drag")} title={t("wf.drag")} onDragStart={e=>{e.dataTransfer.effectAllowed="move";e.dataTransfer.setData("application/x-fury-workflow-step",step.id);}}>⋮⋮</button>
    <button className="wfStepSelect" aria-pressed={selected===step.id} disabled={disabled} onClick={()=>onSelect(step.id)} onKeyDown={e=>{if(e.altKey&&(e.key==="ArrowUp"||e.key==="ArrowDown")){e.preventDefault();onMove(step.id,e.key==="ArrowUp"?-1:1);}}}><span className="wfOrdinal">{index+1}</span><span><strong>{step.label||t(`wf.kind.${step.kind}` as Key)}</strong><small>{t(`wf.kind.${step.kind}` as Key)}{summary&&` · ${summary}`}</small></span></button>
    <div className="wfStepActions"><button disabled={disabled||index===0} aria-label={t("wf.moveUp")} title={t("wf.moveUp")} onClick={()=>onMove(step.id,-1)}>↑</button><button disabled={disabled||index===steps.length-1} aria-label={t("wf.moveDown")} title={t("wf.moveDown")} onClick={()=>onMove(step.id,1)}>↓</button><button className="ghost danger" disabled={disabled} aria-label={t("wf.removeStep")} title={t("wf.removeStep")} onClick={()=>onRemove(step.id)}>×</button></div>
   </div>{issue&&<p className="wfInlineError" role="alert">{t(issue.code as Key)}</p>}
   {step.kind==="branch"&&<div className="wfBranches">{nested(step.yes,"yes")}{nested(step.no,"no")}</div>}
   {(step.kind==="repeat"||step.kind==="for_each")&&nested(step.steps,"steps")}
  </li>;
 })}</ol>;
}
export function WorkflowStepInspector({step,graph,onChange,disabled}:{step:WorkflowStep;graph:WorkflowGraph;onChange:(value:WorkflowStep)=>void;disabled:boolean}){
 const {t}=useI18n();const variables=workflowVariables(graph,step.id);
 const patch=(values:Record<string,unknown>)=>onChange({...step,...values} as WorkflowStep);
 const tokens=(field:"url"|"selector"|"text")=><div className="wfVariableTokens" aria-label={t("wf.insertVariable")}>{variables.filter(v=>field==="text"?v.kind!=="list":v.kind!=="secret"&&v.kind!=="list").map(v=><button key={v.name} title={`${v.label} · ${t(`wf.type.${v.kind}` as Key)}`} onClick={()=>patch({[field]:String(field in step?step[field as keyof WorkflowStep]??"":"")+`{{${v.name}}}`})}>{`{{${v.name}}}`}</button>)}</div>;
 const variableSelect=(kind?:"list")=><select value={"variable" in step?step.variable:""} onChange={e=>{
  const v=variables.find(v=>v.name===e.target.value);patch({variable:e.target.value,...("equals" in step?{equals:v?.kind==="number"?0:v?.kind==="boolean"?false:v?.kind==="list"?[]:""}:{})});
 }}><option value="">{t("wf.compareVariable")}</option>{variables.filter(v=>kind?v.kind==="list":v.kind!=="secret").map(v=><option key={v.name} value={v.name}>{v.label||v.name} · {v.name}</option>)}</select>;
 const expected=()=>{if(!("equals" in step))return null;const type=variables.find(v=>v.name===step.variable)?.kind;return <label>{t("wf.equalsLabel")}{type==="boolean"?<select value={String(step.equals)} onChange={e=>patch({equals:e.target.value==="true"})}><option value="false">{t("task.no")}</option><option value="true">{t("task.yes")}</option></select>:
  type==="list"?<textarea rows={3} value={Array.isArray(step.equals)?step.equals.join("\n"):""} onChange={e=>patch({equals:e.target.value.split(/\r?\n/).filter(v=>v.trim())})}/>:
  <input type={type==="number"?"number":"text"} value={typeof step.equals==="string"||typeof step.equals==="number"?step.equals:""} onChange={e=>patch({equals:type==="number"&&e.target.value!==""?Number(e.target.value):e.target.value})}/>}</label>;};
 return <fieldset className="wfInspectorFields" disabled={disabled}>
  <label>{t("wf.stepName")}<input value={step.label} maxLength={160} onChange={e=>patch({label:e.target.value})}/></label>
  <p className="taskHint">{t(`wf.kind.${step.kind}` as Key)}</p>
  {step.kind==="navigate"&&<><label>{t("wf.urlLabel")}<input value={step.url} placeholder="https://example.com" maxLength={2048} spellCheck={false} onChange={e=>patch({url:e.target.value})}/></label>{tokens("url")}</>}
  {"selector" in step&&<><label>{t("wf.selectorLabel")}<input value={step.selector} placeholder="#name" maxLength={512} spellCheck={false} onChange={e=>patch({selector:e.target.value})}/></label>{tokens("selector")}</>}
  {step.kind==="type"&&<><label>{t("wf.textLabel")}<textarea value={step.text} rows={4} maxLength={16384} onChange={e=>patch({text:e.target.value})}/></label>{tokens("text")}<label className="taskConsent"><input type="checkbox" checked={step.clear} onChange={e=>patch({clear:e.target.checked})}/><span>{t("wf.clear")}</span></label><label className="taskConsent"><input type="checkbox" checked={step.submit} onChange={e=>patch({submit:e.target.checked})}/><span>{t("wf.submit")}</span></label></>}
  {"timeout_ms" in step&&<label>{t("wf.timeoutLabel")}<input type="number" min={.1} max={60} step={.1} value={step.timeout_ms/1000} onChange={e=>patch({timeout_ms:Math.round(Number(e.target.value)*1000)})}/></label>}
  {step.kind==="read"&&<><label>{t("wf.variableLabel")}<input value={step.variable} maxLength={64} spellCheck={false} onChange={e=>patch({variable:e.target.value})}/></label><small className="taskHint">{t("wf.nameHint")}</small><label className="taskConsent"><input type="checkbox" checked={step.sensitive} onChange={e=>patch({sensitive:e.target.checked})}/><span>{t("wf.sensitive")}</span></label></>}
  {step.kind==="wait"&&<label>{t("wf.waitLabel")}<input type="number" min={0} max={60000} value={step.milliseconds} onChange={e=>patch({milliseconds:Number(e.target.value)})}/></label>}
  {(step.kind==="branch"||step.kind==="assert")&&<><label>{t("wf.compareVariable")}{variableSelect()}</label>{expected()}</>}
  {step.kind==="repeat"&&<label>{t("wf.repeatLabel")}<input type="number" min={1} max={100} value={step.count} onChange={e=>patch({count:Number(e.target.value)})}/></label>}
  {step.kind==="for_each"&&<><label>{t("wf.listLabel")}{variableSelect("list")}</label><label>{t("wf.itemLabel")}<input value={step.item} maxLength={64} onChange={e=>patch({item:e.target.value})}/></label><small className="taskHint">{t("wf.nameHint")}</small></>}
  {step.kind==="screenshot"&&<p className="taskNotice">{t("wf.screenshotHint")}</p>}
  <p className="taskHint">{t("wf.variablesHint")}</p>
 </fieldset>;
}
