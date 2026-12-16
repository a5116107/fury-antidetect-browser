// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type CookieData, type CookieRecord, type CookieOperation, type CookieResult, type CookieInput, type Profile } from "../api";
import { useI18n, type Key } from "../i18n";
import { CookieImport } from "./CookieImport";
import { CookieExport } from "./CookieExport";
import { useProxyDialog } from "../proxyDialog";
import { useAsk } from "./Ask";
import { SiteActivity } from "./SiteActivity";
import { SiteCleanup } from "./SiteCleanup";
import { cookiePartitionScope } from "../cookieScope";

type Editor = { original:CookieRecord|null; cookie:CookieData; expiry:string; partition:string };

export function Cookies({ profile, onClose, onStart }: {profile:Profile;onClose:()=>void;onStart:()=>Promise<void>}) {
  const { t, say } = useI18n();
  const { ask, cancel: cancelAsk, dialog } = useAsk();
  const [tab,setTab] = useState<"manage"|"transfer"|"activity"|"cleanup">("manage");
  const [cleanupSource,setCleanupSource]=useState<{scope:string;origin:string}|null>(null);
  const [transferMode,setTransferMode]=useState<"import"|"export">("import");
  const [importDirty,setImportDirty]=useState(false);
  const [importInput,setImportInput]=useState<CookieInput>({text:"",target:""});
  const [busy,setBusy] = useState(false);
  const [error,setError] = useState<string|null>(null);
  const [note,setNote] = useState<string|null>(null);
  const [request,setRequest] = useState<string|null>(null);
  const [progress,setProgress] = useState<{stage:string;can_cancel:boolean;cancel_requested:boolean}|null>(null);
  const [data,setData] = useState<CookieResult|null>(null);
  const [query,setQuery] = useState("");
  const [domain,setDomain] = useState("");
  const [session,setSession] = useState("");
  const [selected,setSelected] = useState<Set<string>>(new Set());
  const [values,setValues] = useState<Record<string,string>>({});
  const [editor,setEditor] = useState<Editor|null>(null);
  const alive = useRef(true), working = useRef(false), generation = useRef(0);
  const local = profile.origin === "local";
  const canReadValue = local || (["view","launch","export_cookies"] as const).every(permission=>profile.permissions.includes(permission));
  const canReadActivity = local || (["view","launch","read_site_activity"] as const).every(permission=>profile.permissions.includes(permission));
  const canRead = canReadActivity || canReadValue;
  const canClean = local || (["view","launch","manage_site_data"] as const).every(permission=>profile.permissions.includes(permission));
  const canWrite = canReadValue && (local || profile.permissions.includes("manage_site_data"));
  const needsStart = !local && !profile.running;
  const cleanupScope = JSON.stringify([profile.id,profile.origin,profile.overrides?.core_version,needsStart,canClean,canReadActivity]);
  const activeRecords = data?.records ?? [];
  const chosen = activeRecords.filter(row=>selected.has(row.id));
  const writable = canWrite && !needsStart && data?.can_modify===true;
  const editorScope = editor ? cookiePartitionScope({partition:editor.cookie.partition}) : "";
  const close = async () => {
    if (working.current) return;
    if ((editor || importInput.text.trim()) && await ask({title:t("cm.unsaved"),confirmLabel:t("ux.draftDiscard"),danger:true})===null) return;
    onClose();
  };
  const discardImport=async()=>{
    if(importDirty){
      if(await ask({title:t("cm.unsaved"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return false;
      setImportInput({text:"",target:""});setImportDirty(false);
    }
    return true;
  };
  const changeTab=async(next:typeof tab)=>{
    if(next===tab||!await discardImport())return;
    setCleanupSource(null);setTab(next);
  };
  const changeTransfer=async(next:typeof transferMode)=>{if(next!==transferMode&&await discardImport())setTransferMode(next);};
  const root = useProxyDialog(()=>{void close();});
  useLayoutEffect(()=>{
    setImportInput(previous=>previous.text||previous.target?{text:"",target:""}:previous);
    setImportDirty(false);
  },[profile.id,profile.origin,canWrite]);
  useLayoutEffect(()=>{
    // Invalidate the previous grant before paint, even if access is later restored.
    alive.current=true;
    cancelAsk();
    setValues({});setSelected(new Set());setEditor(null);
    setNote(null);setError(null);setRequest(null);setProgress(null);
    if(!canRead||needsStart){setData(null);setDomain("");setQuery("");}
    return()=>{alive.current=false;generation.current++;};
  },[profile.id,profile.origin,canReadValue,canWrite,canRead,needsStart,cancelAsk]);
  useLayoutEffect(()=>{
    // A manage-only grant can change without changing either Cookie permission.
    if(tab!=="cleanup")return;
    setCleanupSource(source=>source?.scope===cleanupScope?source:null);
    generation.current++;setError(null);setNote(null);setRequest(null);setProgress(null);
  },[tab,cleanupScope]);
  useEffect(()=>{
    if (!request) return;
    const epoch=generation.current;
    let current=true, timer:ReturnType<typeof setTimeout>|undefined;
    const active=()=>current&&epoch===generation.current;
    const poll=async()=>{
      try { const response=await api.cookieOperation(profile.id,request,false,profile.origin);
        if(active() && response.active && response.operation)setProgress(response.operation);
      } catch(e){if(active())setError(say(e));}
      if(active())timer=setTimeout(()=>{void poll();},500);
    };
    void poll();return()=>{current=false;clearTimeout(timer);};
  },[request,profile.id,profile.origin,say]);
  async function perform<T>(operation:(requestId:string)=>Promise<T>):Promise<T|undefined> {
    if(working.current)return;
    working.current=true;setBusy(true);setError(null);setNote(null);
    const epoch=generation.current,id=crypto.randomUUID();setRequest(id);setProgress(null);
    try {return await operation(id);} catch(e){if(epoch===generation.current)setError(say(e));}
    finally {working.current=false;if(alive.current){setBusy(false);setRequest(null);setProgress(null);}}
  }
  async function manage(operation:CookieOperation) {
    if(!alive.current || !canRead || needsStart)return;
    const epoch=generation.current;
    const result=await perform(id=>api.manageCookies(profile.id,profile.origin,id,operation));
    if(epoch===generation.current)return result;
  }
  async function load(cursor?:string|null) {
    const result=await manage({action:"list",query,domain:domain||null,session:session===""?null:session==="session",cursor:cursor??null,limit:100});
    if(result){setData(result);setSelected(new Set());setValues({});}
  }
  async function refreshAfterWrite(message:Key) {
    const epoch=generation.current;
    await load();
    if(epoch===generation.current)setNote(t(message));
  }
  const readValue=(row:CookieRecord)=>manage({action:"get",id:row.id,revision:row.revision,reveal:true});
  useEffect(()=>{
    if(tab!=="manage" || !canRead || needsStart || editor || (!data && !profile.running))return;
    let timer:ReturnType<typeof setTimeout>;
    const read=()=>{if(working.current){timer=setTimeout(read,120);return;}void load();};
    timer=setTimeout(read,250);return()=>clearTimeout(timer);
  // Search inputs own this read. Operation state must not trigger an IPC loop.
  },[query,domain,session,tab,canRead,needsStart,profile.running]);
  const openEditor=async(row?:CookieRecord)=>{
    if(!row){setEditor({original:null,cookie:{name:"",value:"",domain:domain||"",path:"/",secure:true,httpOnly:true,sameSite:"Lax"},expiry:"",partition:""});return;}
    const result=await readValue(row);
    if(result?.record){const cookie=result.record.cookie;
      if(typeof cookie.value!=="string"){setError(t("ck.partitionUnknown"));return;}
      setEditor({original:result.record,cookie:{...cookie},expiry:result.record.session?"":String(cookie.expires??""),partition:cookie.partitionKey?JSON.stringify(cookie.partitionKey,null,2):""});
    }
  };
  const save=async()=>{
    if(!editor)return;
    let cookie:CookieData;
    try {
      cookie={...editor.cookie};delete cookie.session;delete cookie.partitionKeyOpaque;
      if(cookie.sameSite==="")delete cookie.sameSite;
      if(editor.expiry.trim()){const expiry=Number(editor.expiry);if(!Number.isFinite(expiry))throw new Error(t("ck.invalidExpiry"));cookie.expires=expiry;}else delete cookie.expires;
      if(editor.partition.trim())cookie.partitionKey=JSON.parse(editor.partition);else delete cookie.partitionKey;
    }catch{setError(t("ck.invalid"));return;}
    const original=editor.original;
    if(original && ((["name","domain","path"] as const).some(key=>cookie[key]!==original.cookie[key]) || JSON.stringify(cookie.partitionKey)!==JSON.stringify(original.cookie.partitionKey))){
      if(await ask({title:t("cm.changeKey"),detail:t("cm.changeKeyDetail"),confirmLabel:t("ui.save")})===null)return;
    }
    const result=await manage(original?{action:"update",id:original.id,revision:original.revision,cookie}:{action:"create",cookie});
    if(result){
      if(result.state==="applied"){setEditor(null);await refreshAfterWrite("cm.applied");}
      else setError(t((`cm.${result.state??"needs_review"}`) as Key));
    }
  };
  const remove=async(rows:CookieRecord[])=>{
    if(!rows.length)return;
    const detail=rows.slice(0,12).map(({cookie})=>[cookie.name,cookie.domain,cookie.path,cookiePartitionScope(cookie)].filter(Boolean).join(" · ")).join("\n");
    if(await ask({title:t("cm.confirmDelete",{n:rows.length}),detail:detail+"\n"+t("cm.sharedDomain"),confirmLabel:t("ui.delete"),danger:true})===null)return;
    const result=await manage({action:"delete",targets:rows.map(({id,revision})=>({id,revision}))});
    if(result)await refreshAfterWrite(result.state==="applied"?"cm.applied":"cm.needs_review");
  };
  const reveal=async(row:CookieRecord)=>{
    if(row.id in values){setValues(previous=>{const next={...previous};delete next[row.id];return next;});return;}
    const result=await readValue(row);
    if(result?.record)setValues(previous=>({...previous,[row.id]:typeof result.record!.cookie.value==="string"?result.record!.cookie.value:JSON.stringify(result.record!.cookie.value)}));
  };
  const setDraft=(key:keyof CookieData,value:unknown)=>setEditor(previous=>previous?{...previous,cookie:{...previous.cookie,[key]:value}}:previous);
  return <><div className="scrim" onMouseDown={event=>{if(event.target===event.currentTarget)void close();}}>
    <div ref={root} className="modal cookieWorkspace" role="dialog" aria-modal="true" aria-labelledby="ck-title" aria-busy={busy}>
      <div className="modalHead"><div><h2 id="ck-title">{t("activity.title",{name:profile.name})}</h2><p className="hint">{t(tab==="activity"?"activity.readOnly":tab==="transfer"&&transferMode==="import"?"cp.workspaceHint":"ck.opens")}</p></div><button disabled={busy} onClick={()=>{void close();}}>{t("ui.close")}</button></div>
      <div className="tabs" role="tablist" aria-label={t("cm.manage")}>
        <button role="tab" aria-selected={tab==="manage"} onClick={()=>{void changeTab("manage");}} disabled={busy||!!editor}>{t("cm.manage")}</button>
        <button role="tab" aria-selected={tab==="transfer"} onClick={()=>{void changeTab("transfer");}} disabled={busy||!!editor}>{t("cm.transfer")}</button>
        <button role="tab" aria-selected={tab==="activity"} onClick={()=>{void changeTab("activity");}} disabled={busy||!!editor}>{t("activity.sites")}</button>
        <button role="tab" aria-selected={tab==="cleanup"} onClick={()=>{void changeTab("cleanup");}} disabled={busy||!!editor}>{t("sc.title")}</button>
      </div>
      <div className="cookieNotices">
        {needsStart&&tab!=="activity"&&!(tab==="transfer"&&transferMode==="import")&&<div className="cookieStart"><span>{t("ck.teamStart")}</span><button disabled={busy||!(tab==="cleanup"?canClean:canReadValue)} onClick={()=>{void perform(()=>onStart());}}>{t("row.open")}</button></div>}
        {!canWrite&&(tab==="manage"||(tab==="transfer"&&transferMode==="import"))&&<p className="hint">{t("err.denied",{perm:t("perm.manage_site_data")})}</p>}
        {request&&<div role="status" aria-live="polite">{t((`${tab==="cleanup"?"sc":"ck"}.phase.${progress?.stage??"preparing"}`) as Key)} {progress?.cancel_requested&&t("ck.cancelling")}
          {progress?.can_cancel&&<button disabled={progress.cancel_requested} onClick={async()=>{
            const epoch=generation.current;
            try{const result=await api.cookieOperation(profile.id,request,true,profile.origin);if(epoch===generation.current&&result.operation)setProgress(result.operation);}
            catch(e){if(epoch===generation.current)setError(say(e));}
          }}>{t("ck.cancel")}</button>}
        </div>}
        {error&&<p className="error" role="alert">{error}</p>}{note&&<p role="status">{note}</p>}
      </div>
      {tab==="cleanup"?<div className="cookieTransfer"><SiteCleanup key={cleanupScope} profile={profile} canManage={canClean} initialOrigin={cleanupSource?.scope===cleanupScope?cleanupSource.origin:""} busy={busy} perform={perform}/></div>:tab==="activity" ? <SiteActivity profile={profile} onCookies={host=>{setDomain("");setQuery(host);setTab("manage");}} onClean={origin=>{setCleanupSource({scope:cleanupScope,origin});setTab("cleanup");}}/> : tab==="manage" ? <>
        {editor ? <form className="cookieEditor" onSubmit={event=>{event.preventDefault();void save();}}>
          <div className="cookieEditorTitle"><h3>{t(editor.original?"cm.edit":"cm.add")}</h3><span className="hint">{t("cm.editorHint")}</span></div>
          {editorScope&&<p className="hint">{t("cm.partition")}: {editorScope}</p>}
          <div className="cookieFields">
            <label>{t("col.name")}<input autoFocus required value={editor.cookie.name} disabled={busy} onChange={e=>setDraft("name",e.target.value)}/></label>
            <label>{t("cm.domain")}<input required value={editor.cookie.domain} disabled={busy} onChange={e=>setDraft("domain",e.target.value)} placeholder="example.com"/></label>
            <label>{t("cm.path")}<input required value={editor.cookie.path} disabled={busy} onChange={e=>setDraft("path",e.target.value)}/></label>
            <label>{t("cm.expiry")}<input inputMode="decimal" disabled={busy} value={editor.expiry} placeholder={t("cm.session")} onChange={e=>setEditor({...editor,expiry:e.target.value})}/></label>
          </div>
          <div className="cookieValueEdit"><label htmlFor="cm-value">{t("cm.value")}</label><textarea id="cm-value" rows={3} value={String(editor.cookie.value??"")} disabled={busy} spellCheck={false} onChange={e=>setDraft("value",e.target.value)}/></div>
          <div className="cookieFlags"><label><input type="checkbox" checked={editor.cookie.secure===true} disabled={busy} onChange={e=>setDraft("secure",e.target.checked)}/>Secure</label><label><input type="checkbox" checked={editor.cookie.httpOnly===true} disabled={busy} onChange={e=>setDraft("httpOnly",e.target.checked)}/>HttpOnly</label>
            <label>SameSite<select value={editor.cookie.sameSite??""} disabled={busy} onChange={e=>setDraft("sameSite",e.target.value)}><option value="">{t("cm.default")}</option><option>Lax</option><option>Strict</option><option>None</option></select></label></div>
          <details><summary>{t("cm.partition")}</summary><textarea aria-label={t("cm.partition")} rows={3} disabled={busy} spellCheck={false} placeholder={'{"topLevelSite":"https://example.com","hasCrossSiteAncestor":false}'} value={editor.partition} onChange={e=>setEditor({...editor,partition:e.target.value})}/></details>
          <div className="cookieEditorActions"><button type="button" disabled={busy} onClick={()=>setEditor(null)}>{t("ui.cancel")}</button><button type="submit" className="primary" disabled={busy||!writable}>{t("ui.save")}</button></div>
        </form> : <>
          <div className="cookieToolbar"><input aria-label={t("cm.search")} placeholder={t("cm.search")} value={query} disabled={busy} onChange={e=>setQuery(e.target.value)}/>
            <select aria-label={t("cm.domain")} value={domain} disabled={busy} onChange={e=>setDomain(e.target.value)}><option value="">{t("cm.allSites")}</option>{Object.entries(data?.domains??{}).map(([host,count])=><option key={host} value={host}>{host} ({count})</option>)}</select>
            <select aria-label={t("cm.expiry")} value={session} disabled={busy} onChange={e=>setSession(e.target.value)}><option value="">{t("cm.allTypes")}</option><option value="session">{t("cm.session")}</option><option value="persistent">{t("cm.persistent")}</option></select>
            <button disabled={busy||!canRead||needsStart} onClick={()=>{void load();}}>{t("bar.refresh")}</button><button className="primary" disabled={busy||!writable} onClick={()=>{void openEditor();}}>{t("cm.add")}</button>
          </div>
          {data?.complete===false&&<p className="cookieScope hint">{t("ck.defaultScope")}</p>}
          <div className="cookieCount"><span>{t("cm.count",{n:data?.total??0})}</span><div className="cookieRowActions"><button disabled={busy||!canReadValue||!chosen.length} onClick={()=>{setTransferMode("export");setTab("transfer");}}>{t("ce.exportSelected",{n:chosen.length})}</button><button className="danger" disabled={busy||!writable||!chosen.length||chosen.some(row=>!row.editable)} onClick={()=>{void remove(chosen);}}>{t("cm.deleteSelected",{n:chosen.length})}</button></div></div>
          <div className="tableWrap cookieTable"><table className="grid"><thead><tr><th><input type="checkbox" aria-label={t("cm.selectPage")} checked={!!activeRecords.length&&selected.size===activeRecords.length} disabled={busy||!activeRecords.length} onChange={e=>setSelected(e.target.checked?new Set(activeRecords.map(row=>row.id)):new Set())}/></th><th>{t("col.name")} / {t("cm.domain")}</th><th>{t("cm.value")}</th><th>{t("cm.path")} / {t("cm.expiry")}</th><th>{t("cm.actions")}</th></tr></thead>
            <tbody>{activeRecords.map(row=>{
              const scope=cookiePartitionScope(row.cookie);
              return <tr key={row.id} data-cookie-id={row.id}>
              <td><input type="checkbox" aria-label={`${t("cm.select")} ${row.cookie.name} ${row.cookie.domain} ${row.cookie.path}${scope?" · "+scope:""}`} checked={selected.has(row.id)} disabled={busy} onChange={e=>setSelected(previous=>{const next=new Set(previous);if(e.target.checked)next.add(row.id);else next.delete(row.id);return next;})}/></td>
              <td><strong>{row.cookie.name}</strong><div className="hint">{row.cookie.domain}</div><div className="hint">{scope||(!row.editable?t("ck.partitionUnknown"):"")}</div></td>
              <td><div className="cookieValue">{values[row.id]??"••••••••"}</div><button disabled={busy||!canReadValue} onClick={()=>{void reveal(row);}}>{t(row.id in values?"cm.hide":"cm.show")}</button></td>
              <td><code>{row.cookie.path}</code><div className="hint">{row.session?t("cm.session"):new Date((row.cookie.expires??0)*1000).toLocaleString()}</div><div className="hint">{[row.cookie.secure?"Secure":"",row.cookie.httpOnly?"HttpOnly":"",row.cookie.sameSite??""].filter(Boolean).join(" · ")}</div></td>
              <td><div className="cookieRowActions"><button disabled={busy||!writable||!row.editable} onClick={()=>{void openEditor(row);}}>{t("cm.edit")}</button><button className="danger" disabled={busy||!writable||!row.editable} onClick={()=>{void remove([row]);}}>{t("ui.delete")}</button></div></td>
            </tr>;})}</tbody></table>
            {!activeRecords.length&&<div className="cookieEmpty"><strong>{t(data?"cm.empty":"cm.notRead")}</strong><p className="hint">{t("cm.emptyHint")}</p></div>}
          </div><div className="cookiePagination"><button disabled={busy||!canRead||needsStart} onClick={()=>{void load();}}>{t("cm.firstPage")}</button><button disabled={busy||!data?.next_cursor} onClick={()=>{void load(data?.next_cursor);}}>{t("cm.nextPage")}</button></div>
        </>}
      </> : <div className="cookieTransfer">
        <div className="chips" role="group" aria-label={t("cm.transfer")}><button aria-pressed={transferMode==="import"} disabled={busy} onClick={()=>{void changeTransfer("import");}}>{t("ci.title")}</button><button aria-pressed={transferMode==="export"} disabled={busy} onClick={()=>{void changeTransfer("export");}}>{t("ce.title")}</button></div>
        {transferMode==="import"?<CookieImport input={importInput} onInput={setImportInput} profile={profile} busy={busy} canWrite={canWrite} perform={perform} onDirty={setImportDirty} onReview={()=>setTab("manage")}/>:<CookieExport profile={profile} busy={busy} canRead={canReadValue&&!needsStart} selected={chosen} perform={perform}/>}
      </div>}
    </div></div>{dialog}</>;
}
