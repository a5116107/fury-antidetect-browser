// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api, type Farm, type FarmList, type FarmSpec, type Profile, type Shell, type TaskRun } from "../api";
import { useI18n, type Key } from "../i18n";
import { useProxyDialog } from "../proxyDialog";
import { useAsk } from "./Ask";
import {setStage} from "../status";

export function taskState(task:Farm):string {
  const running=task.history.some(r=>r.state==="running");
  if(task.cancelled)return running?"cancelling":"cancelled";
  if(task.review_required)return "interrupted";
  if(task.paused)return "paused";
  if(running)return "running";
  const sessions=Object.values(task.tracks).flatMap(tr=>tr.sessions);
  const terminal=task.targets.every(t=>task.tracks[t.id]?.days_done>=task.spec.days)
    || (task.spec.once_at_ms!=null && sessions.length>=task.targets.length && sessions.every(s=>s.ended));
  if(!terminal)return "queued";
  const latest=task.targets.map(t=>task.history.filter(r=>r.profile_id===t.id).at(-1));
  if(latest.every(r=>r?.state==="done"))return "done";
  return latest.some(r=>r?.state==="done"||r?.state==="partial")?"partial":"failed";
}
const date=(ms:number)=>new Date(ms).toLocaleString();

export function TaskCenter({snapshot,error,onRefresh,shell}:{snapshot:FarmList|null;error:string|null;onRefresh:()=>Promise<void>;shell:Shell}) {
  const {t,say}=useI18n(); const {ask,dialog}=useAsk();
  const tr=(key:string)=>t(key as Key);
  const [query,setQuery]=useState("");const [filter,setFilter]=useState("all");
  const [selected,setSelected]=useState<string|null>(null);const [creating,setCreating]=useState(false);
  const [busy,setBusy]=useState(false);const lock=useRef(false);const [problem,setProblem]=useState<string|null>(null);
  const farms=snapshot?.farms??[];const current=farms.find(f=>f.id===selected);
  const visible=farms.filter(f=>(filter==="all"||taskState(f)===filter)&&`${f.spec.name} ${f.targets.map(p=>p.name).join(" ")}`.toLowerCase().includes(query.trim().toLowerCase()));
  const act=async(fn:()=>Promise<unknown>)=>{
    if(lock.current)return;lock.current=true;setBusy(true);setProblem(null);
    try{await fn();await onRefresh();}catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
  };
  const retryable=(f:Farm)=>f.history.filter(r=>["failed","partial","interrupted","cancelled"].includes(r.state)&&f.tracks[r.profile_id]?.sessions.some(s=>s.run_id===r.id&&s.ended));
  const retry=(f:Farm,runs:TaskRun[])=>void act(async()=>{
    if(await ask({title:t("task.retryTitle"),detail:t("task.retryDetail",{n:runs.length}),confirmLabel:t("task.retryConfirm"),danger:true})===null)return;
    await api.farmAction("retry",f.id,runs.map(r=>r.id),true);
  });
  return <section className="taskWorkspace" aria-labelledby="tasks-heading">
    {dialog}
    <div className="taskPageHead"><div><h2 id="tasks-heading">{t("nav.tasks")}</h2><p>{t("task.intro")}</p></div>
      <button className="primary" onClick={()=>setCreating(true)}>{t("task.create")}</button></div>
    {(error||problem)&&<div className="taskNotice warning" role="alert"><span>{error||problem}</span><button disabled={busy||current?.can_control===false} onClick={()=>void act(onRefresh)}>{t("app.retry")}</button></div>}
    <div className="taskToolbar">
      <input type="search" aria-label={t("task.search")} placeholder={t("task.search")} value={query} onChange={e=>setQuery(e.target.value)}/>
      <label><span>{t("task.filter")}</span><select value={filter} onChange={e=>setFilter(e.target.value)}>{["all","queued","running","paused","interrupted","done","partial","failed","cancelled"].map(state=><option key={state} value={state}>{tr(`task.state.${state}`)}</option>)}</select></label>
      {(query||filter!=="all")&&<button className="ghost" onClick={()=>{setQuery("");setFilter("all");}}>{t("task.clearFilters")}</button>}
      <span className="taskCount" role="status">{t("task.count",{n:visible.length,total:farms.length})}</span>
    </div>
    {!snapshot&&!error?<p className="taskEmpty" role="status">{t("task.loading")}</p>:!visible.length?<div className="taskEmpty"><h3>{t(farms.length?"task.filteredEmpty":"task.empty")}</h3><p>{t(farms.length?"task.filteredHint":"task.emptyHint")}</p>{!farms.length&&<button onClick={()=>setCreating(true)}>{t("task.create")}</button>}</div>:
    <div className={`taskColumns${current?" hasDetail":""}`}><div className="taskTableWrap"><table className="taskTable"><thead><tr><th>{t("task.name")}</th><th>{t("task.action")}</th><th>{t("task.filter")}</th><th>{t("task.progress")}</th><th>{t("task.schedule")}</th></tr></thead>
      <tbody>{visible.map(f=>{const state=taskState(f);const latest=f.targets.map(p=>f.history.filter(r=>r.profile_id===p.id).at(-1));return <tr key={f.id} className={current?.id===f.id?"isSelected":""}>
        <td><button className="taskName" aria-pressed={current?.id===f.id} onClick={()=>setSelected(f.id)}>{f.spec.name||t("task.untitled")}</button><small>{t("task.environments",{n:f.targets.length})}</small></td>
        <td>{tr(`task.action.${f.spec.action??"warm"}`)}</td><td><span className={`taskBadge ${state}`}>{tr(`task.state.${state}`)}</span></td>
        <td>{latest.filter(r=>r&&r.state!=="running").length} / {f.targets.length}</td><td>{f.spec.once_at_ms!=null?date(f.spec.once_at_ms):t("task.dailySummary",{n:f.spec.days,from:f.spec.hours[0],to:f.spec.hours[1]})}</td>
      </tr>})}</tbody></table></div>
      {current&&<aside className="taskDetail" aria-label={t("task.details")}><div className="taskDetailHead"><h3>{current.spec.name||t("task.untitled")}</h3><button className="ghost" onClick={()=>setSelected(null)}>{t("ui.close")}</button></div>
        <p className="taskHint">{t("task.resultHint")}</p><p className="taskHint">{t("task.capacity",{n:current.spec.at_once})}</p>
        {current.targets.some(p=>p.origin!=="local")&&<p className="taskNotice">{t("task.teamHint")}</p>}
        {current.review_required&&<div className="taskNotice warning"><p>{t("task.interruptedHint")}</p><button disabled={busy||current?.can_control===false} onClick={()=>void act(async()=>{if(await ask({title:t("task.skipReview"),detail:t("task.skipHint"),confirmLabel:t("task.skipReview")})!==null)await api.farmAction("acknowledge",current.id);})}>{t("task.skipReview")}</button></div>}
        {current.can_control===false&&<p className="taskNotice">{t("task.readOnly")}</p>}<div className="taskActions">
          {!current.cancelled&&!current.review_required&&!["done","partial","failed"].includes(taskState(current))&&<button disabled={busy||current?.can_control===false} onClick={()=>void act(()=>api.farmPause(current.id,!current.paused))}>{t(current.paused?"task.resume":"task.pause")}</button>}
          {!current.cancelled&&!["done","partial","failed"].includes(taskState(current))&&<button disabled={busy||current?.can_control===false} onClick={()=>void act(async()=>{if(await ask({title:t("task.cancelTitle"),detail:t("task.cancelHint"),confirmLabel:t("task.cancel"),danger:true})!==null)await api.farmAction("cancel",current.id);})}>{t("task.cancel")}</button>}
          <button disabled={busy||current.can_control===false||current.history.some(r=>r.state==="running")||!retryable(current).length} onClick={()=>retry(current,retryable(current))}>{t("task.retryFailed")}</button>
          <button className="ghost" disabled={busy||current.can_control===false||current.history.some(r=>r.state==="running")} onClick={()=>void act(async()=>{if(await ask({title:t("task.deleteTitle"),detail:t("task.deleteHint"),confirmLabel:t("farm.delete"),danger:true})!==null){await api.farmDelete(current.id);setSelected(null);}})}>{t("farm.delete")}</button>
        </div><p className="taskHint">{t("task.pauseHint")}</p>
        <h4>{t("task.executions")}</h4>
        {!current.history.length?<p className="taskHint">{t("task.queuedHint")}</p>:<ol className="taskRuns">{[...current.history].reverse().map(r=><li key={r.id}>
          <div className="taskRunHead"><strong>{current.targets.find(p=>p.id===r.profile_id)?.name??t("task.unavailableProfile")}</strong><span className={`taskBadge ${r.state}`}>{tr(`task.state.${r.state}`)}</span></div>
          <small>{date(r.started_ms)}{r.finished_ms?` · ${((r.finished_ms-r.started_ms)/1000).toFixed(1)}s`:""}</small>
          <p>{tr(`task.phase.${r.phase}`)} · {r.done}/{r.total}</p>{r.code&&<p className="taskRunError">{tr(r.code)}</p>}
          <code>{r.id}</code>{retryable(current).some(x=>x.id===r.id)&&<button className="ghost" disabled={busy||current.can_control===false||current.history.some(x=>x.state==="running")} onClick={()=>retry(current,[r])}>{t("task.retryOne")}</button>}
        </li>)}</ol>}
        <details className="taskAdvanced"><summary>{t("task.parameters")}</summary><p className="taskHint">{t("task.dwellSummary",{lo:current.spec.dwell_seconds[0],hi:current.spec.dwell_seconds[1]})}</p><p className="taskHint">{t("task.sitesSummary",{lo:current.spec.sites_per_day[0],hi:current.spec.sites_per_day[1]})}</p><p className="taskHint">{t("warm.follow")}: {current.spec.follow_link?t("task.yes"):t("task.no")}</p><p className="taskHint">{t("warm.closeAfter")}: {current.spec.close_after!==false?t("task.yes"):t("task.no")}</p></details>
        <h4>{t("task.targets")}</h4><ul className="taskTargets">{current.targets.map(p=><li key={p.id}><span>{p.name}</span><span>{tr(`task.origin.${p.origin==="local"?"local":"team"}`)}</span></li>)}</ul>
      </aside>}
    </div>}
    {creating&&<TaskEditor shell={shell} onClose={()=>setCreating(false)} onCreated={async(id,note)=>{await onRefresh();setSelected(id);setCreating(false);if(note)setProblem(note);}}/>}
  </section>;
}

