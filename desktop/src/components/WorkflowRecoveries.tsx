// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useState} from "react";
import {api} from "../api";
import {useI18n,type Key} from "../i18n";
import {useProxyDialog} from "../proxyDialog";
import type {WorkflowLibrary,WorkflowRecoverySummary} from "../workflow";
import {useAsk} from "./Ask";

export function WorkflowRecoveryList({items,busy,onReview,onDiscard}:{items:WorkflowRecoverySummary[];busy:boolean;onReview?:(item:WorkflowRecoverySummary)=>void;onDiscard:(item:WorkflowRecoverySummary)=>void}){
 const {t}=useI18n();
 return <ul className="wfRecoveryList">{items.map(item=><li key={item.id}><div><strong>{item.name.trim()||t("wf.recoveryUntitled")}</strong> · <time dateTime={new Date(item.updated_ms).toISOString()}>{new Date(item.updated_ms).toLocaleString()}</time><p className="taskHint">{t(`wf.recoveryState.${item.state}` as Key)}</p></div><div className="wfRowActions">{onReview&&<button disabled={busy} onClick={()=>onReview(item)}>{t("wf.recoveryOpen")}</button>}<button className="ghost danger" disabled={busy} onClick={()=>onDiscard(item)}>{t("wf.recoveryDiscard")}</button></div></li>)}</ul>;
}

/** Quota recovery stays inside the editor: no need to close or lose current input. */
export function WorkflowRecoveryManager({excludeId,onClose}:{excludeId?:string;onClose:()=>void}){
 const {t,say}=useI18n(),{ask,dialog}=useAsk();
 const [items,setItems]=useState<WorkflowRecoverySummary[]>([]),[busy,setBusy]=useState(true),[error,setError]=useState<string|null>(null),[retry,setRetry]=useState(0);
 const modal=useProxyDialog(()=>{if(!busy)onClose();});
 useEffect(()=>{let active=true;setBusy(true);setError(null);api.workflows<WorkflowLibrary>("list").then(r=>{if(active)setItems(r.recoveries);}).catch(e=>{if(active)setError(say(e));}).finally(()=>{if(active)setBusy(false);});return()=>{active=false;};},[retry]);
 const discard=async(item:WorkflowRecoverySummary)=>{
  if(busy||await ask({title:t("wf.recoveryDiscard"),detail:t("wf.recoveryDiscardHint"),confirmLabel:t("wf.recoveryDiscard"),danger:true})===null)return;
  setBusy(true);setError(null);
  try{const result=await api.workflows<WorkflowLibrary>("recovery.discard",{id:item.id,revision:item.revision});setItems(result.recoveries);}catch(e){setError(say(e));}finally{setBusy(false);}
 };
 useEffect(()=>{if(!busy&&!modal.current?.contains(document.activeElement))modal.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus();},[busy,items]);
 const available=items.filter(i=>i.id!==excludeId);
 return <><div className="scrim askScrim"><section className="modal" ref={modal} role="dialog" aria-modal="true" aria-labelledby="wf-recovery-manager-title"><header className="modalHead"><h2 id="wf-recovery-manager-title">{t("wf.recoveryManage")}</h2></header><div className="modalBody"><p className="taskHint">{t("wf.recoveryManageHint")}</p>{busy&&<p role="status">{t("wf.loading")}</p>}<WorkflowRecoveryList items={available} busy={busy} onDiscard={item=>void discard(item)}/><p>{t("wf.recoveryRemaining",{n:items.length})}</p>{error&&<p role="alert">{error}</p>}</div><footer className="modalFoot"><button disabled={busy} onClick={()=>setRetry(n=>n+1)}>{t("app.retry")}</button><button className="primary" disabled={busy} onClick={onClose}>{t("ui.done")}</button></footer></section></div>{dialog}</>;
}
