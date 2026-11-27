// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {currentMonitor} from "@tauri-apps/api/window";
import {api,type Profile,type MirrorStatus,type Refusal,type MirrorLayout,type MirrorBounds,type MirrorResult,type MirrorDistribution} from "../api";
import {useI18n} from "../i18n";
import {useProxyDialog} from "../proxyDialog";
import {useAsk} from "./Ask";
import {Icon,IconButton} from "./Icon";

export function MirrorStart({profiles,current,onStatus,onClose,onStarted}:{profiles:Profile[];current:MirrorStatus|null;onStatus:(s:MirrorStatus)=>void;onClose:()=>void;onStarted:()=>void}){
  const {t,say}=useI18n();const [consent,setConsent]=useState(false);const [typing,setTyping]=useState(current?.typing??false);
  const [busy,setBusy]=useState(false);const [error,setError]=useState<string|null>(null);const [refused,setRefused]=useState<Refusal[]>([]);
  const [finished,setFinished]=useState(false);
  const dialog=useProxyDialog(()=>{if(!busy)onClose();});
  const alive=useRef(true);useEffect(()=>{alive.current=true;return()=>{alive.current=false;};},[]);
  const start=async()=>{
    if(busy||!consent)return;setBusy(true);setError(null);
    try{
      const result=await api.mirrorStart(profiles.map(p=>p.id),typing,consent);
      onStatus(result.status);onStarted();
      if(alive.current){setRefused(result.refused);setFinished(true);if(!result.refused.length)onClose();}
    }catch(e){if(alive.current)setError(say(e));}
    finally{if(alive.current)setBusy(false);}
  };
  return <div className="scrim"><div ref={dialog} className="modal mirrorStart" role="dialog" aria-modal="true" aria-labelledby="mirror-start-title">
    <div className="modalHead"><div><h2 id="mirror-start-title">{t("mx.startTitle")}</h2><p className="hint">{t("mx.startHint")}</p></div><div className="spacer"/><IconButton icon="close" label={t("ui.close")} disabled={busy} onClick={onClose}/></div>
    <div className="modalBody">
      <ul className="mirrorRoster">{profiles.map(p=><li key={p.id}><Icon name="laptop" size={15}/><span>{p.name}</span><span className="muted small">{t(p.running?"mx.alreadyOpen":"mx.willOpen")}</span></li>)}</ul>
      <div className="mirrorCaution"><Icon name="alert"/><p>{t("mx.cdpHint")}</p></div>
      <label className="mirrorCheck"><input type="checkbox" checked={typing} disabled={busy||!!current?.active} onChange={e=>setTyping(e.target.checked)}/>{t("mx.typing")}</label>
      <p className="hint">{t("mx.typingHint")}</p>
      <label className="mirrorCheck"><input id="mirror-consent" type="checkbox" checked={consent} disabled={busy} onChange={e=>setConsent(e.target.checked)}/>{t("mx.consent")}</label>
      {error&&<p className="error" role="alert">{error}</p>}
      {busy&&<p className="hint" role="status">{t("mx.startProgress",{done:current?.members.filter(m=>profiles.some(p=>p.id===m.profile_id)&&m.connected).length??0,total:profiles.length})}</p>}
      {refused.length>0&&<div className="mirrorRefusals" role="status"><h3>{t("mx.partial",{n:refused.length})}</h3>{refused.map(r=><p key={r.id}><strong>{profiles.find(p=>p.id===r.id)?.name??t("mx.unavailable")}</strong> · {say({code:r.code??(r.reason==="open_without_cdp"?"mir.openWithoutCdp":r.reason),message:t("mir.launchFailed")})}</p>)}</div>}
    </div>
    <div className="modalFoot"><button disabled={busy} onClick={onClose}>{t(finished?"ui.done":"ui.cancel")}</button><div className="spacer"/>{busy&&<button onClick={()=>void api.mirrorStop().catch(e=>setError(say(e)))}>{t("mx.stopStart")}</button>}<button className="primary" disabled={busy||!consent||profiles.length<2||profiles.length>16||profiles.some(p=>p.origin!=="local")} onClick={()=>void start()}>{t(busy?"mx.starting":finished?"mx.retryStart":"mx.startTitle")}</button></div>
  </div></div>;
}

