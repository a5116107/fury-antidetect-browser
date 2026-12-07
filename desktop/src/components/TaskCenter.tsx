// SPDX-License-Identifier: AGPL-3.0-or-later
import { useRef, useState } from "react";
import { api, type Farm, type FarmList, type Shell, type TaskRun } from "../api";
import { useI18n, type Key } from "../i18n";
import { useAsk } from "./Ask";
import { TaskEditor } from "./TaskEditor";
import {WorkflowStudio} from "./WorkflowStudio";
import {WorkflowRun} from "./WorkflowRun";

export function taskState(task:Farm):string {
  const running=task.history.some(r=>r.state==="running");
  if(task.cancelled){
    if(running)return "cancelling";
    if(task.spec.action?.startsWith("device_")){
      if(task.history.some(r=>r.state==="partial"||r.state==="done"))return "partial";
      if(task.history.some(r=>r.state==="failed"))return "failed";
    }
    return "cancelled";
  }
  if(task.review_required)return "interrupted";
  if(task.paused)return "paused";
  if(running)return "running";
  const sessions=Object.values(task.tracks).flatMap(tr=>tr.sessions);
  const terminal=task.targets.every(t=>task.tracks[t.id]?.days_done>=(task.spec.trigger?.runs??task.spec.days))
    || (task.spec.once_at_ms!=null && sessions.length>=task.targets.length && sessions.every(s=>s.ended));
  if(!terminal)return "queued";
  if(task.spec.trigger){
    if(sessions.every(s=>s.ended?.kind==="done"))return "done";
    if(sessions.every(s=>s.ended?.kind==="skipped"))return "skipped";
    return sessions.some(s=>s.ended?.kind==="done"||s.ended?.kind==="partial")?"partial":"failed";
  }
  const latest=task.targets.map(t=>task.history.filter(r=>r.profile_id===t.id).at(-1));
  if(latest.every(r=>r?.state==="done"||r?.state==="skipped"&&r.code==="task.deviceAlready"))return "done";
  return latest.some(r=>r?.state==="done"||r?.state==="partial"||r?.state==="skipped"&&r.code==="task.deviceAlready")?"partial":"failed";
}
const date=(ms:number)=>new Date(ms).toLocaleString();

