// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api} from "../api";
import {useI18n,type Key} from "../i18n";
import {useProxyDialog} from "../proxyDialog";
import {workflowNodes,type WorkflowRunView,type WorkflowVariable} from "../workflow";
import {useAsk} from "./Ask";

export function WorkflowRun({taskId,runId,taskRunning,canControl,onRefresh,onClose}:{taskId:string;runId:string;taskRunning:boolean;canControl:boolean;onRefresh:()=>Promise<void>;onClose:()=>void}){
 const {t,say}=useI18n();const {ask,dialog}=useAsk();const [data,setData]=useState<WorkflowRunView|null>(null),[problem,setProblem]=useState<string|null>(null),[busy,setBusy]=useState(false),[notice,setNotice]=useState<string|null>(null),[selected,setSelected]=useState<number|null>(null),[image,setImage]=useState<{sequence:number;url:string}|null>(null),[tick,setTick]=useState(0);
 const lock=useRef(false),active=useRef(true),imageRequest=useRef(0);const modal=useProxyDialog(onClose);
 const trace=data?.trace,nodes=data?workflowNodes(data.definition.steps):[],current=nodes.find(n=>n.id===trace?.current);
 useEffect(()=>{active.current=true;let ended=false;const load=async()=>{
  if(ended)return;try{const next=await api.workflowRuntime<WorkflowRunView>("trace",taskId,runId);if(!ended){setData(next);setProblem(null);}}catch(e){if(!ended){setData(null);setImage(null);imageRequest.current++;setProblem(say(e));}}
 };void load();const timer=window.setInterval(()=>void load(),750);return()=>{ended=true;active.current=false;imageRequest.current++;window.clearInterval(timer);};},[taskId,runId,tick]);
 const perform=async(fn:()=>Promise<unknown>)=>{if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);setNotice(null);try{await fn();setTick(n=>n+1);await onRefresh();}catch(e){if(active.current)setProblem(say(e));}finally{lock.current=false;if(active.current)setBusy(false);}};
 const control=(action:"step"|"resume"|"pause")=>perform(async()=>{await api.workflowRuntime("control",taskId,runId,{action});if(action==="pause")setNotice(t("wf.pauseRequested"));});
 const values=(items:Record<string,WorkflowVariable>)=><dl className="wfVariableValues">{Object.entries(items).map(([key,item])=><div key={key}><dt>{key}</dt><dd>{item.sensitive?<span className="wfMasked">{t("wf.masked")}</span>:typeof item.value==="string"?item.value:JSON.stringify(item.value)}</dd></div>)}</dl>;
 const finished=!taskRunning&&trace?.state!=="running"&&trace?.state!=="paused";
 const chosen=trace?.steps.find(s=>s.sequence===selected);
 return <>{dialog}<div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)onClose();}}><section className="modal wfRun" ref={modal} role="dialog" aria-modal="true" aria-labelledby="wf-run-title">
  <header className="modalHead wfRunHead"><div><h2 id="wf-run-title">{t("wf.runTitle")}</h2><p className="taskHint">{trace?.version?t("wf.runVersion",{n:trace.version}):data?.debug?t("wf.draftRun"):""}</p></div>{trace&&<span className={`taskBadge ${trace.state}`}>{t(`wf.state.${trace.state}` as Key)}</span>}</header>
  {trace?.debug&&taskRunning&&canControl&&<div className="wfDebugBar"><span>{trace.script?t("script.debugHint"):current?.label||current&&t(`wf.kind.${current.kind}` as Key)||t("wf.pendingTrace")}</span>{!trace.script&&<button disabled={busy||trace.state!=="paused"} onClick={()=>void control("step")}>{t("wf.step")}</button>}{(!trace.script||trace.state==="paused")&&<button className="primary" disabled={busy||trace.state!=="paused"} onClick={()=>void control("resume")}>{t("wf.continue")}</button>}{!trace.script&&<button disabled={busy||trace.state!=="running"} onClick={()=>void control("pause")}>{t("wf.pause")}</button>}<button className="danger" disabled={busy} onClick={()=>void perform(()=>api.farmAction("cancel",taskId))}>{t("task.cancel")}</button></div>}
  <div className="wfRunBody">{problem&&<div className="taskNotice warning" role="alert"><span>{problem}</span><button disabled={busy} onClick={()=>setTick(n=>n+1)}>{t("app.retry")}</button></div>}{notice&&<p className="taskNotice" role="status">{notice}</p>}
   {!data?<p role="status">{t("wf.loading")}</p>:!trace?<p role="status">{t(taskRunning?"wf.pendingTrace":"wf.noTrace")}</p>:<>
    <p className="wfRunSummary">{t("wf.completedSteps",{n:trace.steps.filter(s=>s.state==="done").length})}{trace.code&&<span className="taskRunError">{t(trace.code as Key)}</span>}</p>
    <div className="wfRunColumns"><section><ol className="wfRunSteps">{trace.steps.map(row=><li key={row.sequence} className={row.state}><button aria-pressed={selected===row.sequence} onClick={()=>{setSelected(row.sequence);imageRequest.current++;setImage(null);}}><span className="wfOrdinal">{row.sequence}</span><span><strong>{row.label||t(`wf.kind.${row.kind}` as Key)}</strong><small>{t(`wf.kind.${row.kind}` as Key)}{row.finished_ms?` · ${((row.finished_ms-row.started_ms)/1000).toFixed(2)} s`:""}{row.detail?` · ${t(`wf.branch.${row.detail}` as Key)}`:""}</small></span><span className={`taskBadge ${row.state}`}>{t(`wf.state.${row.state}` as Key)}</span></button></li>)}</ol>
     {!trace.steps.length&&<p className="taskHint">{current?.label||t("wf.pendingTrace")}</p>}
    </section><aside><h3>{t("wf.variables")}</h3>{Object.keys(trace.variables).length?values(trace.variables):<p className="taskHint">{t("wf.noVariables")}</p>}
     {trace.script&&<section className="wfScriptLog"><h3>{t("script.log")}</h3><p className="taskHint">{trace.script.runtime_version} · {t("script.trustRevision",{n:trace.script.trust_revision})}</p>{trace.script.hidden?<p>{t("script.hidden")}</p>:<pre>{trace.script.logs||t("script.noLogs")}</pre>}</section>}
     {!!Object.keys(trace.outputs).length&&<><h3>{t("wf.outputs")}</h3>{values(trace.outputs)}</>}
     {chosen&&<div className="wfSelectedResult"><h3>{chosen.label||t(`wf.kind.${chosen.kind}` as Key)}</h3>{chosen.path&&<p className="taskHint">{chosen.path.split('/').filter(Boolean).map(p=>p.split(':').at(-1)).join(' / ')}</p>}{chosen.code&&<p className="taskRunError">{t(chosen.code as Key)}</p>}
      {chosen.image&&<><p className="taskHint">{t("wf.screenshotHint")}</p><button disabled={busy} onClick={()=>void perform(async()=>{
       if(image?.sequence===chosen.sequence){imageRequest.current++;setImage(null);return;}
       const request=++imageRequest.current,result=await api.workflowRuntime<{mime:string;data:string}>("image",taskId,runId,{sequence:chosen.sequence});
       if(result.mime!=="image/jpeg"||result.data.length>2*1024*1024)throw new Error(t("wf.imageLimit"));
       if(active.current&&request===imageRequest.current)setImage({sequence:chosen.sequence,url:`data:image/jpeg;base64,${result.data}`});
      })}>{t(image?.sequence===chosen.sequence?"wf.hidePreview":"wf.preview")}</button>{image?.sequence===chosen.sequence&&<img className="wfScreenshot" src={image.url} alt={chosen.label||t("wf.kind.screenshot")}/>}</>}
     </div>}
    </aside></div>
   </>}
   <p className="taskHint">{t("wf.runHint")}</p>
  </div><footer className="modalFoot"><button disabled={busy||!finished||!canControl||!trace} onClick={()=>void perform(async()=>{
    if(await ask({title:t("wf.clearRecord"),detail:t("wf.clearRecordHint"),confirmLabel:t("wf.clearRecord"),danger:true})===null)return;
    await api.workflowRuntime("clear",taskId,runId);setData(old=>old?{...old,trace:null}:old);setImage(null);
   })}>{t("wf.clearRecord")}</button><div className="spacer"/><button onClick={onClose}>{t("ui.close")}</button></footer>
 </section></div></>;
}
