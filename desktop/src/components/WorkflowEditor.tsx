// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api} from "../api";
import {useI18n,type Key} from "../i18n";
import {useProxyDialog} from "../proxyDialog";
import {editWorkflowSteps,moveWorkflowStep,reorderWorkflowStep,renameWorkflowReferences,workflowNodes,workflowStep,type WorkflowAction,type WorkflowChoice,type WorkflowDocument,type WorkflowGraph,type WorkflowIssue,type ScriptRuntime,type WorkflowEdit,type WorkflowRecovery} from "../workflow";
import {WorkflowRecoveryWriter} from "../workflowRecovery";
import {WorkflowRecoveryManager} from "./WorkflowRecoveries";
import {WorkflowIO} from "./WorkflowFields";
import {WorkflowAddStep,WorkflowStepInspector,WorkflowStepList} from "./WorkflowSteps";
import {useAsk} from "./Ask";
import {ModelWorkspace} from "./ModelWorkspace";
import type {ModelRepair} from "../model";

type Draft=WorkflowEdit;
export function WorkflowEditor({initial,recovery,onClose,onSaved,onTrial}:{initial:WorkflowDocument;recovery?:WorkflowRecovery;onClose:()=>void;onSaved:(items:WorkflowDocument[])=>void;onTrial:(choice:WorkflowChoice)=>void}){
 const {t,say}=useI18n();const {ask,dialog}=useAsk();
 const [document,setDocument]=useState(initial),[history,setHistory]=useState<{past:Draft[];present:Draft;future:Draft[]}>({past:[],present:recovery?{...structuredClone(recovery.content),reset_trust:true}:{name:initial.name,notes:initial.notes,graph:structuredClone(initial.draft),reset_trust:false},future:[]});
 const [saved,setSaved]=useState(JSON.stringify({name:initial.name,notes:initial.notes,graph:initial.draft,reset_trust:false})),[selected,setSelected]=useState<string|null>(null),[tab,setTab]=useState<"step"|"io">("io");
 const [issues,setIssues]=useState<WorkflowIssue[]>([]),[busy,setBusy]=useState(false),[leaving,setLeaving]=useState(false),[problem,setProblem]=useState<string|null>(null),[notice,setNotice]=useState<string|null>(null);
 const lock=useRef(false),leaveFocus=useRef<HTMLElement|null>(null);const draft=history.present,graph=draft.graph,script=graph.script,hasContent=!!script?.source.trim()||graph.steps.length>0,nodes=workflowNodes(graph.steps),current=nodes.find(n=>n.id===selected);
 const [retention,setRetention]=useState<{state:"idle"|"waiting"|"saving"|"retained"|"error";time?:number;error?:string}>({state:recovery?"retained":"idle",time:recovery?.updated_ms});
 const [managing,setManaging]=useState(false);
 const [modelLoaded,setModelLoaded]=useState(false);
 const [layout,setLayout]=useState<"wide"|"compact"|"narrow">("wide");
 const [writer]=useState(()=>new WorkflowRecoveryWriter(api.workflows,initial,recovery));
 const closing=useRef(false),alive=useRef(true),autoFailed=useRef(false);const copyOnly=!!recovery?.document_id&&!initial.id&&!document.id;
 const dirty=document.id?JSON.stringify(draft)!==saved:!!(draft.name||draft.notes||nodes.length||graph.inputs.length||graph.outputs.length||!!script||draft.reset_trust);
 const latest=useRef({draft,dirty});latest.current={draft,dirty};
 const checkpoint=async(force=false)=>{
  const current=latest.current;if(closing.current||lock.current||autoFailed.current&&!force)return;
  autoFailed.current=false;setRetention(old=>({...old,state:current.dirty?"saving":"idle",error:undefined}));
  try{if(!current.dirty){await writer.discard();return;}
   const item=await writer.checkpoint(current.draft);if(alive.current)setRetention({state:JSON.stringify(latest.current.draft)===JSON.stringify(current.draft)?"retained":"waiting",time:item.updated_ms});
  }catch(e){autoFailed.current=true;if(alive.current)setRetention(old=>({...old,state:"error",error:say(e)}));}
 };
 useEffect(()=>{alive.current=true;const interval=window.setInterval(()=>{if(latest.current.dirty)void checkpoint();},2000);return()=>{alive.current=false;window.clearInterval(interval);};},[]);
 useEffect(()=>{if(busy)return;autoFailed.current=false;if(dirty)setRetention(old=>({...old,state:"waiting",error:undefined}));
  const timer=window.setTimeout(()=>void checkpoint(),600);return()=>window.clearTimeout(timer);
 },[draft,dirty,busy]);
 const acceptDocument=(next:WorkflowDocument)=>{writer.setDocument(next);setDocument(next);};
 const discardAndClose=async()=>{closing.current=true;try{await writer.discard();onClose();}finally{closing.current=false;}};
 const change=(next:Draft)=>{setHistory(old=>({past:[...old.past,old.present].slice(-50),present:next,future:[]}));setIssues([]);setNotice(null);};
 const changeGraph=(value:WorkflowGraph)=>change({...draft,graph:value});
 const keepEditing=()=>{setLeaving(false);requestAnimationFrame(()=>{if(leaveFocus.current?.isConnected)leaveFocus.current.focus();else modal.current?.querySelector<HTMLElement>('input:not(:disabled),button:not(:disabled)')?.focus();});};
 const close=()=>{if(lock.current)return;if(leaving){keepEditing();return;}if(dirty){leaveFocus.current=window.document.activeElement as HTMLElement|null;setLeaving(true);return;}void perform(discardAndClose);};
 const modal=useProxyDialog(close);
 useEffect(()=>{
  const element=modal.current;if(!element)return;
  // GTK WebKit can compare zoomed container-query widths against unzoomed
  // thresholds. clientWidth keeps the existing breakpoints in actual CSS px.
  const measure=()=>setLayout(element.clientWidth<=980?"narrow":element.clientWidth<=1100?"compact":"wide");
  const observer=new ResizeObserver(measure);observer.observe(element);measure();
  return()=>observer.disconnect();
 },[modal]);
 const select=(id:string)=>{setSelected(id);setTab("step");requestAnimationFrame(()=>modal.current?.querySelector<HTMLElement>(".wfInspector")?.scrollIntoView({block:"nearest"}));};
 const perform=async(fn:()=>Promise<unknown>)=>{
  if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);setNotice(null);
  try{await fn();}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);restoreEditorFocus();}
 };
 const saveDraft=async(asCopy=false)=>{
  if(document.id&&!latest.current.dirty&&!asCopy){await writer.discard();return document;}
  const result=await writer.commit(latest.current.draft,asCopy||copyOnly),next=result.document;
  const accepted={name:next.name,notes:next.notes,graph:next.draft,reset_trust:false};
  latest.current={draft:accepted,dirty:false};acceptDocument(next);setHistory(old=>({...old,present:accepted}));setSaved(JSON.stringify(accepted));onSaved(result.items);setRetention({state:"idle"});setNotice(t("wf.saved"));return next;
 };
 const validate=async()=>{
  const result=await api.workflows<{valid:boolean;issues:WorkflowIssue[]}>("validate",{graph});setIssues(result.issues);
  if(!result.valid){const issue=result.issues[0];setProblem(t((issue?.code??"wf.request") as Key));if(issue?.node)select(issue.node);else setTab("io");return false;}
  setNotice(t("wf.valid"));return true;
 };
 const trust=()=>perform(async()=>{
  if(!await validate())return;const doc=await saveDraft();
  const inspected=await api.workflows<{digest:string;source_digest:string;runtime:ScriptRuntime}>("script.inspect",{id:doc.id,revision:doc.revision,version:0});
  if(await ask({title:t("script.trust"),detail:t("script.trustHint")+"\n\n"+inspected.runtime.version+"\n"+inspected.runtime.path+"\nSHA256: "+inspected.runtime.sha256+"\n"+t("script.sourceDigest")+": "+inspected.source_digest,confirmLabel:t("script.confirmTrust"),danger:true})===null)return;
  const result=await api.workflows<{items:WorkflowDocument[]}>("script.trust",{id:doc.id,revision:doc.revision,version:0,...inspected,confirmed:true});
  acceptDocument(result.items.find(f=>f.id===doc.id)!);onSaved(result.items);setNotice(t("script.trusted"));
 });
 const publish=()=>perform(async()=>{
  if(!await validate())return;const doc=await saveDraft();
  const result=await api.workflows<{version:number;items:WorkflowDocument[]}>("publish",{id:doc.id,revision:doc.revision});
  const next=result.items.find(f=>f.id===doc.id)!;acceptDocument(next);onSaved(result.items);setNotice(t("wf.published",{n:result.version}));
 });
 const applyModelRepair:ModelRepair["onApply"]=async(original,source,language)=>{
  if(lock.current||latest.current.draft.graph.script?.source!==original||latest.current.draft.graph.script.language!==language)throw {code:"model.repairStale"};
  lock.current=true;setBusy(true);setProblem(null);
  try{
   const current=latest.current.draft;
   const graph={...current.graph,script:{...current.graph.script!,source}};
   const checked=await api.workflows<{valid:boolean;issues:WorkflowIssue[]}>("validate",{graph});
   if(!checked.valid)throw {code:checked.issues[0]?.code??"wf.request"};
   const saved=await saveDraft();
   const result=await api.workflows<{items:WorkflowDocument[]}>("publish",{id:saved.id,revision:saved.revision});
   const retained=result.items.find(item=>item.id===saved.id);if(!retained)throw {code:"wf.storage"};
   acceptDocument(retained);onSaved(result.items);
   const candidate={...current,graph,reset_trust:true};
   const checkpoint=await writer.checkpoint(candidate);
   change(candidate);setRetention({state:"retained",time:checkpoint.updated_ms});setNotice(t("model.repairApplied"));
  }catch(error){setProblem(say(error));throw error;}finally{lock.current=false;setBusy(false);restoreEditorFocus();}
 };
 const add=(kind:WorkflowAction["kind"],parent?:string,slot?:"yes"|"no"|"steps")=>{
  if(nodes.length>=100)return;const step=workflowStep(kind,t(`wf.kind.${kind}` as Key));
  if(step.kind==="read"){let n=1;while(graph.inputs.some(i=>i.name===(n===1?"result":`result${n}`))||nodes.some(i=>i.kind==="read"&&i.variable===(n===1?"result":`result${n}`)))n++;step.variable=n===1?"result":`result${n}`;}
  const steps=parent?editWorkflowSteps(graph.steps,parent,node=>node.kind==="branch"&&slot&&slot!=="steps"?{...node,[slot]:[...node[slot],step]}:
    (node.kind==="repeat"||node.kind==="for_each")?{...node,steps:[...node.steps,step]}:node):[...graph.steps,step];
  changeGraph({...graph,steps});select(step.id);
 };
 const remove=async(id:string)=>{
  const node=nodes.find(n=>n.id===id);if(!node)return;
  if((node.kind==="branch"&&(node.yes.length||node.no.length)||(node.kind==="repeat"||node.kind==="for_each")&&node.steps.length)&&await ask({title:t("wf.removeStep"),detail:t("wf.removeStepHint"),confirmLabel:t("wf.removeStep"),danger:true})===null)return;
  changeGraph({...graph,steps:editWorkflowSteps(graph.steps,id,()=>null)});if(id===selected){setSelected(null);setTab("io");}
 };
 const move=(id:string,delta:number)=>{changeGraph({...graph,steps:moveWorkflowStep(graph.steps,id,delta)});requestAnimationFrame(()=>modal.current?.querySelector<HTMLElement>(`[data-step-id="${CSS.escape(id)}"] .wfStepSelect`)?.focus());};
 const restoreEditorFocus=()=>requestAnimationFrame(()=>{
  const active=window.document.activeElement;
  if(!modal.current?.contains(active)||active?.matches(":disabled"))modal.current?.querySelector<HTMLElement>(script?".wfScriptSource":".wfHistoryButtons button:not(:disabled),input:not(:disabled)")?.focus();
 });
 const undo=()=>{setHistory(old=>!old.past.length?old:{past:old.past.slice(0,-1),present:old.past.at(-1)!,future:[old.present,...old.future].slice(0,50)});restoreEditorFocus();};
 const redo=()=>{setHistory(old=>!old.future.length?old:{past:[...old.past,old.present].slice(-50),present:old.future[0],future:old.future.slice(1)});restoreEditorFocus();};
 return <>{dialog}{managing&&<WorkflowRecoveryManager excludeId={writer.recoveryId} onClose={()=>{setManaging(false);void checkpoint(true);}}/>}<div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)close();}}><section className={`modal wfEditor${script?" wfScriptEditor":""}`} data-layout={layout} ref={modal} role="dialog" aria-modal="true" aria-labelledby="wf-editor-title" onKeyDown={e=>{
  const target=e.target as HTMLElement;if(!(target instanceof HTMLInputElement)&&!(target instanceof HTMLTextAreaElement)&&(e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==="z"){e.preventDefault();if(!busy)e.shiftKey?redo():undo();}
 }}>
  <header className="modalHead wfEditorHead"><div><h2 id="wf-editor-title">{t(!document.id&&document.source?"wf.filePreview":"wf.edit")}</h2><p className="taskHint" role="status">{t(dirty?"wf.unsaved":"wf.saved")} · {document.versions.length?t("wf.versionLabel",{n:document.versions.at(-1)!.number}):t("wf.noVersion")}</p></div><div className="wfHistoryButtons"><button disabled={busy||!history.past.length} onClick={undo}>{t("wf.undo")}</button><button disabled={busy||!history.future.length} onClick={redo}>{t("wf.redo")}</button></div></header>
  <div className="wfEditorMeta"><label>{t("wf.name")}<input value={draft.name} maxLength={120} disabled={busy} onChange={e=>change({...draft,name:e.target.value})}/></label><label>{t("wf.notes")}<input value={draft.notes} maxLength={2000} disabled={busy} onChange={e=>change({...draft,notes:e.target.value})}/></label></div>
  {dirty&&<div className="wfSourceNotice" role={retention.state==="error"?"alert":"status"}><span>{t(copyOnly?"wf.recoveryCopyOnly":draft.reset_trust?"wf.recoveryReview":"wf.recoveryHint")}</span><br/><span>{retention.state==="error"?retention.error:retention.state==="retained"?t("wf.recoveryRetained",{time:new Date(retention.time!).toLocaleTimeString()}):t(retention.state==="saving"?"wf.recoverySaving":"wf.recoveryWaiting")}</span>{retention.state==="error"&&<><button disabled={busy} onClick={()=>void checkpoint(true)}>{t("app.retry")}</button><button disabled={busy} onClick={()=>setManaging(true)}>{t("wf.recoveryManage")}</button></>}</div>}
  {document.source&&<p className="wfSourceNotice">{t("wf.fileSource",{name:document.source.name})} · SHA256 {document.source.sha256}</p>}
  {script&&<div className="wfScriptTrust"><div><strong>{t(!dirty&&document.script_trust?"script.trusted":"script.untrusted")}</strong><p className="taskHint">{t("script.localNotice")}</p></div><div className="wfRowActions"><button disabled={busy||!document.id&&!!document.source} onClick={()=>void trust()}>{t("script.trust")}</button>{document.script_trust&&<button disabled={busy||dirty} onClick={()=>void perform(async()=>{const result=await api.workflows<{items:WorkflowDocument[]}>("script.revoke",{id:document.id,revision:document.revision});acceptDocument(result.items.find(f=>f.id===document.id)!);onSaved(result.items);})}>{t("script.revoke")}</button>}</div></div>}
  <div className="wfEditorColumns"><section className="wfCanvas" aria-label={t(script?"script.source":"wf.steps")}>{script?<div className="wfScriptFields"><label>{t("script.language")}<select disabled={busy} value={script.language} onChange={e=>changeGraph({...graph,script:{...script,language:e.target.value as typeof script.language}})}><option value="javascript">JavaScript · Node.js</option><option value="python">Python 3</option></select></label><label>{t("script.source")}<textarea className="wfScriptSource" disabled={busy} value={script.source} maxLength={49152} rows={18} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={e=>changeGraph({...graph,script:{...script,source:e.target.value}})}/></label><p className="taskHint">{t("script.entryHint")}</p><label>{t("script.timeout")}<input type="number" min={1} max={1800} value={script.timeout_ms/1000} disabled={busy} onChange={e=>changeGraph({...graph,script:{...script,timeout_ms:Number(e.target.value)*1000}})}/></label><label className="taskConsent"><input type="checkbox" disabled={busy} checked={script.use_credentials} onChange={e=>changeGraph({...graph,script:{...script,use_credentials:e.target.checked}})}/><span>{t("script.useCredentials")}</span></label></div>:<><div className="wfSectionHead"><h3>{t("wf.steps")}</h3><span>{t("wf.nodeCount",{n:nodes.length})}</span></div><p className="taskHint">{t("wf.orderHint")}</p>
   {!nodes.length&&<div className="wfEmptySteps"><h4>{t("wf.noSteps")}</h4><p>{t("wf.noStepsHint")}</p></div>}
   <WorkflowStepList steps={graph.steps} selected={selected} issues={issues} disabled={busy} canAdd={nodes.length<100} onSelect={select} onMove={move} onDrop={(source,target)=>changeGraph({...graph,steps:reorderWorkflowStep(graph.steps,source,target)})} onRemove={id=>void remove(id)} onAdd={add}/>
   <WorkflowAddStep disabled={busy||nodes.length>=100} onAdd={kind=>add(kind)}/></>}
  </section><aside className="wfInspector">{script?<div className="wfSectionHead"><h3>{t("wf.io")}</h3></div>:<div className="wfInspectorTabs" role="tablist" aria-label={t("wf.nodeSettings")}><button role="tab" aria-selected={tab==="io"} onClick={()=>setTab("io")}>{t("wf.io")}</button><button role="tab" aria-selected={tab==="step"} disabled={!current} onClick={()=>setTab("step")}>{t("wf.nodeSettings")}</button></div>}
   {script||tab==="io"?<WorkflowIO graph={graph} onChange={changeGraph} disabled={busy}/>:current?<WorkflowStepInspector step={current} graph={graph} disabled={busy} onChange={step=>{
    let next={...graph,steps:editWorkflowSteps(graph.steps,step.id,()=>step)};
    if(current.kind==="read"&&step.kind==="read")next=renameWorkflowReferences(next,current.variable,step.variable);
    if(current.kind==="for_each"&&step.kind==="for_each"&&current.item!==step.item){const renamed=renameWorkflowReferences({...graph,steps:step.steps,outputs:[]},current.item,step.item);next={...next,steps:editWorkflowSteps(next.steps,step.id,n=>n.kind==="for_each"?{...n,steps:renamed.steps}:n)};}
    changeGraph(next);
   }}/>:<p className="taskHint">{t("wf.selectStep")}</p>}
   {script&&<details className="wfModelPanel" onToggle={event=>{if(event.currentTarget.open)setModelLoaded(true);}}><summary>{t("model.repair")}</summary>
    {modelLoaded&&<aside aria-label={t("model.repair")}><ModelWorkspace repair={{language:script.language,source:script.source,disabled:busy||!draft.name.trim()||!document.id&&!!document.source,onApply:applyModelRepair}}/></aside>}
   </details>}
  </aside></div>
  {document.versions.length>0&&<details className="wfVersionHistory"><summary>{t("wf.versions")}</summary><ul>{[...document.versions].reverse().map(version=><li key={version.number}><div><strong>{t("wf.versionLabel",{n:version.number})}</strong><small>{new Date(version.created_ms).toLocaleString()}</small></div><button disabled={busy} onClick={()=>void perform(async()=>{
   if(dirty)await writer.checkpoint(draft);
   if(await ask({title:t("wf.restoreVersion"),detail:t("wf.restoreVersionHint",{n:version.number}),confirmLabel:t("wf.restoreVersion")})===null)return;
   change({...draft,graph:structuredClone(version.graph),reset_trust:true});
  })}>{t("wf.restoreVersion")}</button><button className="ghost danger" disabled={busy||dirty} onClick={()=>void perform(async()=>{
   if(await ask({title:t("wf.removeVersion"),detail:t("wf.removeVersionHint"),confirmLabel:t("wf.removeVersion"),danger:true})===null)return;
   const result=await api.workflows<{items:WorkflowDocument[]}>("version.delete",{id:document.id,revision:document.revision,version:version.number});acceptDocument(result.items.find(f=>f.id===document.id)!);onSaved(result.items);
  })}>{t("wf.removeVersion")}</button></li>)}</ul></details>}
  {(problem||notice)&&<div className={`wfEditorFeedback ${problem?"warning":""}`} role={problem?"alert":"status"}>{problem||notice}{problem&&<button disabled={busy} onClick={()=>setProblem(null)}>{t("ui.close")}</button>}</div>}
  {leaving&&<div className="wfLeaveNotice" role="alert"><strong>{t("wf.leave")}</strong><div><button disabled={busy} onClick={()=>void perform(async()=>{await saveDraft();onClose();})}>{t("wf.saveClose")}</button><button className="danger" disabled={busy} onClick={()=>void perform(discardAndClose)}>{t("wf.discard")}</button><button autoFocus onClick={keepEditing}>{t("wf.keepEditing")}</button></div></div>}
  <footer className="modalFoot wfEditorFoot"><button disabled={busy} onClick={close}>{t("ui.close")}</button><button disabled={busy||!hasContent} onClick={()=>void perform(validate)}>{t("wf.validate")}</button><div className="spacer"/><button disabled={busy||!hasContent||!draft.name.trim()||!!script&&(dirty||!document.script_trust)} onClick={()=>void perform(async()=>{
   if(!await validate())return;const doc=await saveDraft();onTrial({id:doc.id,version:0,debug:true,revision:doc.revision,name:doc.name,graph:doc.draft});
  })}>{t("wf.debug")}</button>{(document.id||copyOnly)&&<button disabled={busy||!draft.name.trim()} onClick={()=>void perform(async()=>{
   if(await ask({title:t("wf.saveCopy"),detail:t("wf.saveCopyHint"),confirmLabel:t("wf.saveCopy")})!==null)await saveDraft(true);
  })}>{t("wf.saveCopy")}</button>}<button disabled={busy||!draft.name.trim()||!!document.id&&!dirty} onClick={()=>void perform(saveDraft)}>{t(!document.id&&document.source?"wf.fileAccept":"wf.save")}</button><button className="primary" disabled={busy||!draft.name.trim()||!hasContent||!document.id&&!!document.source} onClick={()=>void publish()}>{t("wf.publish")}</button></footer>
 </section></div></>;
}
