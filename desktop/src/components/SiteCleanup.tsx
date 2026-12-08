// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api,type Profile,type SiteCleanupInput,type SiteCleanupPlan,type SiteCleanupResult,type SiteCleanupCapabilities} from "../api";
import {useI18n,type Key} from "../i18n";

export function SiteCleanup({profile,origin,busy,perform}:{profile:Profile;origin:string;busy:boolean;perform:<T>(action:(request:string)=>Promise<T>)=>Promise<T|undefined>}){
  const {t,say}=useI18n();
  const gecko=profile.overrides?.core_version?.startsWith("camoufox-")===true;
  const [input,setInput]=useState<SiteCleanupInput>({origin,cookies:!gecko,local_storage:true,indexed_db:false,cache_storage:false,shared_cookies:false,partitioned_cookies:false});
  const [plan,setPlan]=useState<SiteCleanupPlan|null>(null),[result,setResult]=useState<SiteCleanupResult|null>(null),[ack,setAck]=useState(false),[expired,setExpired]=useState(false),[uncertain,setUncertain]=useState(false);
  const [capability,setCapability]=useState<SiteCleanupCapabilities|null>(null),[checking,setChecking]=useState(false),[capabilityRefresh,setCapabilityRefresh]=useState(0),[capabilityError,setCapabilityError]=useState<string|null>(null);
  const alive=useRef(true),flight=useRef(false),generation=useRef(0),panel=useRef<HTMLElement>(null),focusBack=useRef<HTMLElement|null>(null);
  const canManage=profile.origin==="local"||["view","launch","manage_site_data"].every(p=>profile.permissions.includes(p as "view"|"launch"|"manage_site_data"));
  const permitted=useRef(canManage);permitted.current=canManage;
  const reset=()=>{generation.current++;setPlan(null);setResult(null);setAck(false);setUncertain(false);};
  const edit=(next:SiteCleanupInput)=>{reset();setInput(next);};
  useEffect(()=>{alive.current=true;return()=>{alive.current=false;generation.current++;};},[]);
  useEffect(()=>{reset();if(!canManage)setInput(previous=>({...previous,origin:""}));},[canManage]);
  useEffect(()=>{setInput(previous=>({...previous,origin}));reset();},[origin]);
  useEffect(()=>{reset();if(gecko)setInput(previous=>({...previous,cookies:false,cache_storage:false,shared_cookies:false,partitioned_cookies:false}));},[gecko]);
  useEffect(()=>{
    let current=true;setCapability(null);setCapabilityError(null);
    if(!canManage||gecko){setChecking(false);setInput(previous=>({...previous,http_cache:false}));return;}
    setChecking(true);
    void api.siteCleanupCapabilities(profile.id,profile.origin,crypto.randomUUID()).then(value=>{
      if(current){setCapability(value);if(!value.http_cache)setInput(previous=>({...previous,http_cache:false}));}
    }).catch(error=>{if(current){setCapabilityError(say(error));setInput(previous=>({...previous,http_cache:false}));}}).finally(()=>{if(current)setChecking(false);});
    return()=>{current=false;};
  },[profile.id,profile.origin,canManage,gecko,capabilityRefresh]);
  useEffect(()=>{if(!plan)return;setExpired(false);const timer=setTimeout(()=>setExpired(true),Math.max(0,plan.token.expires_at*1000-Date.now()));return()=>clearTimeout(timer);},[plan]);
  useEffect(()=>{if(!busy&&focusBack.current){if(document.activeElement===document.body)(focusBack.current.isConnected&&!focusBack.current.matches(":disabled")?focusBack.current:panel.current)?.focus();focusBack.current=null;}},[busy]);
  const work=async(apply=false)=>{
    if(flight.current||!canManage||(apply&&(!plan||!ack||expired||!plan.can_apply)))return;
    focusBack.current=document.activeElement instanceof HTMLElement?document.activeElement:null;flight.current=true;const epoch=++generation.current;setAck(false);setUncertain(false);
    try{
      if(apply){
        const value=await perform(id=>api.applySiteCleanup(profile.id,profile.origin,id,input,plan!.token));
        if(alive.current&&permitted.current&&epoch===generation.current){setPlan(null);if(value)setResult(value);else setUncertain(true);}
      }else{
        setResult(null);setPlan(null);const value=await perform(id=>api.planSiteCleanup(profile.id,profile.origin,id,input));
        if(value&&alive.current&&permitted.current&&epoch===generation.current)setPlan(value);
      }
    }finally{flight.current=false;}
  };
  return <section ref={panel} tabIndex={-1} className="cookieImport siteCleanup" aria-label={t("sc.title")}>
    <div className="cookieImportHeader"><h3>{t("sc.title")}</h3><button disabled={busy||checking||!canManage||!input.origin.trim()||(!input.cookies&&!input.local_storage&&!input.indexed_db&&!input.cache_storage&&!input.http_cache)} onClick={()=>{void work();}}>{t(result||uncertain?"sc.recheck":"sc.preview")}</button></div>
    <p className="hint">{t("sc.boundary")}</p>
    {!canManage&&<p className="warn" role="status">{t("sc.denied")}</p>}
    <label>{t("sc.origin")}<input aria-label={t("sc.origin")} value={input.origin} placeholder="https://shop.example.test" spellCheck={false} disabled={busy||!canManage} onChange={e=>edit({...input,origin:e.target.value})}/></label>
    <fieldset className="siteCleanupChoices" disabled={busy||!canManage}><legend>{t("sc.types")}</legend>
      <label className="check"><input type="checkbox" disabled={gecko} checked={input.cookies} onChange={e=>edit({...input,cookies:e.target.checked,...(!e.target.checked?{shared_cookies:false,partitioned_cookies:false}:{})})}/><span><strong>{t("sc.cookies")}</strong><small>{t(gecko?"sc.geckoCookies":"sc.cookieHint")}</small></span></label>
      <label className="check"><input type="checkbox" checked={input.local_storage} onChange={e=>edit({...input,local_storage:e.target.checked})}/><span><strong>{t("sc.local_storage")}</strong><small>{t("sc.localHint")}</small></span></label>
      <label className="check"><input type="checkbox" checked={input.indexed_db} onChange={e=>edit({...input,indexed_db:e.target.checked})}/><span><strong>{t("sc.indexed_db")}</strong><small>{t("sc.indexed_dbHint")}</small></span></label>
      <label className="check"><input type="checkbox" disabled={gecko} checked={input.cache_storage} onChange={e=>edit({...input,cache_storage:e.target.checked})}/><span><strong>{t("sc.cache_storage")}</strong><small>{t(gecko?"sc.geckoCache":"sc.cache_storageHint")}</small></span></label>
      <label className="check"><input type="checkbox" disabled={gecko||checking||capability?.http_cache!==true} checked={input.http_cache??false} onChange={e=>edit({...input,http_cache:e.target.checked})}/><span><strong>{t("sc.http_cache")}</strong><small>{t("sc.httpHint")}</small></span></label>
      {checking&&<p className="hint" role="status">{t("sc.httpChecking")}</p>}
      {!gecko&&(capabilityError||capability?.http_cache_code)&&<p className="hint" role="status">{capabilityError??say({code:capability?.http_cache_code})} <button className="ghost" disabled={busy||checking} onClick={()=>{reset();setCapabilityRefresh(n=>n+1);}}>{t("sc.httpRetry")}</button></p>}
      <details><summary>{t("sc.extended")}</summary><label className="check"><input type="checkbox" disabled={!input.cookies} checked={input.shared_cookies} onChange={e=>edit({...input,shared_cookies:e.target.checked})}/>{t("sc.includeShared")}</label><label className="check"><input type="checkbox" disabled={!input.cookies} checked={input.partitioned_cookies} onChange={e=>edit({...input,partitioned_cookies:e.target.checked})}/>{t("sc.includePartitioned")}</label></details>
    </fieldset>
    {plan&&<>
      <div className="cookieImportSummary" role="status"><strong>{plan.origin}</strong>{input.cookies&&<span>{t("sc.cookieCount",{n:plan.cookies})}</span>}{input.local_storage&&<span>{t("sc.localCount",{n:plan.local_storage??t("sc.unknown")})}</span>}{input.indexed_db&&<span>{t("sc.indexed_dbCount",{n:plan.indexed_db??t("sc.unknown")})}</span>}{input.cache_storage&&<span>{t("sc.cache_storageCount",{n:plan.cache_storage??t("sc.unknown")})}</span>}</div>
      <p className="hint">{t("sc.sharedCount",{n:plan.shared})} · {t("sc.partitionCount",{n:plan.partitioned})}</p>
      {plan.local_code&&<p className="warn" role="status">{say({code:plan.local_code})}</p>}
      {plan.indexed_db_code&&<p className="warn" role="status">{t("sc.indexed_db")}: {say({code:plan.indexed_db_code})}</p>}
      {plan.cache_storage_code&&<p className="warn" role="status">{t("sc.cache_storage")}: {say({code:plan.cache_storage_code})}</p>}
      {input.http_cache&&<p className="hint">{t("sc.httpNoCount")}</p>}
      {plan.http_cache_code&&<p className="warn" role="status">{say({code:plan.http_cache_code})}</p>}
      {expired&&<p className="warn" role="status">{t("sc.expired")}</p>}
      <p className="warn">{t("sc.risk")}</p>
      <label className="check"><input type="checkbox" checked={ack} disabled={busy||!canManage||expired||!plan.can_apply} onChange={e=>setAck(e.target.checked)}/>{t("sc.confirm")}</label>
      <button className="danger" disabled={busy||!canManage||!ack||expired||!plan.can_apply} onClick={()=>{void work(true);}}>{t("sc.apply")}</button>
    </>}
    {uncertain&&<p className="warn" role="status">{t("sc.uncertain")}</p>}
    {result&&<div className={result.state==="applied"?"verdict good":"verdict bad"} role="status"><strong>{t(result.state==="applied"?(result.results.some(row=>row.kind==="http_cache")?"sc.completeRequests":"sc.complete"):"sc.partial")}</strong>{result.reason&&<p>{t((`sc.reason.${result.reason}`) as Key)}</p>}<div className="tableWrap"><table className="grid"><thead><tr><th>{t("sc.types")}</th><th>{t("sc.result")}</th><th>{t("sc.before")}</th><th>{t("sc.remaining")}</th></tr></thead><tbody>{result.results.map(row=><tr key={row.kind}><td>{t(`sc.${row.kind}`)}</td><td>{t(`sc.state.${row.state}`)}{row.not_run!==undefined&&row.not_run>0&&<div className="hint">{t("sc.notRun",{n:row.not_run})}</div>}</td><td>{row.before??"—"}</td><td>{row.kind==="http_cache"?"—":row.remaining??t("sc.unknown")}</td></tr>)}</tbody></table></div><p className="hint">{t("sc.noUndo")}</p></div>}
  </section>;
}
