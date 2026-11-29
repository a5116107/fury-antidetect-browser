// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api} from "../api";
import {useI18n} from "../i18n";
import {useProxyDialog} from "../proxyDialog";
import type {WorkflowSecret} from "../workflow";
import {useAsk} from "./Ask";

export function WorkflowCredentials({onClose,onSaved}:{onClose:()=>void;onSaved?:(items:WorkflowSecret[])=>void}){
 const {t,say}=useI18n();const {ask,dialog}=useAsk();
 const [items,setItems]=useState<WorkflowSecret[]>([]),[loading,setLoading]=useState(true),[busy,setBusy]=useState(false);
 const [id,setId]=useState(""),[name,setName]=useState(""),[value,setValue]=useState(""),[problem,setProblem]=useState<string|null>(null),[notice,setNotice]=useState<string|null>(null);
 const lock=useRef(false),active=useRef(true);
 const refresh=async()=>{const data=await api.workflows<{items:WorkflowSecret[]}>("secrets.list");if(active.current){setItems(data.items);onSaved?.(data.items);}};
 useEffect(()=>{active.current=true;void refresh().catch(e=>setProblem(say(e))).finally(()=>setLoading(false));return()=>{active.current=false;};},[]);
 const close=async()=>{
  if(lock.current)return;
  if((name||value)&&await ask({title:t("wf.leave"),detail:t("wf.credentialsHint"),confirmLabel:t("wf.discard"),danger:true})===null)return;
  setValue("");onClose();
 };
 const modal=useProxyDialog(()=>void close());
 const save=async()=>{
  if(lock.current||!name.trim()||!value)return;lock.current=true;setBusy(true);setProblem(null);setNotice(null);
  try{await api.workflows("secrets.save",{id,name:name.trim(),value});setValue("");setName("");setId("");await refresh();setNotice(t("wf.secretSaved"));}
  catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
 };
 return <>{dialog}<div className="scrim wfNestedScrim" onMouseDown={e=>{if(e.target===e.currentTarget)void close();}}><section className="modal wfCredentials" ref={modal} role="dialog" aria-modal="true" aria-labelledby="wf-credentials-title">
  <header className="modalHead"><h2 id="wf-credentials-title">{t("wf.credentials")}</h2></header>
  <div className="wfCredentialsBody"><p className="taskHint">{t("wf.credentialsHint")}</p>
   {loading?<p role="status">{t("wf.loading")}</p>:!items.length?<p>{t("wf.noSecrets")}</p>:<ul className="wfSecretList">{items.map(item=><li key={item.id}><strong>{item.name}</strong><span>{t("wf.masked")}</span><button disabled={busy} onClick={()=>{setId(item.id);setName(item.name);setValue("");setNotice(null);}}>{t("wf.replaceSecret")}</button><button className="ghost danger" disabled={busy} onClick={async()=>{
    if(lock.current||await ask({title:t("wf.deleteSecret"),detail:t("wf.deleteSecretHint"),confirmLabel:t("wf.deleteSecret"),danger:true})===null)return;
    lock.current=true;setBusy(true);setProblem(null);
    try{await api.workflows("secrets.delete",{id:item.id});await refresh();if(id===item.id){setId("");setName("");setValue("");}}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
   }}>{t("wf.deleteSecret")}</button></li>)}</ul>}
   <fieldset disabled={busy}><legend>{t(id?"wf.replaceSecret":"wf.newSecret")}</legend><label>{t("wf.secretName")}<input maxLength={120} value={name} onChange={e=>setName(e.target.value)}/></label><label>{t("wf.secretValue")}<input type="password" autoComplete="new-password" maxLength={16384} value={value} onChange={e=>setValue(e.target.value)}/></label>
    <button className="primary" disabled={busy||!name.trim()||!value} onClick={()=>void save()}>{t("wf.saveSecret")}</button>{id&&<button onClick={()=>{setId("");setName("");setValue("");}}>{t("wf.newSecret")}</button>}</fieldset>
   {problem&&<div className="taskNotice warning" role="alert">{problem}</div>}{notice&&<p className="wfSuccess" role="status">{notice}</p>}
  </div><footer className="modalFoot"><div className="spacer"/><button disabled={busy} onClick={()=>void close()}>{t("ui.done")}</button></footer>
 </section></div></>;
}