export function TaskCenter({snapshot,error,onRefresh,shell,onOpenDevice}:{snapshot:FarmList|null;error:string|null;onRefresh:()=>Promise<void>;shell:Shell;onOpenDevice:(id:string)=>void}) {
  const {t,say}=useI18n(); const {ask,dialog}=useAsk();
  const tr=(key:string)=>t(key as Key);
  const [query,setQuery]=useState("");const [filter,setFilter]=useState("all");
  const [selected,setSelected]=useState<string|null>(null);const [creating,setCreating]=useState(false);
  const [busy,setBusy]=useState(false);const lock=useRef(false);const [problem,setProblem]=useState<string|null>(null);
  const [page,setPage]=useState<"tasks"|"flows">("tasks"),[workflowRun,setWorkflowRun]=useState<{task:string;run:string}|null>(null),[followTrial,setFollowTrial]=useState<string|null>(null);
  const farms=snapshot?.farms??[];const current=farms.find(f=>f.id===selected);
  const visible=farms.filter(f=>(filter==="all"||taskState(f)===filter)&&`${f.spec.name} ${f.targets.map(p=>p.name).join(" ")}`.toLowerCase().includes(query.trim().toLowerCase()));
  const act=async(fn:()=>Promise<unknown>)=>{
    if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);
    try{await fn();await onRefresh();}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
  };
  const retryable=(f:Farm)=>f.spec.trigger?.kind==="on_open"?[]:f.history.filter(r=>["failed","partial","interrupted","cancelled"].includes(r.state)&&r.code!=="task.deviceAppliedAfterCancel"&&f.tracks[r.profile_id]?.sessions.some(s=>s.run_id===r.id&&s.ended));
  const retry=(f:Farm,runs:TaskRun[])=>void act(async()=>{
    if(await ask({title:t("task.retryTitle"),detail:t(f.spec.action?.startsWith("device_")?"task.deviceRetryDetail":"task.retryDetail",{n:runs.length}),confirmLabel:t("task.retryConfirm"),danger:true})===null)return;
    await api.farmAction("retry",f.id,runs.map(r=>r.id),true);
  });
  const trial=farms.find(f=>f.id===followTrial);const latestTrial=trial?.history.at(-1);
  const openedRun=workflowRun??(followTrial&&latestTrial?{task:followTrial,run:latestTrial.id}:null);
  const openedTask=farms.find(f=>f.id===openedRun?.task),openedRecord=openedTask?.history.find(r=>r.id===openedRun?.run);
  const navigation=<nav className="wfWorkspaceTabs" aria-label={t("wf.view")}><button aria-current={page==="tasks"?"page":undefined} onClick={()=>setPage("tasks")}>{t("wf.tasks")}</button><button aria-current={page==="flows"?"page":undefined} onClick={()=>setPage("flows")}>{t("wf.flows")}</button></nav>;
  if(page==="flows")return <section className="taskWorkspace">{navigation}<WorkflowStudio shell={shell} onTaskCreated={async(id,debug,note)=>{await onRefresh();setSelected(id);setPage("tasks");if(debug)setFollowTrial(id);if(note)setProblem(note);}}/></section>;
  return <section className="taskWorkspace" aria-labelledby="tasks-heading">
    {navigation}
    {dialog}
    <div className="taskPageHead"><div><h2 id="tasks-heading">{t("nav.tasks")}</h2><p>{t("task.intro")}</p></div>
      <button className="primary" onClick={()=>setCreating(true)}>{t("task.create")}</button></div>
    {(error||problem)&&<div className="taskNotice warning" role="alert"><span>{error||problem}</span><button disabled={busy||current?.can_control===false} onClick={()=>void act(onRefresh)}>{t("app.retry")}</button></div>}
    <div className="taskToolbar">
      <input type="search" aria-label={t("task.search")} placeholder={t("task.search")} value={query} onChange={e=>setQuery(e.target.value)}/>
      <label><span>{t("task.filter")}</span><select value={filter} onChange={e=>setFilter(e.target.value)}>{["all","queued","running","paused","interrupted","done","partial","failed","skipped","cancelled"].map(state=><option key={state} value={state}>{tr(`task.state.${state}`)}</option>)}</select></label>
      {(query||filter!=="all")&&<button className="ghost" onClick={()=>{setQuery("");setFilter("all");}}>{t("task.clearFilters")}</button>}
      <span className="taskCount" role="status">{t("task.count",{n:visible.length,total:farms.length})}</span>
    </div>
    {!snapshot&&!error?<p className="taskEmpty" role="status">{t("task.loading")}</p>:!visible.length?<div className="taskEmpty"><h3>{t(farms.length?"task.filteredEmpty":"task.empty")}</h3><p>{t(farms.length?"task.filteredHint":"task.emptyHint")}</p>{!farms.length&&<button onClick={()=>setCreating(true)}>{t("task.create")}</button>}</div>:
    <div className={`taskColumns${current?" hasDetail":""}`}><div className="taskTableWrap"><table className="taskTable"><thead><tr><th>{t("task.name")}</th><th>{t("task.action")}</th><th>{t("task.filter")}</th><th>{t("task.progress")}</th><th>{t("task.schedule")}</th></tr></thead>
      <tbody>{visible.map(f=>{const state=taskState(f),trigger=f.spec.trigger,next=Object.values(f.tracks).flatMap(tr=>tr.sessions).filter(s=>!s.ended&&s.started_ms==null).sort((a,b)=>a.at_ms-b.at_ms)[0];const latest=f.targets.map(p=>f.history.filter(r=>r.profile_id===p.id).at(-1));return <tr key={f.id} className={current?.id===f.id?"isSelected":""}>
        <td><button className="taskName" aria-pressed={current?.id===f.id} onClick={()=>setSelected(f.id)}>{f.spec.name||t("task.untitled")}</button><small>{t(f.spec.action?.startsWith("device_")?"task.deviceCount":"task.environments",{n:f.targets.length})}</small></td>
        <td>{f.spec.action==="workflow"?t("wf.flows"):tr(`task.action.${f.spec.action??"warm"}`)}</td><td><span className={`taskBadge ${state}`}>{tr(`task.state.${state}`)}</span></td>
        <td>{trigger?t("task.intervalProgress",{n:Object.values(f.tracks).flatMap(tr=>tr.sessions).filter(s=>s.ended).length,total:trigger.runs*f.targets.length}):`${latest.filter(r=>r&&r.state!=="running").length} / ${f.targets.length}`}</td><td>{trigger?<>{trigger.kind==="interval"?t("task.intervalSummary",{minutes:trigger.every_minutes,n:trigger.runs}):t("task.openSummary",{n:trigger.runs})}{trigger.kind==="interval"&&next&&!f.cancelled&&<small>{t("task.nextSlot",{time:date(next.at_ms)})}</small>}</>:f.spec.once_at_ms!=null?date(f.spec.once_at_ms):t("task.dailySummary",{n:f.spec.days,from:f.spec.hours[0],to:f.spec.hours[1]})}</td>
      </tr>})}</tbody></table></div>
      {current&&<aside className="taskDetail" aria-label={t("task.details")}><div className="taskDetailHead"><h3>{current.spec.name||t("task.untitled")}</h3><button className="ghost" onClick={()=>setSelected(null)}>{t("ui.close")}</button></div>
        <p className="taskHint">{t(current.spec.trigger?.kind==="on_open"?"task.openHint":current.spec.trigger?"task.intervalHint":current.spec.action?.startsWith("device_")?"task.deviceResultHint":"task.resultHint")}</p><p className="taskHint">{t(current.spec.action?.startsWith("device_")?"task.deviceCapacity":"task.capacity",{n:current.spec.at_once})}</p>
        {current.targets.some(p=>p.origin!=="local")&&<p className="taskNotice">{t("task.teamHint")}</p>}
        {current.review_required&&<div className="taskNotice warning"><p>{t("task.interruptedHint")}</p><button disabled={busy||current?.can_control===false} onClick={()=>void act(async()=>{if(await ask({title:t("task.skipReview"),detail:t("task.skipHint"),confirmLabel:t("task.skipReview")})!==null)await api.farmAction("acknowledge",current.id);})}>{t("task.skipReview")}</button></div>}
        {current.can_control===false&&<p className="taskNotice">{t("task.readOnly")}</p>}<div className="taskActions">
          {!current.cancelled&&!current.review_required&&!["done","partial","failed","skipped"].includes(taskState(current))&&<button disabled={busy||current?.can_control===false} onClick={()=>void act(()=>api.farmPause(current.id,!current.paused))}>{t(current.paused?"task.resume":"task.pause")}</button>}
          {!current.cancelled&&!["done","partial","failed","skipped"].includes(taskState(current))&&<button disabled={busy||current?.can_control===false} onClick={()=>void act(async()=>{if(await ask({title:t("task.cancelTitle"),detail:t(current.spec.action?.startsWith("device_")?"task.deviceCancelHint":"task.cancelHint"),confirmLabel:t("task.cancel"),danger:true})!==null)await api.farmAction("cancel",current.id);})}>{t("task.cancel")}</button>}
          <button disabled={busy||current.can_control===false||current.history.some(r=>r.state==="running")||!retryable(current).length} onClick={()=>retry(current,retryable(current))}>{t("task.retryFailed")}</button>
          <button className="ghost" disabled={busy||current.can_control===false||current.history.some(r=>r.state==="running")} onClick={()=>void act(async()=>{if(await ask({title:t("task.deleteTitle"),detail:t("task.deleteHint"),confirmLabel:t("farm.delete"),danger:true})!==null){await api.farmDelete(current.id);setSelected(null);}})}>{t("farm.delete")}</button>
        </div><p className="taskHint">{t(current.spec.action?.startsWith("device_")?"task.devicePauseHint":"task.pauseHint")}</p>
        <h4>{t("task.executions")}</h4>
        {!current.history.length?<p className="taskHint">{t("task.queuedHint")}</p>:<ol className="taskRuns">{[...current.history].reverse().map(r=><li key={r.id}>
          <div className="taskRunHead"><strong>{current.targets.find(p=>p.id===r.profile_id)?.name??t("task.unavailableProfile")}</strong><span className={`taskBadge ${r.state}`}>{r.code==="task.deviceAlready"?t("task.deviceNoChange"):tr(`task.state.${r.state}`)}</span></div>
          <small>{date(r.started_ms)}{r.finished_ms?` · ${((r.finished_ms-r.started_ms)/1000).toFixed(1)}s`:""}</small>
          <p>{tr(`task.phase.${r.phase}`)} · {r.code==="task.deviceAlready"?t("task.deviceNoChange"):current.spec.action==="workflow"?t("wf.completedSteps",{n:r.done}):`${r.done}/${r.total}`}</p>{r.code&&<p className={r.code==="task.deviceAlready"?"taskHint":"taskRunError"}>{tr(r.code)}</p>}
          {current.spec.action==="workflow"&&r.state!=="skipped"&&<button onClick={()=>{setFollowTrial(null);setWorkflowRun({task:current.id,run:r.id});}}>{t("wf.details")}</button>}
          <code>{r.id}</code>{retryable(current).some(x=>x.id===r.id)&&<button className="ghost" disabled={busy||current.can_control===false||current.history.some(x=>x.state==="running")} onClick={()=>retry(current,[r])}>{t(current.spec.action?.startsWith("device_")?"task.deviceRetryOne":"task.retryOne")}</button>}
        </li>)}</ol>}
        <details className="taskAdvanced"><summary>{t("task.parameters")}</summary>{current.spec.trigger&&<p className="taskHint">{current.spec.trigger.kind==="interval"?<>{t("task.intervalSummary",{minutes:current.spec.trigger.every_minutes,n:current.spec.trigger.runs})} · {date(current.spec.trigger.start_at_ms)}</>:t("task.openSummary",{n:current.spec.trigger.runs})}</p>}{current.spec.action?.startsWith("device_")?<p className="taskHint">{t("task.deviceScheduleHint")}</p>:current.spec.action==="workflow"?<p className="taskHint">{current.spec.workflow?.debug?t("wf.draftRun"):t("wf.runVersion",{n:current.spec.workflow?.version??0})}</p>:<><p className="taskHint">{t("task.dwellSummary",{lo:current.spec.dwell_seconds[0],hi:current.spec.dwell_seconds[1]})}</p><p className="taskHint">{t("task.sitesSummary",{lo:current.spec.sites_per_day[0],hi:current.spec.sites_per_day[1]})}</p><p className="taskHint">{t("warm.follow")}: {current.spec.follow_link?t("task.yes"):t("task.no")}</p></>}{!current.spec.action?.startsWith("device_")&&<p className="taskHint">{t("warm.closeAfter")}: {current.spec.close_after!==false?t("task.yes"):t("task.no")}</p>}</details>
        <h4>{t(current.spec.action?.startsWith("device_")?"task.deviceTargets":"task.targets")}</h4><ul className="taskTargets">{current.targets.map(p=><li key={p.id}>{p.resource==="device"?<button className="ghost" disabled={shell.mode!=="local"} onClick={()=>onOpenDevice(p.id)}>{p.name}</button>:<span>{p.name}</span>}<span>{p.resource==="device"?t("task.deviceLocal"):tr(`task.origin.${p.origin==="local"?"local":"team"}`)}</span></li>)}</ul>
      </aside>}
    </div>}
    {creating&&<TaskEditor shell={shell} onClose={()=>setCreating(false)} onCreated={async(id,note)=>{await onRefresh();setSelected(id);setCreating(false);if(note)setProblem(note);}}/>}
    {followTrial&&!latestTrial&&<p className="taskNotice" role="status">{t("wf.pendingTrace")}</p>}
    {openedRun&&openedTask&&openedRecord&&<WorkflowRun key={openedRun.run} taskId={openedRun.task} runId={openedRun.run} taskRunning={openedRecord.state==="running"} canControl={openedTask.can_control!==false} onRefresh={onRefresh} onClose={()=>{setWorkflowRun(null);setFollowTrial(null);}}/>}
  </section>;
}
