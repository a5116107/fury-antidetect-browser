// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api,type Shell} from "../api";
import {useI18n,type Key} from "../i18n";
import {emptyWorkflow,scriptWorkflow,workflowNodes,workflowTemplate,type WorkflowChoice,type WorkflowDocument,type WorkflowImportPreview,type WorkflowRecovery,type WorkflowRecoverySummary,type WorkflowLibrary} from "../workflow";
import {TaskEditor} from "./TaskEditor";
import {WorkflowCredentials} from "./WorkflowCredentials";
import {WorkflowRecoveryList} from "./WorkflowRecoveries";
import {WorkflowEditor} from "./WorkflowEditor";
import {useAsk} from "./Ask";
import {useProxyDialog} from "../proxyDialog";

export function WorkflowStudio({shell,onTaskCreated}:{shell:Shell;onTaskCreated:(id:string,debug:boolean,note?:string)=>Promise<void>}){
 const {t,say}=useI18n();const {ask,dialog}=useAsk();
 const [items,setItems]=useState<WorkflowDocument[]>([]),[loading,setLoading]=useState(true),[problem,setProblem]=useState<string|null>(null),[retry,setRetry]=useState(0),[query,setQuery]=useState(""),[notice,setNotice]=useState<string|null>(null);
 const [recoveries,setRecoveries]=useState<WorkflowRecoverySummary[]>([]),[recovery,setRecovery]=useState<WorkflowRecovery|undefined>();
 const [editing,setEditing]=useState<WorkflowDocument|null>(null),[credentials,setCredentials]=useState(false),[task,setTask]=useState<{choice:WorkflowChoice;returnTo:WorkflowDocument|null}|null>(null),[busy,setBusy]=useState(false);const lock=useRef(false),studio=useRef<HTMLElement>(null);
 useEffect(()=>{let active=true;setLoading(true);setProblem(null);api.workflows<WorkflowLibrary>("list").then(result=>{if(active){setItems(result.items);setRecoveries(result.recoveries);}}).catch(e=>{if(active)setProblem(say(e));}).finally(()=>{if(active)setLoading(false);});return()=>{active=false;};},[retry]);
 const edit=(document:WorkflowDocument,recovery?:WorkflowRecovery)=>{setRecovery(recovery);setEditing(document);};
 const restoreLibraryFocus=()=>requestAnimationFrame(()=>{const active=document.activeElement;if(active===document.body||!active?.isConnected||active.matches(":disabled"))studio.current?.querySelector<HTMLElement>('input[type="search"]')?.focus();});
 const closeEditor=()=>{setEditing(null);setRecovery(undefined);restoreLibraryFocus();api.workflows<WorkflowLibrary>("list").then(result=>{setItems(result.items);setRecoveries(result.recoveries);restoreLibraryFocus();}).catch(e=>setProblem(say(e)));};
 const start=(template:"visit"|"form"|"loop"|"javascript"|"python"|null)=>edit({id:"",name:template?t(`wf.template.${template}` as Key):"",notes:"",revision:0,next_version:1,draft:template==="javascript"||template==="python"?scriptWorkflow(template):template?workflowTemplate(template,key=>t(key as Key)):emptyWorkflow(),versions:[]});
 const importFile=async()=>{
  if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);setNotice(null);
  try{const result=await api.workflowFile<WorkflowImportPreview|{cancelled:true}>("import");if("cancelled" in result)return;
   edit({id:"",name:result.name,notes:result.notes,revision:0,next_version:1,draft:result.graph,versions:[],source:result.source});
  }catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
 };
 const [exporting,setExporting]=useState<WorkflowDocument|null>(null),[exportFormat,setExportFormat]=useState("json");
 const exportFile=async()=>{
  if(lock.current||!exporting)return;lock.current=true;setBusy(true);setProblem(null);setNotice(null);
  try{
   const result=await api.workflowFile<{saved?:boolean;cancelled?:boolean}>("export",{id:exporting.id,revision:exporting.revision,format:exportFormat,confirmed:true});
   if(result.saved){setExporting(null);setNotice(t("wf.fileSaved"));}
  }catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
 };
 const reviewRecovery=async(summary:WorkflowRecoverySummary)=>{
  if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);
  try{
   const {recovery}=await api.workflows<{recovery:WorkflowRecovery}>("recovery.read",{id:summary.id,revision:summary.revision});
   const result=await api.workflows<WorkflowLibrary>("list");setItems(result.items);setRecoveries(result.recoveries);
   const current=result.items.find(d=>d.id===recovery.document_id&&d.revision===recovery.base_revision);
   edit(current??{id:"",revision:0,next_version:1,name:recovery.content.name,notes:recovery.content.notes,draft:recovery.content.graph,source:recovery.source,versions:[]},recovery);
  }catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
 };
 const discardRecovery=async(summary:WorkflowRecoverySummary)=>{
  if(lock.current||await ask({title:t("wf.recoveryDiscard"),detail:t("wf.recoveryDiscardHint"),confirmLabel:t("wf.recoveryDiscard"),danger:true})===null)return;
  lock.current=true;setBusy(true);setProblem(null);
  try{const result=await api.workflows<WorkflowLibrary>("recovery.discard",{id:summary.id,revision:summary.revision});setRecoveries(result.recoveries);}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
 };
 const visible=items.filter(item=>`${item.name} ${item.notes}`.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
 return <section ref={studio} className="wfStudio" aria-labelledby="wf-studio-title">{dialog}
  <div className="taskPageHead"><div><h2 id="wf-studio-title">{t("wf.heading")}</h2><p>{t("wf.intro")}</p></div><div className="wfToolbarActions"><button disabled={busy} onClick={()=>void importFile()}>{t("wf.fileImport")}</button><button disabled={busy} onClick={()=>setCredentials(true)}>{t("wf.credentials")}</button><button className="primary" disabled={busy} onClick={()=>start(null)}>{t("wf.create")}</button></div></div>
  {notice&&<p className="taskNotice" role="status">{notice}</p>}
  {problem&&!exporting&&<div className="taskNotice warning" role="alert"><span>{problem}</span><button onClick={()=>setRetry(n=>n+1)}>{t("app.retry")}</button></div>}
  {!!recoveries.length&&<section className="taskNotice" aria-labelledby="wf-recovery-title"><div><h3 id="wf-recovery-title">{t("wf.recoveryHeading",{n:recoveries.length})}</h3><p className="taskHint">{t("wf.recoveryListHint")}</p><WorkflowRecoveryList items={recoveries} busy={busy} onReview={item=>void reviewRecovery(item)} onDiscard={item=>void discardRecovery(item)}/></div></section>}
  <div className="wfTemplates">{(["visit","form","loop","javascript","python"] as const).map(template=><button key={template} disabled={busy} onClick={()=>start(template)}><span>{t(`wf.template.${template}` as Key)}</span><small>{t("wf.create")}</small></button>)}</div><p className="taskHint">{t("wf.templateHint")}</p>
  <div className="taskToolbar"><input type="search" aria-label={t("wf.search")} placeholder={t("wf.search")} value={query} onChange={e=>setQuery(e.target.value)}/><span className="taskCount">{visible.length} / {items.length}</span></div>
  {loading?<p className="taskEmpty" role="status">{t("wf.loading")}</p>:!visible.length?<div className="taskEmpty"><h3>{t(items.length?"wf.filteredEmpty":"wf.emptyLibrary")}</h3><p>{t("wf.emptyHint")}</p><button onClick={()=>start(null)}>{t("wf.blank")}</button></div>:<div className="wfLibrary"><table className="taskTable"><thead><tr><th>{t("wf.name")}</th><th>{t("wf.content")}</th><th>{t("wf.chooseVersion")}</th><th>{t("task.action")}</th></tr></thead><tbody>{visible.map(doc=><tr key={doc.id}>
   <td><button className="taskName" onClick={()=>edit(doc)}>{doc.name}</button>{doc.notes&&<small>{doc.notes}</small>}</td><td>{doc.draft.script?doc.draft.script.language==="python"?"Python":"JavaScript":workflowNodes(doc.draft.steps).length}</td><td>{doc.versions.length?t("wf.versionLabel",{n:doc.versions.at(-1)!.number}):<span className="taskHint">{t("wf.noVersion")}</span>}</td>
   <td><div className="wfRowActions"><button disabled={!doc.versions.length||busy} onClick={()=>{const v=doc.versions.at(-1)!;if(v.graph.script&&v.digest!==doc.script_trust?.digest){edit(doc);return;}setTask({choice:{id:doc.id,version:v.number,graph:v.graph,name:doc.name,revision:doc.revision,debug:false},returnTo:null});}}>{t(doc.versions.at(-1)?.graph.script&&doc.versions.at(-1)?.digest!==doc.script_trust?.digest?"script.trust":"wf.run")}</button><button disabled={busy} onClick={()=>edit(doc)}>{t("wf.edit")}</button><button disabled={busy} onClick={()=>{setExporting(doc);setExportFormat("json");}}>{t("wf.fileExport")}</button><button className="ghost danger" disabled={busy} onClick={async()=>{
    if(lock.current||await ask({title:t("wf.delete"),detail:t("wf.deleteHint"),confirmLabel:t("wf.delete"),danger:true})===null)return;
    lock.current=true;setBusy(true);setProblem(null);setNotice(null);
    try{const result=await api.workflows<{items:WorkflowDocument[]}>("delete",{id:doc.id,revision:doc.revision});setItems(result.items);setRetry(n=>n+1);}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
   }}>{t("wf.delete")}</button></div></td>
  </tr>)}</tbody></table></div>}
  {exporting&&<WorkflowExport problem={problem} document={exporting} format={exportFormat} setFormat={setExportFormat} busy={busy} onClose={()=>{if(!lock.current)setExporting(null);}} onSave={()=>void exportFile()}/>}
  {editing&&<WorkflowEditor key={recovery?.id||editing.id||"new"} initial={editing} recovery={recovery} onClose={closeEditor} onSaved={setItems} onTrial={choice=>{setTask({choice,returnTo:items.find(i=>i.id===choice.id)??editing});setEditing(null);}}/>}
  {credentials&&<WorkflowCredentials onClose={()=>setCredentials(false)}/>}
  {task&&<TaskEditor shell={shell} workflow={task.choice} onClose={()=>{if(task.returnTo){const doc=items.find(i=>i.id===task.choice.id);edit(doc??task.returnTo);}setTask(null);}} onCreated={async(id,note)=>{await onTaskCreated(id,task.choice.debug,note);setTask(null);}}/>}
 </section>;
}