export function MirrorWorkspace({status,unavailable,onStatus,onRefresh}:{status:MirrorStatus;unavailable:string|null;onStatus:(s:MirrorStatus|null)=>void;onRefresh:()=>void}){
  const {t,say}=useI18n();const {ask,dialog:confirmation}=useAsk();
  const [open,setOpen]=useState(false);const [tab,setTab]=useState<"members"|"layout"|"text">("members");
  const [busy,setBusy]=useState(false);const [error,setError]=useState<string|null>(null);
  const [mode,setMode]=useState("grid");const [plan,setPlan]=useState<MirrorLayout|null>(null);const [area,setArea]=useState<MirrorBounds|null>(null);
  const [results,setResults]=useState<MirrorResult[]>([]);
  const [sent,setSent]=useState<Set<string>>(new Set());
  const [selector,setSelector]=useState("");const [texts,setTexts]=useState<Record<string,string>>({});
  const [checked,setChecked]=useState<Record<string,boolean>>({});
  const [preview,setPreview]=useState<MirrorDistribution|null>(null);
  const [receipt,setReceipt]=useState<{params:Record<string,unknown>;id:string}|null>(null);
  const saved=useRef(status);saved.current=status;const alive=useRef(true);
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;};},[]);
  const close=async()=>{
    if(busy)return;
    if(Object.values(texts).some(Boolean)&&await ask({title:t("mx.discardTitle"),detail:t("mx.discardHint"),confirmLabel:t("ui.close")})===null)return;
    setOpen(false);setTexts({});setChecked({});setPreview(null);setReceipt(null);setError(null);setResults([]);setSent(new Set());setPlan(null);
  };
  const modal=useProxyDialog(()=>{if(open)void close();},open);
  const ready=status.members.filter(m=>m.state==="ready"&&m.connected);
  const successful=sent;
  const inputItems=ready.filter(m=>(checked[m.profile_id]??true)&&!successful.has(m.profile_id)).map(m=>({profile_id:m.profile_id,text:texts[m.profile_id]??""}));
  const canPrepare=inputItems.length>0&&inputItems.every(i=>new TextEncoder().encode(i.text).length<=4096&&!!i.text)&&!!selector.trim();
  const stale=!!preview&&preview.revision!==status.revision;
  const mutate=async(action:string,extra:Record<string,unknown>={})=>{
    if(busy)return;setBusy(true);setError(null);setPreview(null);setReceipt(null);setResults([]);
    try{const next=await api.mirrorAction<MirrorStatus>("configure",{action,revision:saved.current.revision,...extra});onStatus(next.active?next:null);}
    catch(e){setError(say(e));}finally{if(alive.current)setBusy(false);}
  };
  const stop=async()=>{
    if(await ask({title:t("mx.stopTitle"),detail:t("mx.stopHint"),confirmLabel:t("mx.stop")})===null)return;
    setBusy(true);try{await api.mirrorStop();onStatus(null);}catch(e){setError(say(e));}finally{if(alive.current)setBusy(false);}
  };
  const layout=async(apply:boolean)=>{
    if(busy)return;setBusy(true);setError(null);
    try{
      if(!apply){
        const monitor=await currentMonitor();if(!monitor)throw {code:"mir.monitor"};
        const pos=monitor.workArea.position.toLogical(monitor.scaleFactor),size=monitor.workArea.size.toLogical(monitor.scaleFactor);
        const next={left:Math.round(pos.x),top:Math.round(pos.y),width:Math.floor(size.width),height:Math.floor(size.height)};
        setArea(next);setResults([]);setPlan(await api.mirrorAction<MirrorLayout>("layout",{mode,area:next,revision:saved.current.revision}));
      }else if(plan&&area){
        const result=await api.mirrorAction<{results:MirrorResult[]}>("layout",{mode,area,revision:plan.revision,apply:true});
        setResults(result.results);setPlan(null);
      }
    }catch(e){setError(say(e));}finally{if(alive.current)setBusy(false);}
  };
  const prepare=async()=>{
    if(busy||!canPrepare)return;setBusy(true);setError(null);setPreview(null);setReceipt(null);
    try{
      let version=saved.current;
      if(!version.paused){version=await api.mirrorAction<MirrorStatus>("configure",{action:"pause",on:true,revision:version.revision});onStatus(version);}
      const pending=version.members.reduce((n,m)=>n+m.pending,0);if(pending)throw {code:"mir.drain"};
      const params={selector:selector.trim(),items:inputItems,revision:version.revision};
      const value=await api.mirrorAction<MirrorDistribution>("distribute",params);setPreview(value);setReceipt({params,id:crypto.randomUUID()});
    }catch(e){setError(say(e));}finally{if(alive.current)setBusy(false);}
  };
  const send=async()=>{
    if(busy||!receipt||stale)return;
    if(await ask({title:t("mx.sendTitle"),detail:t("mx.sendConfirm",{n:preview?.results.length??0}),confirmLabel:t("mx.send")})===null)return;
    setBusy(true);setError(null);
    try{const value=await api.mirrorAction<MirrorDistribution>("distribute",{...receipt.params,request_id:receipt.id,apply:true});setResults(value.results);setSent(old=>new Set([...old,...value.results.filter(r=>r.ok||r.code==="mir.review").map(r=>r.profile_id)]));setPreview(null);setReceipt(null);}
    catch(e){setError(say(e));}
    finally{if(alive.current)setBusy(false);}
  };
  const changeText=(id:string,value:string)=>{setTexts(old=>({...old,[id]:value}));setPreview(null);setReceipt(null);};
  const outcome=(rows:MirrorResult[])=> <div className="mirrorOutcome" role="status"><strong>{t("mx.results",{ok:rows.filter(r=>r.ok).length,bad:rows.filter(r=>!r.ok).length})}</strong>{rows.map(r=><p key={r.profile_id}><span>{status.members.find(m=>m.profile_id===r.profile_id)?.name??t("mx.unavailable")}</span><span className={r.ok?"":"warn"}>{r.ok?t("mx.success"):say({code:r.code,message:t("mir.actionFailed")})}</span></p>)}</div>;
  return <>{confirmation}<section className="mirrorBanner" aria-label={t("mx.workspace")}>
    <Icon name="people" size={18}/><div><strong>{t(status.paused?"mx.pausedSummary":"mx.connectedSummary",{n:ready.length,total:status.members.length})}</strong><span>{t("mx.completed",{n:status.mirrored})}</span></div><div className="spacer"/>
    {unavailable&&<span className="warn" role="status">{t("mx.statusUnknown")}</span>}
    <button onClick={()=>setOpen(true)}>{t("mx.workspace")}</button><button disabled={busy} onClick={()=>void stop()}>{t("mx.stop")}</button>
  </section>
  {open&&<div className="scrim"><div ref={modal} className="modal mirrorWorkspace" role="dialog" aria-modal="true" aria-labelledby="mirror-workspace-title">
    <div className="modalHead"><div><h2 id="mirror-workspace-title">{t("mx.workspace")}</h2><p className="hint">{t("mx.workspaceHint")}</p></div><div className="spacer"/><IconButton icon="close" label={t("ui.close")} disabled={busy} onClick={()=>void close()}/></div>
    <div className="mirrorWorkspaceBar"><div className="segmented" aria-label={t("mx.tools")}>{(["members","layout","text"] as const).map(value=><button key={value} aria-pressed={tab===value} disabled={busy} onClick={()=>{setTab(value);setError(null);setResults([]);}}>{t(("mx.tab."+value) as never)}</button>)}</div><div className="spacer"/><button disabled={busy||!!unavailable} onClick={()=>void mutate("pause",{on:!status.paused})}>{t(status.paused?"mx.resume":"mx.pause")}</button></div>
    <div className="modalBody">
      {unavailable&&<div className="notice" role="alert"><span>{t("mx.statusUnknown")}</span><button onClick={onRefresh}>{t("ux.retry")}</button></div>}
      <fieldset disabled={busy||!!unavailable} className="mirrorFields">
      {tab==="members"&&<>
        <label className="mirrorCheck"><input type="checkbox" checked={status.typing} onChange={e=>void mutate("typing",{on:e.target.checked})}/>{t("mx.typing")}</label><p className="hint">{t("mx.typingHint")}</p>
        <div className="mirrorMemberList">{status.members.map(m=><article className="mirrorMember" key={m.profile_id}><div><strong>{m.name}</strong><span className={"mirrorState "+(m.state==="ready"?"":"warn")}>{t(("mx.state."+m.state) as never)}</span></div><p className="small muted">{t("mx.memberCounts",{pending:m.pending,ok:m.delivered,bad:m.failed})}</p>
          {m.error&&<p className="hint warn">{say({code:m.error,message:t("mir.connection")})}</p>}
          {m.targets.length>1&&<label>{t("mx.target")}<select aria-label={t("mx.targetFor",{name:m.name})} value={m.target} onChange={e=>void mutate("target",{profile_id:m.profile_id,target:e.target.value})}>{m.targets.map((p,i)=><option key={p.id} value={p.id}>{p.title||t("mx.pageN",{n:i+1})}</option>)}</select></label>}
          <div className="row">{(!m.connected||m.error)&&<button onClick={async()=>{
            if(await ask({title:t("mx.reconnectTitle"),detail:t("mx.reconnectHint"),confirmLabel:t("mx.reconnect")})===null)return;
            setBusy(true);setError(null);try{const ids=[...new Set([m.profile_id,...status.members.filter(x=>x.profile_id!==m.profile_id).map(x=>x.profile_id)])];const result=await api.mirrorStart(ids,status.typing,true,m.profile_id);onStatus(result.status);if(result.refused.length)setError(result.refused.map(r=>say({code:r.code,message:t("mir.launchFailed")})).join(" "));}catch(e){setError(say(e));}finally{setBusy(false);}
          }}>{t("mx.reconnect")}</button>}<button className="ghost" onClick={async()=>{if(await ask({title:t("mx.removeTitle"),detail:t("mx.removeHint"),confirmLabel:t("mx.remove")})!==null)void mutate("remove",{profile_id:m.profile_id});}}>{t("mx.remove")}</button></div>
        </article>)}</div><p className="mirrorFootnote">{t("mx.cdpAfterStop")}</p>
      </>}
      {tab==="layout"&&<>
        <h3>{t("mx.layoutTitle")}</h3><p className="hint">{t("mx.layoutHint")}</p>
        <label htmlFor="mirror-layout-mode">{t("mx.layoutMode")}</label><select id="mirror-layout-mode" value={mode} onChange={e=>{setMode(e.target.value);setPlan(null);setResults([]);}}><option value="grid">{t("mx.grid")}</option><option value="columns">{t("mx.columns")}</option></select>
        <div className="mirrorActionRow"><button disabled={!ready.length} onClick={()=>void layout(false)}>{t("mx.layoutPreview")}</button></div>
        {plan&&<><p className="hint">{t("mx.area",{w:area?.width??0,h:area?.height??0})}</p><div className="mirrorLayoutPreview" aria-label={t("mx.layoutPreview")}>{plan.items.map((item,i)=><div key={item.profile_id}><strong>{i+1} · {status.members.find(m=>m.profile_id===item.profile_id)?.name}</strong><span className="mono">{item.bounds.width} × {item.bounds.height} · ({item.bounds.left}, {item.bounds.top})</span></div>)}</div><button className="primary" disabled={plan.revision!==status.revision} onClick={()=>void layout(true)}>{t("mx.layoutApply")}</button>{plan.revision!==status.revision&&<p className="warn" role="status">{t("mir.changed")}</p>}</>}
        {results.length>0&&outcome(results)}
      </>}
      {tab==="text"&&<>
        <h3>{t("mx.textTitle")}</h3><p className="hint">{t("mx.textHint")}</p>
        <label htmlFor="mirror-selector">{t("mx.selector")}</label><input id="mirror-selector" value={selector} maxLength={256} autoComplete="off" spellCheck={false} placeholder="#account" disabled={!!receipt} onChange={e=>{setSelector(e.target.value);setPreview(null);}}/>
        <div className="mirrorTextRows">{ready.map(m=><label key={m.profile_id} className="mirrorTextRow"><input type="checkbox" aria-label={t("mx.sendTo",{name:m.name})} checked={checked[m.profile_id]??true} disabled={successful.has(m.profile_id)||!!receipt} onChange={e=>{setChecked(old=>({...old,[m.profile_id]:e.target.checked}));setPreview(null);}}/><span>{m.name}</span><input aria-label={t("mx.textFor",{name:m.name})} type="password" autoComplete="off" spellCheck={false} maxLength={4096} value={texts[m.profile_id]??""} disabled={successful.has(m.profile_id)||!!receipt} onChange={e=>changeText(m.profile_id,e.target.value)}/></label>)}</div>
        {!ready.length&&<p className="empty">{t("mx.noReady")}</p>}
        <div className="mirrorActionRow"><button disabled={!canPrepare||!!receipt} onClick={()=>void prepare()}>{t(results.length?"mx.retryRemaining":"mx.previewText")}</button>{receipt&&<button onClick={()=>{setPreview(null);setReceipt(null);}}>{t("mx.editText")}</button>}{preview&&!stale&&preview.results.every(r=>r.ok)&&<button className="primary" onClick={()=>void send()}>{t("mx.send")}</button>}</div>
        {preview&&<>{outcome(preview.results)}<p className="hint">{t("mx.previewOnly")}</p></>}
        {stale&&<p className="warn" role="status">{t("mir.changed")}</p>}
        {results.length>0&&outcome(results)}
        {receipt&&error&&<button onClick={()=>void send()}>{t("mx.retryReceipt")}</button>}
      </>}
      </fieldset>
      {busy&&<div className="mirrorProgress" role="status"><span>{t("mx.working")}</span><button onClick={()=>void api.mirrorAction("configure",{action:"cancel"}).catch(e=>setError(say(e)))}>{t("mx.cancelPending")}</button></div>}
      {error&&<p className="error" role="alert">{error}</p>}
    </div>
    <div className="modalFoot"><p className="hint">{t(status.paused?"mx.isPaused":"mx.isRunning")}</p><div className="spacer"/><button disabled={busy} onClick={()=>void close()}>{t("ui.close")}</button></div>
  </div></div>}</>;
}
