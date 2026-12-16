// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api,type CookieData,type CookieImportPreview,type CookieImportResult,type CookieInput,type PendingCookies,type Profile} from "../api";
import {useI18n,type Key} from "../i18n";
import {useAsk} from "./Ask";

function partitionScope(cookie:Partial<CookieData>):string {
  const native=cookie.partition as {type?:string;storeId?:string;firstPartyDomain?:string}|undefined;
  return [native?.type==="gecko"?[native.storeId,native.firstPartyDomain].filter(Boolean).join(" / "):"",
    cookie.partitionKey?`${cookie.partitionKey.topLevelSite} / ${String(cookie.partitionKey.hasCrossSiteAncestor)}`:""].filter(Boolean).join(" · ");
}

export function CookieImport({profile,busy,canWrite,perform,onDirty,onReview,input,onInput}:{
  profile:Profile;busy:boolean;canWrite:boolean;
  perform:<T>(action:(id:string)=>Promise<T>)=>Promise<T|undefined>;
  onDirty:(dirty:boolean)=>void;onReview:()=>void;input:CookieInput;onInput:(input:CookieInput)=>void;
}) {
  const {t,say}=useI18n();
  const {ask,dialog}=useAsk();
  const [delivery,setDelivery]=useState<"now"|"next_start">(()=>profile.origin==="team"&&!profile.running?"next_start":"now");
  const [pending,setPending]=useState<PendingCookies|null>(null),[pendingLoading,setPendingLoading]=useState(false),[pendingError,setPendingError]=useState<string|null>(null);
  const pendingEpoch=useRef(0);
  const local=profile.origin==="local",sharedQueue=local||profile.origin==="team",deferred=delivery==="next_start";
  const closed=!profile.running&&!profile.lock;
  const allowed=canWrite&&(deferred?(sharedQueue&&closed):(local||profile.running));
  const pendingBlocks=deferred&&!!pending&&!["applied","cancelled"].includes(pending.state);
  const canPrepare=allowed&&!pendingBlocks;
  const [preview,setPreview]=useState<CookieImportPreview|null>(null);
  const [selected,setSelected]=useState<Set<number>>(new Set());
  const [editingInput,setEditingInput]=useState(false);
  const [resultOffset,setResultOffset]=useState(0);
  const [ack,setAck]=useState(false),[result,setResult]=useState<CookieImportResult|null>(null);
  const [localError,setLocalError]=useState<string|null>(null),[unknown,setUnknown]=useState(false),[expired,setExpired]=useState(false);
  const alive=useRef(true),file=useRef<HTMLInputElement>(null),generation=useRef(0),flight=useRef(false),permitted=useRef(canWrite);
  const workspace=useRef(`${profile.origin}:${profile.id}`);
  const panel=useRef<HTMLElement>(null),focusBack=useRef<HTMLElement|null>(null);
  useEffect(()=>{if(!busy&&focusBack.current){if(document.activeElement===document.body)(focusBack.current.isConnected&&!focusBack.current.matches(":disabled")?focusBack.current:panel.current)?.focus();focusBack.current=null;}},[busy]);
  permitted.current=allowed;
  useEffect(()=>{const key=`${profile.origin}:${profile.id}`;if(workspace.current===key)return;workspace.current=key;generation.current++;pendingEpoch.current++;setPending(null);setPreview(null);setSelected(new Set());setAck(false);setUnknown(false);setResult(null);onInput({text:"",target:""});},[profile.id,profile.origin,onInput]);
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;generation.current++;onDirty(false);};},[onDirty]);
  useEffect(()=>{onDirty(!!input.text.trim()&&!result);},[input.text,result,onDirty]);
  useEffect(()=>{if(!canWrite){generation.current++;setPreview(null);setSelected(new Set());onInput({text:"",target:""});}},[canWrite]);
  const readPending=async(offset=0)=>{
    const epoch=++pendingEpoch.current;setPendingLoading(true);setPendingError(null);
    try{const response=await api.pendingCookies(profile.id,profile.origin,crypto.randomUUID(),offset);if(alive.current&&epoch===pendingEpoch.current)setPending(response.pending);}
    catch(error){if(alive.current&&epoch===pendingEpoch.current)setPendingError(say(error));}
    finally{if(alive.current&&epoch===pendingEpoch.current)setPendingLoading(false);}
  };
  useEffect(()=>{if(sharedQueue&&canWrite)void readPending();else{pendingEpoch.current++;setPending(null);setPendingError(null);setPendingLoading(false);}return()=>{pendingEpoch.current++;};},[profile.id,profile.origin,profile.running,canWrite]);
  useEffect(()=>{if(!deferred)return;generation.current++;setPreview(null);setSelected(new Set());setAck(false);setUnknown(false);},[closed]);
  useEffect(()=>{if(!preview)return;setExpired(false);const timer=setTimeout(()=>setExpired(true),Math.max(0,preview.token.expires_at*1000-Date.now()));return()=>clearTimeout(timer);},[preview]);
  const edit=(next:CookieInput)=>{generation.current++;onInput(next);setPreview(null);setSelected(new Set());setResult(null);setAck(false);setUnknown(false);setLocalError(null);};
  const prepare=async(offset=0,rebuild=false)=>{
    if(flight.current||!canPrepare)return;focusBack.current=document.activeElement instanceof HTMLElement?document.activeElement:null;flight.current=true;const epoch=++generation.current;
    const read=await perform(id=>(deferred?api.previewPendingCookies:api.previewCookieImport)(profile.id,profile.origin,id,input,rebuild?undefined:preview?.token,offset));
    flight.current=false;
    if(read&&alive.current&&permitted.current&&epoch===generation.current){setPreview(read);setEditingInput(!!read.counts.needs_target);if(!preview||rebuild){setSelected(new Set(read.ready));setResult(null);setUnknown(false);}setAck(false);}
  };
  const apply=async()=>{
    if(flight.current||!canPrepare||!preview||!ack||!selected.size||expired||unknown)return;
    focusBack.current=document.activeElement instanceof HTMLElement?document.activeElement:null;flight.current=true;const epoch=++generation.current;setAck(false);
    if(deferred){
      pendingEpoch.current++;
      const response=await perform(id=>api.stagePendingCookies(profile.id,profile.origin,id,input,preview.token,[...selected].sort((a,b)=>a-b)));
      flight.current=false;
      if(!alive.current||!permitted.current||epoch!==generation.current)return;
      if(response){setPending(response.pending);setPendingLoading(false);setPendingError(null);setPreview(null);setResult(null);onInput({text:"",target:input.target});}
      else{setUnknown(true);await readPending();}
      return;
    }
    let uncertain=true;
    const response=await perform(id=>api.applyCookieImport(profile.id,profile.origin,id,input,preview.token,[...selected].sort((a,b)=>a-b)).catch(error=>{
      const code=(error as {code?:string}).code;
      if(code?.startsWith("ci.")||["ck.partitionUnknown","ck.accessChanged","ck.alreadyHandled"].includes(code??""))uncertain=false;
      throw error;
    }));
    flight.current=false;
    if(!alive.current||!permitted.current||epoch!==generation.current)return;
    if(response){setResultOffset(0);setResult(response);setPreview(null);if(response.state==="applied")onInput({text:"",target:input.target});}else{setUnknown(uncertain);}
  };
  const cancelPending=async()=>{
    if(!pending||busy||flight.current||!canWrite)return;
    const version=pending.version;
    if(await ask({title:t("cp.cancelTitle"),detail:t("cp.cancelDetail"),confirmLabel:t("cp.cancel"),danger:true})===null||!permitted.current)return;
    flight.current=true;pendingEpoch.current++;
    const response=await perform(id=>api.cancelPendingCookies(profile.id,profile.origin,id,version));
    flight.current=false;
    if(response&&alive.current&&permitted.current){setPending(response.pending);setPendingLoading(false);setPendingError(null);}
  };
  return <section ref={panel} tabIndex={-1} className="cookieImport" aria-label={t("ci.title")}>
    {sharedQueue&&canWrite&&<div className="cookieScope" aria-label={t("cp.title")}>
      <div className="cookieImportHeader"><h3>{t("cp.title")}</h3><button disabled={busy||pendingLoading} onClick={()=>{void readPending(pending?.offset??0);}}>{t("bar.refresh")}</button></div>
      {!local&&<p className="hint">{t("cp.team")}</p>}
      {pendingLoading&&<p className="hint" role="status">{t("cp.loading")}</p>}
      {pendingError&&<p className="error" role="alert">{pendingError}</p>}
      {!pending&&!pendingLoading&&!pendingError&&<p className="hint">{t("cp.empty")}</p>}
      {pending&&<>
        <p role="status"><strong>{t((`cp.state.${pending.state}`) as Key)}</strong> · {t("cp.saved",{n:pending.total,date:new Date(pending.created_at*1000).toLocaleString()})}</p>
        <p className="hint">{t("cp.version")} <code>{pending.version}</code></p>
        {!pending.valid&&pending.state==="queued"&&pending.outcome?.reason!=="cp.unreadable"&&<p className="warn" role="status">{t("cp.invalidated")}</p>}
        {pending.state==="queued"&&<p className="hint">{t("cp.timing")}</p>}
        {pending.outcome&&<p>{t("ci.results",{applied:pending.outcome.applied,failed:pending.outcome.failed,notRun:pending.outcome.not_run})}{pending.outcome.reason&&<> · {pending.outcome.reason.includes(".")?say({code:pending.outcome.reason}):t((`ci.reason.${pending.outcome.reason}`) as Key)}</>}</p>}
        <details><summary>{t("cp.scope",{n:pending.total})}</summary>
          {pending.rows.map(row=><p key={row.index}>{row.index} · {row.cookie.name} · {row.cookie.domain} · {row.cookie.path??"/"}{partitionScope(row.cookie)&&<> · {t("cm.partition")}: {partitionScope(row.cookie)}</>}{pending.outcome?.results.find(result=>result.index===row.index)&&<> · {t((`ci.result.${pending.outcome.results.find(result=>result.index===row.index)!.state}`) as Key)}</>}</p>)}
          {(pending.offset>0||pending.next_offset!==null)&&<div className="cookiePagination"><button disabled={busy||pendingLoading||pending.offset===0} onClick={()=>{void readPending(Math.max(0,pending.offset-100));}}>{t("activity.previous")}</button><button disabled={busy||pendingLoading||pending.next_offset===null} onClick={()=>{void readPending(pending.next_offset!);}}>{t("cm.nextPage")}</button></div>}
        </details>
        {(pending.state==="queued"||pending.state==="needs_review")&&<button disabled={busy||pendingLoading} onClick={()=>{void cancelPending();}}>{t("cp.cancel")}</button>}
      </>}
    </div>}
    {sharedQueue&&canWrite&&<div className="chips" role="group" aria-label={t("cp.delivery")}>
      <button aria-pressed={!deferred} disabled={busy||(!local&&!profile.running)} onClick={()=>{setDelivery("now");setPreview(null);setAck(false);setUnknown(false);}}>{t("cp.now")}</button>
      <button aria-pressed={deferred} disabled={busy||!closed} onClick={()=>{setDelivery("next_start");setPreview(null);setAck(false);setUnknown(false);}}>{t("cp.later")}</button>
    </div>}
    {deferred&&<p className="hint">{t(!closed?"cp.closeFirst":"cp.offline")}</p>}
    {pendingBlocks&&<p className="hint" role="status">{t("cp.exists")}</p>}
    {!deferred&&pending?.state==="queued"&&<p className="warn" role="status">{t("cp.queueRetained")}</p>}
    <div className="cookieImportHeader"><h3>{t("ci.title")}</h3><div><button disabled={busy||!canPrepare} onClick={()=>file.current?.click()}>{t("ci.file")}</button><button className="primary" disabled={busy||!canPrepare||!input.text.trim()} onClick={()=>{void prepare(0,true);}}>{t(preview?"ci.repreview":"ci.preview")}</button></div></div>
    <details className="cookieImportInput" open={!preview||editingInput} onToggle={e=>setEditingInput(e.currentTarget.open)}><summary>{t("ci.editInput")}</summary>
      <p className="hint">{t("ci.supported")}</p>
      <input ref={file} type="file" accept=".json,.txt,.cookies,text/plain,application/json" hidden onChange={async e=>{
        const chosen=e.target.files?.[0];e.target.value="";if(!chosen)return;
        if(chosen.size>10*1024*1024){setLocalError(t("ci.tooLarge"));return;}
        const epoch=generation.current;try{const text=await chosen.text();if(alive.current&&epoch===generation.current)edit({...input,text});}catch{setLocalError(t("ci.fileFailed"));}
      }}/>
      <label htmlFor="cookie-import-input">{t("ci.input")}</label>
      <textarea id="cookie-import-input" rows={5} spellCheck={false} value={input.text} disabled={busy||!canPrepare} onChange={e=>edit({...input,text:e.target.value})}/>
      <label htmlFor="cookie-import-target">{t("ci.target")}<input id="cookie-import-target" placeholder="https://example.test" value={input.target} disabled={busy||!canPrepare} onChange={e=>edit({...input,target:e.target.value})}/></label>
      <p className="hint">{t("ci.targetHint")}</p>
      {localError&&<p className="error" role="alert">{localError}</p>}
    </details>
    {preview&&<>
      <div className="cookieImportSummary" role="status"><strong>{t("ci.total",{n:preview.total})}</strong>
        {(["ready","needs_target","unsupported","duplicate","invalid"] as const).map(state=><span key={state}>{t(`ci.state.${state}`)} {preview.counts[state]??0}</span>)}
      </div>
      <p className="hint">{t(deferred?"cp.previewHint":"ci.masked")}</p>
      {!preview.capacity_ok&&<p className="warn">{t("ci.capacity")}</p>}
      {expired&&<p className="warn" role="status">{t("ci.expired")}</p>}
      <div className="cookieImportSelection"><button disabled={busy||!preview.ready.length} onClick={()=>{setSelected(new Set(preview.ready));setAck(false);}}>{t("ci.selectReady")}</button><button disabled={busy||!selected.size} onClick={()=>{setSelected(new Set());setAck(false);}}>{t("ci.clearSelection")}</button><span>{t("ci.chosen",{n:selected.size})}</span></div>
      <div className="cookieImportTable" tabIndex={0}><table className="grid"><thead><tr><th>{t("cm.select")}</th><th>{t("ci.source")}</th><th>{t("cm.domain")}</th><th>{t("col.name")}</th><th>{t("ci.disposition")}</th></tr></thead><tbody>
        {preview.rows.map(row=><tr key={row.index}><td><input type="checkbox" aria-label={t("ci.selectRow",{n:row.index})} disabled={busy||row.state!=="ready"} checked={selected.has(row.index)} onChange={e=>{setSelected(previous=>{const next=new Set(previous);if(e.target.checked)next.add(row.index);else next.delete(row.index);return next;});setAck(false);}}/></td><td>{row.index} · {row.format}<div className="hint">{t("ci.line",{n:row.line})}</div></td><td>{row.cookie.domain??"—"}<div className="hint">{row.cookie.path??"/"}{partitionScope(row.cookie)&&<> · {t("cm.partition")}: {partitionScope(row.cookie)}</>}</div></td><td>{row.cookie.name??"—"}<div className="hint">{row.cookie.expires?new Date(row.cookie.expires*1000).toLocaleString():t("cm.session")}</div></td><td>{t(`ci.state.${row.state}`)}{row.state==="ready"&&<div className="hint">{t(row.effect==="upsert"?"cp.upsert":row.effect==="add"?"ci.add":"ci.update")}</div>}{row.superseded_by&&<div className="hint">{t("ci.superseded",{n:row.superseded_by})}</div>}{row.code&&<div className="hint">{say({code:row.code})}</div>}</td></tr>)}
      </tbody></table></div>
      <div className="cookiePagination"><button disabled={busy||preview.offset===0} onClick={()=>{void prepare(Math.max(0,preview.offset-100));}}>{t("activity.previous")}</button><button disabled={busy||preview.next_offset===null} onClick={()=>{void prepare(preview.next_offset!);}}>{t("cm.nextPage")}</button></div>
      <label className="check"><input type="checkbox" checked={ack} disabled={busy||!selected.size||unknown||expired} onChange={e=>setAck(e.target.checked)}/>{t(deferred?"cp.confirm":"ci.confirm",{n:selected.size})}</label>
      <p className="hint">{t(deferred?"cp.timing":"ci.cancelMeaning")}</p>
      <button className="primary" disabled={busy||!canPrepare||!ack||!selected.size||unknown||expired} onClick={()=>{void apply();}}>{t(deferred?"cp.stage":"ci.apply",{n:selected.size})}</button>
    </>}
    {unknown&&<div className="verdict bad" role="status"><strong>{t(deferred?"cp.unknown":"ci.unknown")}</strong><button disabled={busy} onClick={()=>{if(deferred)void readPending();else onReview();}}>{t(deferred?"bar.refresh":"ci.inspect")}</button></div>}
    {result&&<div className={result.state==="applied"?"verdict good":"verdict bad"} role="status"><strong>{t(result.state==="applied"?"ci.complete":"ci.partial")}</strong><p>{t("ci.results",{applied:result.applied,failed:result.failed,notRun:result.not_run})}</p>{result.reason&&<p>{t((`ci.reason.${result.reason}`) as Key)}</p>}<button disabled={busy} onClick={onReview}>{t("ci.inspect")}</button><details><summary>{t("ci.rowResults")}</summary>{result.results.slice(resultOffset,resultOffset+100).map(row=><p key={row.index}>{row.index} · {t((`ci.result.${row.state}`) as Key)}</p>)}{result.results.length>100&&<div className="cookiePagination"><button disabled={resultOffset===0} onClick={()=>setResultOffset(n=>Math.max(0,n-100))}>{t("activity.previous")}</button><span>{resultOffset+1}–{Math.min(resultOffset+100,result.results.length)} / {result.results.length}</span><button disabled={resultOffset+100>=result.results.length} onClick={()=>setResultOffset(n=>n+100)}>{t("cm.nextPage")}</button></div>}</details></div>}
    {dialog}
  </section>;
}
