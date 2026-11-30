// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api, type FarmSpec, type Profile, type Shell, type CloudDevice } from "../api";
import { useI18n } from "../i18n";
import { useProxyDialog } from "../proxyDialog";
import { useAsk } from "./Ask";
import { setStage } from "../status";
import {workflowBindings,workflowBindingsValid,type WorkflowChoice,type WorkflowDocument,type WorkflowSecret} from "../workflow";
import {WorkflowBindings} from "./WorkflowFields";
import {WorkflowCredentials} from "./WorkflowCredentials";

export function TaskEditor({shell,onClose,onCreated,initialProfiles=[],workflow}:{shell:Shell;onClose:()=>void;onCreated:(id:string,note?:string)=>Promise<void>;initialProfiles?:Profile[];workflow?:WorkflowChoice}) {
  const {t,say}=useI18n();const {ask,dialog}=useAsk();
  const [name,setName]=useState(workflow?t(workflow.debug?"wf.debugName":"wf.runName",{name:workflow.name}):initialProfiles.length?t("task.defaultName",{n:initialProfiles.length}):"");const [action,setAction]=useState<NonNullable<FarmSpec["action"]>>(workflow?"workflow":"warm");
  const deviceAction=action==="device_start"||action==="device_stop";
  const [devices,setDevices]=useState<CloudDevice[]>([]);
  const [scope,setScope]=useState<"local"|"team">(initialProfiles[0]?.origin==="local"||!initialProfiles.length?"local":"team");const [available,setAvailable]=useState<Profile[]>([]);const [selected,setSelected]=useState(new Set<string>());
  const [loading,setLoading]=useState(true);const [problem,setProblem]=useState<string|null>(null);const [profilesRetry,setProfilesRetry]=useState(0);
  const [urls,setUrls]=useState([...new Set(initialProfiles.flatMap(p=>p.start_urls??[]))].join("\n"));const [schedule,setSchedule]=useState("now");const [time,setTime]=useState("");
  const [dwellHi,setDwellHi]=useState(25);const [follow,setFollow]=useState(true);const [sitesLo,setSitesLo]=useState(5);const [sitesHi,setSitesHi]=useState(12);const [stage,setStageOn]=useState(true);
  const [days,setDays]=useState(7);const [from,setFrom]=useState(10);const [to,setTo]=useState(22);const [dwell,setDwell]=useState(8);const [capacity,setCapacity]=useState(workflow?.debug?1:2);const [closeAfter,setCloseAfter]=useState(true);const [ack,setAck]=useState(false);
  const [flowId,setFlowId]=useState(workflow?.id??""),[version,setVersion]=useState(workflow?.version??0),[flows,setFlows]=useState<WorkflowDocument[]>([]),[secrets,setSecrets]=useState<WorkflowSecret[]>([]),[flowLoading,setFlowLoading]=useState(false),[credentials,setCredentials]=useState(false);
  const [bindings,setBindings]=useState<Record<string,unknown>>(workflow?workflowBindings(workflow.graph):{});
  const chosen=flows.find(f=>f.id===flowId),graph=workflow?.debug?workflow.graph:chosen?.versions.find(v=>v.number===version)?.graph;
  useEffect(()=>{if(action!=="workflow"){setFlowLoading(false);return;}let active=true;setFlowLoading(true);Promise.all([api.workflows<{items:WorkflowDocument[]}>("list"),api.workflows<{items:WorkflowSecret[]}>("secrets.list")]).then(([docs,secret])=>{if(!active)return;setFlows(docs.items);setSecrets(secret.items);if(!flowId){const first=docs.items.find(f=>f.versions.length);if(first){setFlowId(first.id);setVersion(first.versions.at(-1)!.number);}}}).catch(e=>{if(active)setProblem(say(e));}).finally(()=>{if(active)setFlowLoading(false);});return()=>{active=false;};},[action,profilesRetry]);
  useEffect(()=>{if(graph)setBindings(workflowBindings(graph));},[flowId,version,JSON.stringify(graph)]);
  const [busy,setBusy]=useState(false);const lock=useRef(false);
  const submitted=useRef<{signature:string;spec:FarmSpec;targets:Parameters<typeof api.farmCreate>[1]}|null>(null);
  const dirty=!!(name||urls||selected.size||ack||schedule!=="now"||action!=="warm"||scope!=="local"||time||days!==7||from!==10||to!==22||dwell!==8||capacity!==2||!closeAfter||dwellHi!==25||!follow||sitesLo!==5||sitesHi!==12||!stage);
  const close=async()=>{if(lock.current)return;if(dirty&&await ask({title:t("task.unsaved"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return;onClose();};
  const modal=useProxyDialog(()=>void close(),!credentials);
  useEffect(()=>{let active=true;setLoading(true);setSelected(new Set());setProblem(null);
    const load=deviceAction?api.devices().then(rows=>{if(active)setDevices(rows.items);}):api.profiles(undefined,scope).then(rows=>{if(active){const visible=rows.filter(p=>p.origin===scope);setAvailable(visible);setSelected(new Set(initialProfiles.filter(p=>visible.some(v=>v.id===p.id)).map(p=>p.id)));}});
    load.catch(e=>{if(active)setProblem(say(e));}).finally(()=>{if(active)setLoading(false);});return()=>{active=false;};},[scope,profilesRetry,deviceAction]);
  const choices=deviceAction?devices.map(d=>({id:d.id,name:d.name,origin:"local" as const,resource:"device" as const,timezone:null,allowed:true})):available.map(p=>({id:p.id,name:p.name,origin:p.origin,resource:"profile" as const,timezone:p.timezone??p.proxy?.last_timezone??null,allowed:p.origin==="local"||p.permissions.includes("launch")&&p.permissions.includes("export_cookies")}));
  const list=urls.split(/\r?\n/).map(x=>x.trim()).filter(Boolean);const at=new Date(time).getTime();
  const valid=!!name.trim()&&selected.size>0&&selected.size<=(workflow?.debug?1:100)&&ack&&(deviceAction||action==="health"||action==="workflow"&&!!graph&&workflowBindingsValid(graph,bindings)||action==="warm"&&list.length>0&&list.length<=100)&&Number.isInteger(capacity)&&capacity>=1&&capacity<=6&&(action!=="warm"||Number.isInteger(dwell)&&dwell>=1&&dwell<=900&&Number.isInteger(dwellHi)&&dwellHi>=dwell&&dwellHi<=900)&&(schedule!=="time"||Number.isFinite(at)&&at>Date.now())&&(schedule!=="daily"||days>=1&&days<=90&&from>=0&&from<to&&to<=24&&(action!=="warm"||sitesLo>=1&&sitesHi>=sitesLo&&sitesHi<=100));
  const save=async()=>{
    if(lock.current||!valid)return;lock.current=true;setBusy(true);setProblem(null);
    try{const signature=JSON.stringify([name,action,scope,urls,schedule,time,days,from,to,dwell,dwellHi,follow,sitesLo,sitesHi,stage,capacity,closeAfter,[...selected].sort(),flowId,version,bindings]);
      if(submitted.current?.signature!==signature){const spec:FarmSpec={request_id:crypto.randomUUID(),action,once_at_ms:schedule==="daily"?null:schedule==="now"?Date.now():at,close_after:deviceAction?false:closeAfter,name:name.trim(),urls:action==="warm"?list:[],days:schedule==="daily"?days:1,sites_per_day:action!=="warm"?[1,1]:schedule==="daily"?[sitesLo,sitesHi]:[1,100],hours:[from,to],dwell_seconds:action==="warm"?[dwell,dwellHi]:[1,1],follow_link:action==="warm"&&follow,at_once:capacity,set_stage:schedule==="daily"&&action==="warm"&&stage,
        workflow:action==="workflow"?{id:flowId,version,bindings,debug:workflow?.debug??false,draft_revision:workflow?.debug?workflow.revision:null}:null};
        submitted.current={signature,spec,targets:choices.filter(p=>selected.has(p.id)).map(({allowed,...p})=>p)};}
      const result=await api.farmCreate(submitted.current.spec,submitted.current.targets);
      let note:string|undefined;
      if(submitted.current.spec.set_stage){const updates=await Promise.allSettled(available.filter(p=>selected.has(p.id)&&p.status!=="warming").map(p=>setStage(p,"warming")));const failed=updates.filter(x=>x.status==="rejected").length;if(failed)note=t("task.stagePartial",{n:failed});}
      await onCreated(result.id,note);
    }catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
  };
  return <>{dialog}{credentials&&<WorkflowCredentials onClose={()=>setCredentials(false)} onSaved={setSecrets}/>}<div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)void close();}}><div className="modal taskEditor" ref={modal} role="dialog" aria-modal="true" aria-labelledby="task-editor-title">
    <header className="modalHead"><h2 id="task-editor-title">{t("task.create")}</h2></header>
    <div className="taskEditorBody"><fieldset disabled={busy}><label>{t("task.name")}<input autoFocus value={name} maxLength={80} onChange={e=>setName(e.target.value)}/></label>
      <div className="taskFormGrid"><label>{t("task.action")}<select value={action} disabled={!!workflow} onChange={e=>{const value=e.target.value as typeof action;setAction(value);if(value.startsWith("device_"))setScope("local");setAck(false);}}><option value="warm">{t("task.action.warm")}</option><option value="health">{t("task.action.health")}</option><option value="workflow">{t("wf.flows")}</option><option value="device_start">{t("task.action.device_start")}</option><option value="device_stop">{t("task.action.device_stop")}</option></select></label>
        <label>{t(deviceAction?"task.deviceScope":"task.scope")}<select value={scope} disabled={deviceAction} onChange={e=>setScope(e.target.value as typeof scope)}><option value="local">{t(deviceAction?"task.deviceLocal":"task.origin.local")}</option><option value="team" disabled={!shell.signed_in||!shell.org_key_ready}>{t("task.origin.team")}</option></select></label></div>
      {action==="workflow"&&<section className="wfTaskChoice">{flowLoading?<p role="status">{t("wf.loading")}</p>:<>
        {workflow?.debug?<p className="taskNotice">{t("wf.debugHint")}</p>:<div className="taskFormGrid"><label>{t("wf.choose")}<select value={flowId} onChange={e=>{setFlowId(e.target.value);setVersion(flows.find(f=>f.id===e.target.value)?.versions.at(-1)?.number??0);}}><option value="">{t("wf.choose")}</option>{flows.filter(f=>f.versions.length).map(f=><option key={f.id} value={f.id}>{f.name}</option>)}</select></label><label>{t("wf.chooseVersion")}<select value={version} onChange={e=>setVersion(Number(e.target.value))}>{chosen?.versions.map(v=><option key={v.number} value={v.number}>{t("wf.versionLabel",{n:v.number})}</option>)}</select></label></div>}
        {graph?<WorkflowBindings graph={graph} value={bindings} onChange={setBindings} secrets={secrets}/>:<p className="taskHint">{t("wf.chooseHint")}</p>}<button onClick={()=>setCredentials(true)}>{t("wf.credentials")}</button>
      </>}</section>}
      <section className="taskPicker"><h3>{t(deviceAction?"task.deviceTargets":"task.targets")} <span>{selected.size}/{workflow?.debug?1:100}</span></h3>{loading?<p role="status">{t("task.loading")}</p>:!choices.length?<p>{t(deviceAction?"task.noDevices":"task.noProfiles")}</p>:<div className="taskPickerList">{choices.map(p=>{const allowed=p.allowed;return <label key={p.id}><input type="checkbox" checked={selected.has(p.id)} disabled={!allowed||selected.size>=(workflow?.debug?1:100)&&!selected.has(p.id)} onChange={e=>setSelected(old=>{const next=new Set(old);e.target.checked?next.add(p.id):next.delete(p.id);return next;})}/><span>{p.name}</span>{!allowed&&<small>{t("task.permissionHint")}</small>}</label>})}</div>}<p className="taskHint">{t(deviceAction?"task.deviceScheduleHint":"task.occupiedHint")}</p></section>
      {action==="warm"&&<><label>{t("task.urls")}<textarea rows={4} value={urls} maxLength={200000} spellCheck={false} onChange={e=>setUrls(e.target.value)}/></label><label>{t("task.dwell")}<input type="number" min={1} max={900} value={dwell} onChange={e=>{const n=Number(e.target.value);setDwell(n);setDwellHi(hi=>Math.max(hi,n));}}/></label></>}
      <div className="taskFormGrid"><label>{t("task.schedule")}<select value={schedule} disabled={workflow?.debug} onChange={e=>setSchedule(e.target.value)}><option value="now">{t("task.now")}</option><option value="time">{t("task.atTime")}</option><option value="daily">{t(deviceAction?"task.deviceDaily":"task.daily")}</option></select></label><label>{t(deviceAction?"task.deviceConcurrency":"task.concurrency")}<input type="number" min={1} max={6} value={capacity} disabled={workflow?.debug} onChange={e=>setCapacity(Number(e.target.value))}/></label></div>
      {schedule==="time"&&<label>{t("task.localTime")}<input type="datetime-local" value={time} onChange={e=>setTime(e.target.value)}/></label>}
      {schedule==="daily"&&<div className="taskFormGrid"><label>{t("farm.days")}<input type="number" min={1} max={90} value={days} onChange={e=>setDays(Number(e.target.value))}/></label><div><label>{t("task.hourFrom")}<input type="number" min={0} max={23} value={from} onChange={e=>setFrom(Number(e.target.value))}/></label><label>{t("task.hourTo")}<input type="number" min={1} max={24} value={to} onChange={e=>setTo(Number(e.target.value))}/></label></div></div>}
      {action==="warm"&&<details className="taskAdvanced"><summary>{t("task.advancedWarm")}</summary><div className="taskFormGrid"><label>{t("task.dwellHi")}<input type="number" min={dwell} max={900} value={dwellHi} onChange={e=>setDwellHi(Number(e.target.value))}/></label>
        {schedule==="daily"&&<><label>{t("task.sitesLo")}<input type="number" min={1} max={100} value={sitesLo} onChange={e=>setSitesLo(Number(e.target.value))}/></label><label>{t("task.sitesHi")}<input type="number" min={sitesLo} max={100} value={sitesHi} onChange={e=>setSitesHi(Number(e.target.value))}/></label></>}
        <label className="taskConsent"><input type="checkbox" checked={follow} onChange={e=>setFollow(e.target.checked)}/><span>{t("warm.follow")}</span></label>
        {schedule==="daily"&&<label className="taskConsent"><input type="checkbox" checked={stage} onChange={e=>setStageOn(e.target.checked)}/><span>{t("farm.stage")}</span></label>}
      </div></details>}
      {!deviceAction&&<label className="taskConsent"><input type="checkbox" checked={closeAfter} onChange={e=>setCloseAfter(e.target.checked)}/><span>{t("warm.closeAfter")}</span></label>}
      <label className="taskConsent"><input type="checkbox" checked={ack} onChange={e=>setAck(e.target.checked)}/><span>{t(deviceAction?"task.deviceConsent":"task.consent")}</span></label>
    </fieldset>{problem&&<div className="taskNotice warning" role="alert"><p>{problem}</p><button onClick={()=>setProfilesRetry(n=>n+1)} disabled={busy}>{t(deviceAction?"task.deviceReload":"task.reloadProfiles")}</button></div>}</div>
    <footer className="modalFoot"><span className="taskHint">{t("task.restartHint")}</span><div className="spacer"/><button disabled={busy} onClick={()=>void close()}>{t("ui.cancel")}</button><button className="primary" disabled={busy||loading||flowLoading||!valid} onClick={()=>void save()}>{t(busy?"task.saving":"task.save")}</button></footer>
  </div></div></>;
}