function WorkflowExport({problem,document,format,setFormat,busy,onClose,onSave}:{problem:string|null;document:WorkflowDocument;format:string;setFormat:(value:string)=>void;busy:boolean;onClose:()=>void;onSave:()=>void}){
 const {t}=useI18n(),modal=useProxyDialog(onClose);
 return <div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)onClose();}}><section className="modal" ref={modal} role="dialog" aria-modal="true" aria-labelledby="wf-export-title"><header className="modalHead"><h2 id="wf-export-title">{t("wf.fileExport")}</h2></header><div className="modalBody"><h3>{document.name}</h3><p className="taskHint">{t("wf.fileExportHint")}</p><label>{t("wf.fileFormat")}<select disabled={busy} value={format} onChange={e=>setFormat(e.target.value)}><option value="json">Fury JSON · {t("wf.fileFull")}</option>{document.draft.script&&<option value={document.draft.script.language}>{document.draft.script.language==="python"?"Python (.py)":"JavaScript (.js)"} · {t("wf.fileCodeOnly")}</option>}</select></label></div>{problem&&<p className="taskNotice warning" role="alert">{problem}</p>}<footer className="modalFoot"><button disabled={busy} onClick={onClose}>{t("ui.cancel")}</button><button className="primary" disabled={busy} onClick={onSave}>{t("wf.fileSave")}</button></footer></section></div>;
}
