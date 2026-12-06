// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api,type Shell} from "../api";
import {useI18n,type Key} from "../i18n";
import {emptyWorkflow,scriptWorkflow,workflowNodes,workflowTemplate,type WorkflowChoice,type WorkflowDocument} from "../workflow";
import {TaskEditor} from "./TaskEditor";
import {WorkflowCredentials} from "./WorkflowCredentials";
import {WorkflowEditor} from "./WorkflowEditor";
import {useAsk} from "./Ask";

export function WorkflowStudio({shell,onTaskCreated}:{shell:Shell;onTaskCreated:(id:string,debug:boolean,note?:string)=>Promise<void>}){
 const {t,say}=useI18n();const {ask,dialog}=useAsk();
 const [items,setItems]=useState<WorkflowDocument[]>([]),[loading,setLoading]=useState(true),[problem,setProblem]=useState<string|null>(null),[retry,setRetry]=useState(0),[query,setQuery]=useState("");
 const [editing,setEditing]=useState<WorkflowDocument|null>(null),[credentials,setCredentials]=useState(false),[task,setTask]=useState<{choice:WorkflowChoice;returnTo:WorkflowDocument|null}|null>(null),[busy,setBusy]=useState(false);const lock=useRef(false);
 useEffect(()=>{let active=true;setLoading(true);setProblem(null);api.workflows<{items:WorkflowDocument[]}>("list").then(result=>{if(active)setItems(result.items);}).catch(e=>{if(active)setProblem(say(e));}).finally(()=>{if(active)setLoading(false);});return()=>{active=false;};},[retry]);
 const start=(template:"visit"|"form"|"loop"|"javascript"|"python"|null)=>setEditing({id:"",name:template?t(`wf.template.${template}` as Key):"",notes:"",revision:0,next_version:1,draft:template==="javascript"||template==="python"?scriptWorkflow(template):template?workflowTemplate(template,key=>t(key as Key)):emptyWorkflow(),versions:[]});
 const visible=items.filter(item=>`${item.name} ${item.notes}`.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()));
 return <section className="wfStudio" aria-labelledby="wf-studio-title">{dialog}
  <div className="taskPageHead"><div><h2 id="wf-studio-title">{t("wf.heading")}</h2><p>{t("wf.intro")}</p></div><div className="wfToolbarActions"><button onClick={()=>setCredentials(true)}>{t("wf.credentials")}</button><button className="primary" onClick={()=>start(null)}>{t("wf.create")}</button></div></div>
  {problem&&<div className="taskNotice warning" role="alert"><span>{problem}</span><button onClick={()=>setRetry(n=>n+1)}>{t("app.retry")}</button></div>}
  <div className="wfTemplates">{(["visit","form","loop","javascript","python"] as const).map(template=><button key={template} onClick={()=>start(template)}><span>{t(`wf.template.${template}` as Key)}</span><small>{t("wf.create")}</small></button>)}</div><p className="taskHint">{t("wf.templateHint")}</p>
  <div className="taskToolbar"><input type="search" aria-label={t("wf.search")} placeholder={t("wf.search")} value={query} onChange={e=>setQuery(e.target.value)}/><span className="taskCount">{visible.length} / {items.length}</span></div>
  {loading?<p className="taskEmpty" role="status">{t("wf.loading")}</p>:!visible.length?<div className="taskEmpty"><h3>{t(items.length?"wf.filteredEmpty":"wf.emptyLibrary")}</h3><p>{t("wf.emptyHint")}</p><button onClick={()=>start(null)}>{t("wf.blank")}</button></div>:<div className="wfLibrary"><table className="taskTable"><thead><tr><th>{t("wf.name")}</th><th>{t("wf.content")}</th><th>{t("wf.chooseVersion")}</th><th>{t("task.action")}</th></tr></thead><tbody>{visible.map(doc=><tr key={doc.id}>
   <td><button className="taskName" onClick={()=>setEditing(doc)}>{doc.name}</button>{doc.notes&&<small>{doc.notes}</small>}</td><td>{doc.draft.script?doc.draft.script.language==="python"?"Python":"JavaScript":workflowNodes(doc.draft.steps).length}</td><td>{doc.versions.length?t("wf.versionLabel",{n:doc.versions.at(-1)!.number}):<span className="taskHint">{t("wf.noVersion")}</span>}</td>
   <td><div className="wfRowActions"><button disabled={!doc.versions.length||busy} onClick={()=>{const v=doc.versions.at(-1)!;if(v.graph.script&&v.digest!==doc.script_trust?.digest){setEditing(doc);return;}setTask({choice:{id:doc.id,version:v.number,graph:v.graph,name:doc.name,revision:doc.revision,debug:false},returnTo:null});}}>{t(doc.versions.at(-1)?.graph.script&&doc.versions.at(-1)?.digest!==doc.script_trust?.digest?"script.trust":"wf.run")}</button><button disabled={busy} onClick={()=>setEditing(doc)}>{t("wf.edit")}</button><button className="ghost danger" disabled={busy} onClick={async()=>{
    if(lock.current||await ask({title:t("wf.delete"),detail:t("wf.deleteHint"),confirmLabel:t("wf.delete"),danger:true})===null)return;
    lock.current=true;setBusy(true);setProblem(null);
    try{const result=await api.workflows<{items:WorkflowDocument[]}>("delete",{id:doc.id,revision:doc.revision});setItems(result.items);}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
   }}>{t("wf.delete")}</button></div></td>
  </tr>)}</tbody></table></div>}
  {editing&&<WorkflowEditor key={editing.id||"new"} initial={editing} onClose={()=>setEditing(null)} onSaved={setItems} onTrial={choice=>{setTask({choice,returnTo:items.find(i=>i.id===choice.id)??editing});setEditing(null);}}/>}
  {credentials&&<WorkflowCredentials onClose={()=>setCredentials(false)}/>}
  {task&&<TaskEditor shell={shell} workflow={task.choice} onClose={()=>{if(task.returnTo){const doc=items.find(i=>i.id===task.choice.id);setEditing(doc??task.returnTo);}setTask(null);}} onCreated={async(id,note)=>{await onTaskCreated(id,task.choice.debug,note);setTask(null);}}/>}
 </section>;
}
