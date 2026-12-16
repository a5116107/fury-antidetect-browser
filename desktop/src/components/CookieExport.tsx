// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useLayoutEffect,useRef,useState} from "react";
import {api,type CookieExportFormat,type CookieExportPreview,type CookieExportScope,type CookieRecord,type Profile} from "../api";
import {useI18n} from "../i18n";

export function CookieExport({profile,busy,canRead,selected,perform}:{profile:Profile;busy:boolean;canRead:boolean;selected:CookieRecord[];perform:<T>(action:(request:string)=>Promise<T>)=>Promise<T|undefined>}){
  const {t,say}=useI18n();
  const [kind,setKind]=useState<CookieExportScope["kind"]>(selected.length?"selected":"all"),[site,setSite]=useState("");
  const [format,setFormat]=useState<CookieExportFormat>("json"),[preview,setPreview]=useState<CookieExportPreview|null>(null),[ack,setAck]=useState(false),[text,setText]=useState(""),[note,setNote]=useState(""),[expired,setExpired]=useState(false);
  const generation=useRef(0),alive=useRef(true),permitted=useRef(canRead),flight=useRef(false),panel=useRef<HTMLElement>(null),focusBack=useRef<HTMLElement|null>(null);
  permitted.current=canRead;
  const selection=JSON.stringify(selected.map(({id,revision})=>({id,revision})));
  const reset=()=>{generation.current++;setPreview(null);setAck(false);setText("");setNote("");};
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;generation.current++;};},[]);
  useLayoutEffect(()=>{reset();},[canRead,selection,profile.id,profile.origin]);
  useEffect(()=>{if(!preview)return;setExpired(false);const timer=setTimeout(()=>setExpired(true),Math.max(0,preview.token.expires_at*1000-Date.now()));return()=>clearTimeout(timer);},[preview]);
  useEffect(()=>{if(!busy&&focusBack.current){if(document.activeElement===document.body)(focusBack.current.isConnected&&!focusBack.current.matches(":disabled")?focusBack.current:panel.current)?.focus();focusBack.current=null;}},[busy]);
  const scope=():CookieExportScope=>kind==="selected"?{kind,targets:JSON.parse(selection)}:kind==="site"?{kind,url:site.trim()}:{kind};
  const work=async(save?:boolean)=>{
    if(flight.current||!canRead)return;if(save!==undefined&&(!preview||!ack||expired))return;
    focusBack.current=document.activeElement instanceof HTMLElement?document.activeElement:null;flight.current=true;const epoch=++generation.current;setText("");setNote("");setAck(false);
    try{
      if(save===undefined){const result=await perform(id=>api.previewCookieExport(profile.id,profile.origin,id,scope(),format));if(result&&alive.current&&permitted.current&&epoch===generation.current)setPreview(result);}
      else {const result=await perform(id=>api.finishCookieExport(profile.id,profile.origin,id,scope(),format,preview!.token,save));if(result&&alive.current&&permitted.current&&epoch===generation.current){if(result.text)setText(result.text);setNote(t(result.cancelled?"ce.cancelled":result.saved?"ce.saved":"ce.revealed",{n:result.count??0}));}}
    }finally{flight.current=false;}
  };
  const allowed=preview?.formats[format];
  return <section ref={panel} tabIndex={-1} className="cookieImport" aria-label={t("ce.title")}>
    <div className="cookieImportHeader"><h3>{t("ce.title")}</h3><button disabled={busy||!canRead||(kind==="selected"&&!selected.length)} onClick={()=>{void work();}}>{t("ce.preview")}</button></div>
    {!canRead&&<p className="warn">{t("ce.denied")}</p>}
    <div className="cookieFields"><label>{t("ce.scope")}<select aria-label={t("ce.scope")} value={kind} disabled={busy} onChange={e=>{setKind(e.target.value as CookieExportScope["kind"]);reset();}}><option value="all">{t("ce.all")}</option><option value="selected" disabled={!selected.length}>{t("ce.selected",{n:selected.length})}</option><option value="site">{t("ce.site")}</option></select></label><label>{t("ce.format")}<select aria-label={t("ce.format")} value={format} disabled={busy} onChange={e=>{setFormat(e.target.value as CookieExportFormat);reset();}}><option value="json">JSON</option><option value="netscape">Netscape cookies.txt</option><option value="header">Cookie header</option></select></label></div>
    {kind==="site"&&<label>{t("ce.website")}<input aria-label={t("ce.website")} value={site} placeholder="https://shop.example.test/" disabled={busy} onChange={e=>{setSite(e.target.value);reset();}}/></label>}
    <p className="hint">{t("ce.scopeHint")}</p>
    {preview&&<>
      <div className="cookieImportSummary" role="status"><strong>{t("ce.count",{n:preview.count})}</strong><span>{t("ce.shared",{n:preview.shared})}</span><span>{t("ce.thirdParty",{n:preview.third_party})}</span></div>
      <p className="hint">{preview.domains.map(d=>`${d.domain} (${d.count})`).join(" · ")}</p>
      {!preview.complete&&<p className="warn">{t("ck.partitionUnknown")}</p>}
      {!allowed?.allowed&&<p className="warn" role="status">{say({code:allowed?.reason??"ce.lossy"})}</p>}
      {expired&&<p className="warn" role="status">{t("ce.expired")}</p>}
      <p className="warn">{t("ce.sensitive")}</p>
      <label className="check"><input type="checkbox" disabled={busy||!canRead||!preview.count||!allowed?.allowed||expired} checked={ack} onChange={e=>setAck(e.target.checked)}/>{t("ce.confirm",{n:preview.count})}</label>
      <div className="cookieEditorActions"><button className="primary" disabled={busy||!canRead||!ack||expired||!allowed?.allowed} onClick={()=>{void work(true);}}>{t("ce.save")}</button><button disabled={busy||!canRead||!ack||expired||!allowed?.allowed} onClick={()=>{void work(false);}}>{t("ce.reveal")}</button></div>
    </>}
    {note&&<p className="notice infoBar" role="status">{note}</p>}
    {text&&<><textarea aria-label={t("ce.content")} value={text} readOnly spellCheck={false} rows={6}/><div className="cookieEditorActions"><button disabled={busy||!canRead} onClick={()=>{void navigator.clipboard.writeText(text).then(()=>setNote(t("ce.copied"))).catch(()=>setNote(t("ce.copyFailed")));}}>{t("ce.copy")}</button><button disabled={busy} onClick={()=>setText("")}>{t("ce.hide")}</button></div></>}
  </section>;
}
