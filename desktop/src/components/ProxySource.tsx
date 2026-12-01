// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api, type ProxySourceConfig, type ProxySourceView } from "../api";
import { useI18n } from "../i18n";
import { useAsk } from "./Ask";
import { Icon } from "./Icon";
import { readWithin } from "../proxyExperience";

const fields = ["host", "port", "username", "password"] as const;
const templates: Record<string,string> = {
  "1024proxy": "https://white.1024proxy.com/white/api?region=Rand&num=1&time=10&format=1&type=txt",
  bestgo: "http://global.rrp.bestgo.work:8089/gen?zone=custom&ptype=1&region=AL&count=1&proto=http&stype=txt&sessType=rotating",
};
/** Input only. The preview, detection and import remain in ProxyPaste. */
export function ProxySource({ scope, disabled, onSource, onBusy, onDirty, onError }: {
  scope:string; disabled:boolean; onSource:(v:ProxySourceView|null)=>void;
  onBusy:(v:boolean)=>void; onDirty:(v:boolean)=>void; onError:(v:string|null)=>void;
}) {
  const {t,say}=useI18n();
  const {ask,dialog}=useAsk();
  const [provider,setProvider]=useState("1024proxy");
  const [url,setUrl]=useState("");
  const [response,setResponse]=useState<"text"|"json">("text");
  const [jsonPath,setJsonPath]=useState("");
  const [mapping,setMapping]=useState<[string,string,string,string]>([...fields]);
  const [allowHttp,setAllowHttp]=useState(false);
  const [saved,setSaved]=useState<ProxySourceView|null>(null);
  const [loading,setLoading]=useState(true);
  const [loadError,setLoadError]=useState(false);
  const [fetching,setFetching]=useState(false);
  const [stopping,setStopping]=useState(false);
  const [attempt,setAttempt]=useState(0);
  const request=useRef<string|null>(null);
  const initialRestore=useRef(true);
  const callbacks=useRef({onSource,onBusy,onDirty,onError,say});
  callbacks.current={onSource,onBusy,onDirty,onError,say};
  const alive=useRef(true);
  const locked=disabled||fetching;
  const dirty=!!url;
  useEffect(()=>{onDirty(dirty);},[dirty,onDirty]);
  useEffect(()=>{onBusy(fetching);},[fetching,onBusy]);
  const restore=(v:ProxySourceView|null)=>{
    setSaved(v);setUrl("");setAllowHttp(v?.allow_http??false);setResponse(v?.response??"text");
    setJsonPath(v?.json_path??"");setMapping(v?.fields??[...fields]);callbacks.current.onSource(v);
  };
  useEffect(()=>{
    let active=true;setLoading(true);setLoadError(false);callbacks.current.onSource(null);
    const read=(provider:string)=>readWithin(api.proxySource<ProxySourceView|null>({action:"get",scope,provider}),t("ux.readTimeout"));
    read(provider).then(async v=>{
      if(!active)return;
      // Restore an existing preview on first open; this only reads the vault,
      // never fetches from the supplier or overwrites a user's provider choice.
      if(initialRestore.current&&!v&&provider==="1024proxy"){
        initialRestore.current=false;
        const other=await read("bestgo");
        if(!active)return;
        if(other){setProvider("bestgo");return;}
      }
      initialRestore.current=false;restore(v);
    })
      .catch(e=>{if(active){setLoadError(true);callbacks.current.onError(callbacks.current.say(e));}})
      .finally(()=>{if(active)setLoading(false);});
    return ()=>{active=false;};
  },[scope,provider,attempt]);
  useEffect(()=>{
    alive.current=true;
    return ()=>{alive.current=false;if(request.current)void api.proxySource({action:"cancel",scope,provider,request_id:request.current}).catch(()=>{});};
  },[scope,provider]);
  const fetchSource=async()=>{
    if(locked||loading||loadError||(!url&&!saved))return;
    if(saved&&await ask({title:t("src.replaceTitle"),detail:t("src.replaceDetail"),confirmLabel:t("src.fetchAgain")})===null)return;
    const id=crypto.randomUUID();request.current=id;setFetching(true);setStopping(false);onError(null);
    try{
      const config:ProxySourceConfig|null=url?{provider,url,allow_http:allowHttp,response,json_path:jsonPath,fields:mapping}:null;
      const value=await api.proxySource<ProxySourceView>({action:"fetch",scope,provider,request_id:id,config});
      if(alive.current){restore(value);onError(null);}
    }catch(e){if(alive.current)onError(say(e));}
    finally{request.current=null;if(alive.current){setFetching(false);setStopping(false);}}
  };
  const changeProvider=async(value:string)=>{
    if(value===provider)return;
    if(dirty&&await ask({title:t("src.unsavedTitle"),detail:t("src.unsavedDetail"),confirmLabel:t("ui.continue")})===null)return;
    setUrl("");setSaved(null);setProvider(value);onError(null);
  };
  return <>{dialog}<div className="proxySource">
    <label htmlFor="source-provider">{t("src.provider")}</label>
    <select id="source-provider" value={provider} disabled={locked} onChange={e=>void changeProvider(e.target.value)}><option value="1024proxy">1024proxy</option><option value="bestgo">Bestgo / RRP</option></select>
    {loading?<p role="status" className="hint">{t("ux.loading")}</p>:loadError?<button onClick={()=>setAttempt(n=>n+1)}>{t("ux.retry")}</button>:<>
      {saved&&<div className="proxySourceSaved" role="status"><Icon name="lock" size={13}/><div><strong>{t("src.saved")}</strong><span className="mono">{saved.endpoint}</span><span>{saved.parameters.map(p=>p.name+"="+p.value).join(" · ")}</span></div></div>}
      <label htmlFor="source-url">{t(saved?"src.replaceUrl":"src.url")}</label>
      <input id="source-url" type="password" autoComplete="off" spellCheck={false} value={url} maxLength={4096} disabled={locked}
        placeholder={t(saved?"src.savedPlaceholder":"src.urlPlaceholder")} onChange={e=>{setUrl(e.target.value);onError(null);}}/>
      {!saved&&!url&&<button className="ghost" disabled={locked} onClick={()=>setUrl(templates[provider])}>{t("src.template")}</button>}
      <p className="hint">{t("src.secretHint")}</p>
      <label htmlFor="source-response">{t("src.response")}</label>
      <select id="source-response" value={response} disabled={locked||(!url&&!!saved)} onChange={e=>setResponse(e.target.value as "text"|"json")}><option value="text">{t("src.text")}</option><option value="json">JSON</option></select>
      {response==="json"&&<details className="proxySourceMapping" open><summary>{t("src.mappingTitle")}</summary>
        <label htmlFor="source-path">{t("src.path")}</label><input id="source-path" value={jsonPath} maxLength={256} disabled={locked||!url} placeholder="data.list" onChange={e=>setJsonPath(e.target.value)}/>
        <div className="proxySourceFields">{fields.map((name,i)=><label key={name}>{t(("src.field."+name) as never)}<input aria-label={t(("src.field."+name) as never)} value={mapping[i]} maxLength={80} disabled={locked||!url} onChange={e=>setMapping(old=>old.map((v,n)=>i===n?e.target.value:v) as typeof mapping)}/></label>)}</div>
        <p className="hint">{t("src.mappingHint")}</p>
      </details>}
      {provider==="bestgo"&&(url.startsWith("http:")||(!url&&saved?.allow_http))&&<label className="proxySourceConsent"><input type="checkbox" checked={allowHttp} disabled={locked||!url} onChange={e=>setAllowHttp(e.target.checked)}/><span>{t("src.httpConsent")}</span></label>}
      <div className="proxySourceRoute"><Icon name="globe" size={14}/><span>{t("src.route")}</span></div>
      <p className="hint">{t("src.quota")}</p>
      <div className="row proxySourceActions">{fetching?<><span role="status">{t(stopping?"src.stopping":"src.fetching")}</span><button disabled={stopping} onClick={async()=>{setStopping(true);try{await api.proxySource({action:"cancel",scope,provider,request_id:request.current});}catch(e){onError(say(e));setStopping(false);}}}>{t("src.cancel")}</button></>:<button className="primary" disabled={locked||(!url&&!saved)||(provider==="bestgo"&&url.startsWith("http:")&&!allowHttp)} onClick={()=>void fetchSource()}>{t(saved?"src.fetchAgain":"src.fetch")}</button>}</div>
      {saved&&<button className="ghost" disabled={locked} onClick={async()=>{
        if(await ask({title:t("src.clearTitle"),detail:t("src.clearDetail"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return;
        try{await api.proxySource({action:"clear",scope,provider});restore(null);onError(null);}catch(e){onError(say(e));}
      }}>{t("src.clear")}</button>}
    </>}
  </div></>;
}