export function TaskEditor({shell,onClose,onCreated,initialProfiles=[]}:{shell:Shell;onClose:()=>void;onCreated:(id:string,note?:string)=>Promise<void>;initialProfiles?:Profile[]}) {
  const {t,say}=useI18n();const {ask,dialog}=useAsk();
  const [name,setName]=useState(initialProfiles.length?t("task.defaultName",{n:initialProfiles.length}):"");const [action,setAction]=useState<"warm"|"health">("warm");
  const [scope,setScope]=useState<"local"|"team">(initialProfiles[0]?.origin==="local"||!initialProfiles.length?"local":"team");const [available,setAvailable]=useState<Profile[]>([]);const [selected,setSelected]=useState(new Set<string>());
  const [loading,setLoading]=useState(true);const [problem,setProblem]=useState<string|null>(null);const [profilesRetry,setProfilesRetry]=useState(0);
  const [urls,setUrls]=useState([...new Set(initialProfiles.flatMap(p=>p.start_urls??[]))].join("\n"));const [schedule,setSchedule]=useState("now");const [time,setTime]=useState("");
  const [dwellHi,setDwellHi]=useState(25);const [follow,setFollow]=useState(true);const [sitesLo,setSitesLo]=useState(5);const [sitesHi,setSitesHi]=useState(12);const [stage,setStageOn]=useState(true);
  const [days,setDays]=useState(7);const [from,setFrom]=useState(10);const [to,setTo]=useState(22);const [dwell,setDwell]=useState(8);const [capacity,setCapacity]=useState(2);const [closeAfter,setCloseAfter]=useState(true);const [ack,setAck]=useState(false);
  const [busy,setBusy]=useState(false);const lock=useRef(false);
  const submitted=useRef<{signature:string;spec:FarmSpec;targets:Parameters<typeof api.farmCreate>[1]}|null>(null);
  const dirty=!!(name||urls||selected.size||ack||schedule!=="now"||action!=="warm"||scope!=="local"||time||days!==7||from!==10||to!==22||dwell!==8||capacity!==2||!closeAfter||dwellHi!==25||!follow||sitesLo!==5||sitesHi!==12||!stage);
  const close=async()=>{if(lock.current)return;if(dirty&&await ask({title:t("task.unsaved"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return;onClose();};
  const modal=useProxyDialog(()=>void close());
  useEffect(()=>{let active=true;setLoading(true);setSelected(new Set());setProblem(null);api.profiles(undefined,scope).then(rows=>{if(active){const visible=rows.filter(p=>p.origin===scope);setAvailable(visible);setSelected(new Set(initialProfiles.filter(p=>visible.some(v=>v.id===p.id)).map(p=>p.id)));}}).catch(e=>{if(active)setProblem(say(e));}).finally(()=>{if(active)setLoading(false);});return()=>{active=false;};},[scope,profilesRetry]);
  const list=urls.split(/\r?\n/).map(x=>x.trim()).filter(Boolean);const at=new Date(time).getTime();
  const valid=!!name.trim()&&selected.size>0&&selected.size<=100&&ack&&(action==="health"||list.length>0&&list.length<=100)&&Number.isInteger(capacity)&&capacity>=1&&capacity<=6&&Number.isInteger(dwell)&&dwell>=1&&dwell<=900&&Number.isInteger(dwellHi)&&dwellHi>=dwell&&dwellHi<=900&&(schedule!=="time"||Number.isFinite(at)&&at>Date.now())&&(schedule!=="daily"||days>=1&&days<=90&&from>=0&&from<to&&to<=24&&sitesLo>=1&&sitesHi>=sitesLo&&sitesHi<=100);
  const save=async()=>{
    if(lock.current||!valid)return;lock.current=true;setBusy(true);setProblem(null);
    try{const signature=JSON.stringify([name,action,scope,urls,schedule,time,days,from,to,dwell,dwellHi,follow,sitesLo,sitesHi,stage,capacity,closeAfter,[...selected].sort()]);
      if(submitted.current?.signature!==signature){const spec:FarmSpec={request_id:crypto.randomUUID(),action,once_at_ms:schedule==="daily"?null:schedule==="now"?Date.now():at,close_after:closeAfter,name:name.trim(),urls:action==="health"?[]:list,days:schedule==="daily"?days:1,sites_per_day:schedule==="daily"?[sitesLo,sitesHi]:[1,100],hours:[from,to],dwell_seconds:[dwell,dwellHi],follow_link:action==="warm"&&follow,at_once:capacity,set_stage:schedule==="daily"&&action==="warm"&&stage};
        submitted.current={signature,spec,targets:available.filter(p=>selected.has(p.id)).map(p=>({id:p.id,name:p.name,origin:p.origin,timezone:p.timezone??p.proxy?.last_timezone??null}))};}
      const result=await api.farmCreate(submitted.current.spec,submitted.current.targets);
      let note:string|undefined;
      if(submitted.current.spec.set_stage){const updates=await Promise.allSettled(available.filter(p=>selected.has(p.id)&&p.status!=="warming").map(p=>setStage(p,"warming")));const failed=updates.filter(x=>x.status==="rejected").length;if(failed)note=t("task.stagePartial",{n:failed});}
      await onCreated(result.id,note);
    }catch(e){setProblem(say(e));}finally{lock.current=false;setBusy(false);}
  };
  return <>{dialog}<div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)void close();}}><div className="modal taskEditor" ref={modal} role="dialog" aria-modal="true" aria-labelledby="task-editor-title">
    <header className="modalHead"><h2 id="task-editor-title">{t("task.create")}</h2></header>
    <div className="taskEditorBody"><fieldset disabled={busy}><label>{t("task.name")}<input autoFocus value={name} maxLength={80} onChange={e=>setName(e.target.value)}/></label>
      <div className="taskFormGrid"><label>{t("task.action")}<select value={action} onChange={e=>setAction(e.target.value as typeof action)}><option value="warm">{t("task.action.warm")}</option><option value="health">{t("task.action.health")}</option></select></label>
        <label>{t("task.scope")}<select value={scope} onChange={e=>setScope(e.target.value as typeof scope)}><option value="local">{t("task.origin.local")}</option><option value="team" disabled={!shell.signed_in||!shell.org_key_ready}>{t("task.origin.team")}</option></select></label></div>
      <section className="taskPicker"><h3>{t("task.targets")} <span>{selected.size}/100</span></h3>{loading?<p role="status">{t("task.loading")}</p>:!available.length?<p>{t("task.noProfiles")}</p>:<div className="taskPickerList">{available.map(p=>{const allowed=p.origin==="local"||p.permissions.includes("launch")&&p.permissions.includes("export_cookies");return <label key={p.id}><input type="checkbox" checked={selected.has(p.id)} disabled={!allowed||selected.size>=100&&!selected.has(p.id)} onChange={e=>setSelected(old=>{const next=new Set(old);e.target.checked?next.add(p.id):next.delete(p.id);return next;})}/><span>{p.name}</span>{!allowed&&<small>{t("task.permissionHint")}</small>}</label>})}</div>}<p className="taskHint">{t("task.occupiedHint")}</p></section>
      {action==="warm"&&<><label>{t("task.urls")}<textarea rows={4} value={urls} maxLength={200000} spellCheck={false} onChange={e=>setUrls(e.target.value)}/></label><label>{t("task.dwell")}<input type="number" min={1} max={900} value={dwell} onChange={e=>{const n=Number(e.target.value);setDwell(n);setDwellHi(hi=>Math.max(hi,n));}}/></label></>}
      <div className="taskFormGrid"><label>{t("task.schedule")}<select value={schedule} onChange={e=>setSchedule(e.target.value)}><option value="now">{t("task.now")}</option><option value="time">{t("task.atTime")}</option><option value="daily">{t("task.daily")}</option></select></label><label>{t("task.concurrency")}<input type="number" min={1} max={6} value={capacity} onChange={e=>setCapacity(Number(e.target.value))}/></label></div>
      {schedule==="time"&&<label>{t("task.localTime")}<input type="datetime-local" value={time} onChange={e=>setTime(e.target.value)}/></label>}
      {schedule==="daily"&&<div className="taskFormGrid"><label>{t("farm.days")}<input type="number" min={1} max={90} value={days} onChange={e=>setDays(Number(e.target.value))}/></label><div><label>{t("task.hourFrom")}<input type="number" min={0} max={23} value={from} onChange={e=>setFrom(Number(e.target.value))}/></label><label>{t("task.hourTo")}<input type="number" min={1} max={24} value={to} onChange={e=>setTo(Number(e.target.value))}/></label></div></div>}
      {action==="warm"&&<details className="taskAdvanced"><summary>{t("task.advancedWarm")}</summary><div className="taskFormGrid"><label>{t("task.dwellHi")}<input type="number" min={dwell} max={900} value={dwellHi} onChange={e=>setDwellHi(Number(e.target.value))}/></label>
        {schedule==="daily"&&<><label>{t("task.sitesLo")}<input type="number" min={1} max={100} value={sitesLo} onChange={e=>setSitesLo(Number(e.target.value))}/></label><label>{t("task.sitesHi")}<input type="number" min={sitesLo} max={100} value={sitesHi} onChange={e=>setSitesHi(Number(e.target.value))}/></label></>}
        <label className="taskConsent"><input type="checkbox" checked={follow} onChange={e=>setFollow(e.target.checked)}/><span>{t("warm.follow")}</span></label>
        {schedule==="daily"&&<label className="taskConsent"><input type="checkbox" checked={stage} onChange={e=>setStageOn(e.target.checked)}/><span>{t("farm.stage")}</span></label>}
      </div></details>}
      <label className="taskConsent"><input type="checkbox" checked={closeAfter} onChange={e=>setCloseAfter(e.target.checked)}/><span>{t("warm.closeAfter")}</span></label>
      <label className="taskConsent"><input type="checkbox" checked={ack} onChange={e=>setAck(e.target.checked)}/><span>{t("task.consent")}</span></label>
    </fieldset>{problem&&<div className="taskNotice warning" role="alert"><p>{problem}</p><button onClick={()=>setProfilesRetry(n=>n+1)} disabled={busy}>{t("task.reloadProfiles")}</button></div>}</div>
    <footer className="modalFoot"><span className="taskHint">{t("task.restartHint")}</span><div className="spacer"/><button disabled={busy} onClick={()=>void close()}>{t("ui.cancel")}</button><button className="primary" disabled={busy||loading||!valid} onClick={()=>void save()}>{t(busy?"task.saving":"task.save")}</button></footer>
  </div></div></>;
}
