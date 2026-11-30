// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api,type DeviceHostConfig,type DeviceHostReport} from "../api";
import {useI18n,type Key} from "../i18n";
import {Select} from "./Select";

export function DeviceHostSettings({onBusy,onDirty}:{onBusy:(v:boolean)=>void;onDirty:(v:boolean)=>void}){
  const {t,say}=useI18n();
  const [platform,setPlatform]=useState("");const [config,setConfig]=useState<DeviceHostConfig|null>(null);
  const saved=useRef<DeviceHostConfig|null>(null);const active=useRef(true);const guard=useRef(false);
  const [nodes,setNodes]=useState<string[]>([]);const [report,setReport]=useState<DeviceHostReport|null>(null);
  const [busy,setBusy]=useState(false);const [error,setError]=useState<string|null>(null);const [notice,setNotice]=useState(false);
  const [saving,setSaving]=useState(false);
  useEffect(()=>{active.current=true;void load();return()=>{active.current=false;onBusy(false);};},[]);
  const work=async(action:()=>Promise<void>)=>{
    if(guard.current)return;guard.current=true;setBusy(true);onBusy(true);setError(null);setNotice(false);
    try{await action();}catch(e){if(active.current)setError(say(e));}
    finally{guard.current=false;if(active.current){setBusy(false);onBusy(false);}}
  };
  const load=()=>work(async()=>{
    const value=await api.deviceHost();if(!active.current)return;
    setPlatform(value.platform);saved.current=value.config;setConfig(value.config);onDirty(false);
    const discovered=await api.deviceHostNodes();if(active.current)setNodes(discovered.items);
  });
  const change=(change:Partial<DeviceHostConfig>)=>{
    if(!config)return;const next={...config,...change};setConfig(next);setReport(null);setNotice(false);setError(null);
    onDirty(next.distribution!==saved.current?.distribution||next.sdk_root!==saved.current?.sdk_root);
  };
  const check=(save:boolean)=>void work(async()=>{
    if(!config)return;
    setSaving(save);
    const result=await (save?api.deviceHostSave(config):api.deviceHostCheck(config));if(!active.current)return;
    setReport(result.report);
    if(save){saved.current=result.config;setConfig(result.config);onDirty(false);setNotice(true);}
  });
  const key=(value:string)=>t(`deviceHost.${value}` as Key);
  const details=(check:DeviceHostReport["checks"][number])=>{
    if(check.id==="resources")return t("deviceHost.resourceDetail",{memory:((report?.memory_available??0)/2**30).toFixed(1),disk:((report?.disk_available??0)/2**30).toFixed(1)});
    if(check.state==="verified")return ["host","kvm","isolation"].includes(check.id)?key("pass"):check.detail;
    if(check.id==="kvm"||check.id==="isolation"||check.id==="host")return key(check.id+"Action");
    return key(check.detail==="missing"?"missing":"damaged");
  };
  const supported=platform==="windows"||platform==="linux";
  return <section className="deviceHostSettings" aria-labelledby="device-host-title" aria-busy={busy}>
    <header className="networkHeading"><div><h2 id="device-host-title">{key("title")}</h2><p>{key("intro")}</p></div><span className="networkBadge">{key("local")}</span></header>
    {error&&<p className="error" role="alert">{error}</p>}
    {!config?<><p role="status">{key(busy?"loading":"failed")}</p>{!busy&&<button onClick={()=>void load()}>{key("retry")}</button>}</>:!supported?<p>{key("unsupported")}</p>:<>
      <form className="networkCard" onSubmit={e=>{e.preventDefault();check(false);}}>
        {platform==="windows"?<div className="deviceHostNode"><label htmlFor="device-host-node">{key("node")}</label><div className="row">
          <Select id="device-host-node" value={config.distribution} disabled={busy} onChange={e=>change({distribution:e.target.value})}>
            <option value="">{key("node")}</option>
            {!!config.distribution&&!nodes.includes(config.distribution)&&<option value={config.distribution}>{config.distribution}</option>}
            {nodes.map(name=><option key={name} value={name}>{name}</option>)}
          </Select><button type="button" disabled={busy} onClick={()=>void work(async()=>{const result=await api.deviceHostNodes();if(active.current)setNodes(result.items);})}>{key("refresh")}</button>
        </div><p className="hint">{key("nodeHint")}</p>{!nodes.length&&<p role="status">{key("empty")}</p>}</div>:<p><strong>{key("native")}</strong></p>}
        <label htmlFor="device-host-sdk">{key("sdk")}</label><input id="device-host-sdk" spellCheck={false} autoComplete="off" value={config.sdk_root} disabled={busy} onChange={e=>change({sdk_root:e.target.value})} placeholder="/home/…/.cache/fury/android-sdk" aria-describedby="device-host-sdk-hint"/>
        <p className="hint" id="device-host-sdk-hint">{key("sdkHint")}</p>
        <div className="deviceHostActions"><button type="submit" disabled={busy||(platform==="windows"&&!config.distribution)}>{key(busy&&!saving?"checking":"check")}</button>
          <button type="button" className="primary" disabled={busy||!report?.verified} onClick={()=>check(true)}>{key(busy&&saving?"saving":"save")}</button></div>
      </form>
      <section className="networkCard deviceHostResult" aria-labelledby="device-host-result" aria-live="polite">
        <h3 id="device-host-result">{key(report?report.verified?"verified":"attention":"unchecked")}</h3>
        {report&&<ul className="deviceHostChecks">{report.checks.map(check=><li key={check.id}>
          <div><strong>{key(check.id)}</strong><p>{details(check)}</p>{check.id==="resources"&&check.state!=="verified"&&<p>{key("minimum")}</p>}</div>
          <span className={`networkBadge ${check.state==="verified"?"ok":""}`}>{key(check.state==="verified"?"pass":"attention")}</span>
        </li>)}</ul>}
        <p className="hint">{key("scope")}</p>
      </section>
      {notice&&<p className="notice" role="status">{key("saved")}</p>}
    </>}
  </section>;
}
