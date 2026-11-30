// SPDX-License-Identifier: AGPL-3.0-or-later
import {useCallback,useEffect,useRef,useState,type KeyboardEvent} from "react";
import {api,type CloudDevice,type DeviceDraft,type LocalProxy,type ProxyPool} from "../api";
import {useI18n,dictionary,type Key} from "../i18n";
import {useAsk} from "./Ask";
import {Select} from "./Select";

function trap(event:KeyboardEvent<HTMLElement>){
  if(event.key!=="Tab")return;
  const nodes=[...event.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),summary,[tabindex="0"]')].filter(n=>n.getClientRects().length);
  const first=nodes[0],last=nodes.at(-1);
  if(event.shiftKey&&document.activeElement===first){event.preventDefault();last?.focus();}
  else if(!event.shiftKey&&document.activeElement===last){event.preventDefault();first?.focus();}
}

export function Devices({onConfigure,initialDeviceId}:{onConfigure:()=>void;initialDeviceId?:string}){
  const {t,say}=useI18n();const {ask,dialog}=useAsk();
  const [items,setItems]=useState<CloudDevice[]|null>(null);const [error,setError]=useState<string|null>(null);
  const [problem,setProblem]=useState<string|null>(null);const sayRef=useRef(say);sayRef.current=say;
  const [query,setQuery]=useState("");const [busy,setBusy]=useState(false);const [creating,setCreating]=useState(false);
  const [selected,setSelected]=useState<string|null>(null);const alive=useRef(true);const guard=useRef(false);const reading=useRef(false);
  const load=useCallback(async()=>{
    if(reading.current)return;reading.current=true;
    try{const data=await api.devices();if(alive.current){setItems(data.items);setError(null);}}
    catch(e){if(alive.current)setError(sayRef.current(e));}finally{reading.current=false;}
  },[]);
  useEffect(()=>{alive.current=true;void load();const timer=setInterval(()=>void load(),2500);return()=>{alive.current=false;clearInterval(timer);};},[load]);
  const focused=useRef<string|null>(null);
  useEffect(()=>{if(!initialDeviceId||items===null||focused.current===initialDeviceId)return;focused.current=initialDeviceId;const device=items.find(d=>d.id===initialDeviceId);if(device)setQuery(device.name);else setProblem(t("task.deviceMissing"));},[initialDeviceId,items,t]);
  const operation=async(device:CloudDevice,action:"start"|"stop"|"recover"|"delete")=>{
    if(guard.current)return;guard.current=true;setBusy(true);setProblem(null);
    try{
      if(action!=="start" && await ask({title:t(`device.${action}Title`),detail:t(`device.${action}Detail`),confirmLabel:t(`device.${action}`),danger:action==="delete"})===null)return;
      await api.deviceAction(action,device,action!=="start");await load();
    }catch(e){if(alive.current)setProblem(say(e));}finally{guard.current=false;if(alive.current)setBusy(false);}
  };
  const shown=items?.filter(d=>`${d.name} ${d.node.distribution}`.toLowerCase().includes(query.trim().toLowerCase()))??[];
  const current=items?.find(d=>d.id===selected);
  return <section className="deviceWorkspace" aria-labelledby="devices-title">
    {dialog}
    <header className="taskPageHead"><div><h2 id="devices-title">{t("device.title")}</h2><p>{t("device.intro")}</p></div>
      <button className="primary" disabled={busy||!!error||items===null} onClick={()=>setCreating(true)}>{t("device.create")}</button></header>
    {error&&<div className="taskNotice warning" role="alert"><span>{error}</span><button onClick={()=>void load()}>{t("app.retry")}</button></div>}
    {problem&&<div className="taskNotice warning" role="alert"><span>{problem}</span><button onClick={()=>setProblem(null)}>{t("app.dismiss")}</button></div>}
    <div className="deviceToolbar"><input type="search" aria-label={t("device.search")} placeholder={t("device.search")} value={query} onChange={e=>setQuery(e.target.value)}/>
      <span className="networkBadge">{t("device.local")}</span><button disabled={busy} onClick={()=>void load()}>{t("device.refresh")}</button><button className="ghost" onClick={onConfigure}>{t("device.configure")}</button>
      <span className="small" role="status">{items!==null?t("device.count",{n:items.length}):t("device.working")}</span></div>
    {!!items?.length&&<p className="hint">{t("device.nodeBackup")}</p>}
    {items!==null&&!items.length?<div className="deviceEmpty">
      {/* Empty State 01: Shadcn UI Blocks (MIT), adapted to existing Fury primitives; NOTICE. */}
      <div className="deviceEmptyCard"><header><strong>{t("device.title")}</strong><p>{t("device.local")}</p></header>
        <div className="deviceEmptyBody"><h3>{t("device.empty")}</h3><p>{t("device.emptyHint")}</p><div><button className="primary" onClick={()=>setCreating(true)}>{t("device.create")}</button><button onClick={onConfigure}>{t("device.configure")}</button></div></div>
    </div></div>:items!==null&&!shown.length?<div className="empty"><p>{t("device.noMatch")}</p><button onClick={()=>setQuery("")}>{t("device.clear")}</button></div>:items!==null?<div className="deviceTableWrap"><table className="deviceTable"><thead><tr><th>{t("device.name")}</th><th>{t("device.resourcesLabel")}</th><th>{t("device.proxyLabel")}</th><th>{t("device.status")}</th><th>{t("device.actions")}</th></tr></thead><tbody>
        {shown.map(d=><tr key={d.id} aria-label={d.name}><td><strong>{d.name}</strong><span className="small">{d.node.distribution||"Linux"} · AOSP 15</span>{d.last_error&&<p className="deviceRowError">{dictionary()[d.last_error]?t(d.last_error as Key):t("device.failed")}</p>}</td>
          <td>{d.ram_mib/1024} GiB · {d.cores} vCPU<span className="small">{d.width} × {d.height}</span></td><td>{t(d.pool_id?"device.proxyPool":"device.fixedProxy")}<span className="small">{t("device.dns")}</span></td>
          <td><span className={`deviceState is-${d.state}`} role="status">{t(`device.state.${d.state}`)}</span></td><td><div className="deviceRowActions">
            {d.state==="running"?<><button disabled={busy||!!error} onClick={()=>setSelected(d.id)}>{t("device.open")}</button><button className="ghost" disabled={busy||!!error} onClick={()=>void operation(d,"stop")}>{t("device.stop")}</button></>:d.state==="starting"?<button disabled={busy||!!error} onClick={()=>void operation(d,"stop")}>{t("device.stop")}</button>:d.state==="needs_recovery"?<button disabled={busy||!!error} onClick={()=>void operation(d,"recover")}>{t("device.recover")}</button>:["stopped","error"].includes(d.state)?<button className="primary" disabled={busy||!!error} onClick={()=>void operation(d,"start")}>{t("device.start")}</button>:<span className="small">{t("device.working")}</span>}
            {["stopped","error","needs_recovery"].includes(d.state)&&<button className="ghost danger" disabled={busy||!!error} onClick={()=>void operation(d,"delete")}>{t("device.delete")}</button>}
          </div></td></tr>)}
      </tbody></table></div>:null}
    {creating&&<DeviceEditor onClose={()=>setCreating(false)} onSaved={async()=>{setCreating(false);await load();}} onConfigure={()=>{setCreating(false);onConfigure();}}/>}
    {current&&<DeviceScreen device={current} onClose={()=>setSelected(null)}/>}
  </section>;
}

function DeviceEditor({onClose,onSaved,onConfigure}:{onClose:()=>void;onSaved:()=>Promise<void>;onConfigure:()=>void}){
  const {t,say}=useI18n();const {ask,dialog}=useAsk();const [node,setNode]=useState(false);
  const [proxies,setProxies]=useState<LocalProxy[]>([]);const [pools,setPools]=useState<ProxyPool[]>([]);
  const [draft,setDraft]=useState<DeviceDraft>({name:"",ram_mib:2048,cores:2,width:720,height:1280,density:320,proxy_id:null,pool_id:null,dns_url:"",dns_ca_pem:null});
  const [loading,setLoading]=useState(true);const [error,setError]=useState<string|null>(null);const [busy,setBusy]=useState(false);const guard=useRef(false);const alive=useRef(true);const dirty=useRef(false);
  const previous=useRef(document.activeElement as HTMLElement|null);
  useEffect(()=>{alive.current=true;void load();return()=>{alive.current=false;previous.current?.isConnected&&previous.current.focus();};},[]);
  const load=async()=>{setLoading(true);setError(null);try{const [host,proxies,pools]=await Promise.all([api.deviceHost(),api.proxies("local"),api.proxyPools()]);if(!alive.current)return;
    setNode(!!host.config.sdk_root&&(host.platform==="linux"||!!host.config.distribution));setProxies(proxies.filter(p=>["http","https","socks5"].includes(p.kind)));setPools(pools);
  }catch(e){if(alive.current)setError(say(e));}finally{if(alive.current)setLoading(false);}};
  const change=(value:Partial<DeviceDraft>)=>{dirty.current=true;setDraft(d=>({...d,...value}));setError(null);};
  const close=async()=>{if(guard.current)return;if(dirty.current&&await ask({title:t("device.discard"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return;onClose();};
  const save=async()=>{if(guard.current)return;guard.current=true;setBusy(true);setError(null);try{await api.deviceCreate(draft);await onSaved();}catch(e){if(alive.current)setError(say(e));}finally{guard.current=false;if(alive.current)setBusy(false);}};
  return <>{dialog}<div className="scrim" onMouseDown={e=>{if(e.target===e.currentTarget)void close();}}><form className="modal deviceEditor" role="dialog" aria-modal="true" aria-labelledby="device-editor-title" aria-busy={busy||loading}
    onKeyDown={e=>{trap(e);if(e.key==="Escape"){e.preventDefault();e.stopPropagation();void close();}}} onSubmit={e=>{e.preventDefault();void save();}}>
    <div className="modalHead"><h2 id="device-editor-title">{t("device.create")}</h2><button type="button" disabled={busy} onClick={()=>void close()}>{t("device.cancel")}</button></div>
    <div className="modalBody deviceEditorBody">{error&&<div className="error" role="alert">{error}<button type="button" onClick={()=>void load()} disabled={busy||loading}>{t("app.retry")}</button></div>}
      {loading?<p role="status">{t("device.working")}</p>:!node?<div className="notice"><p>{t("device.nodeMissing")}</p><button type="button" onClick={onConfigure}>{t("device.configure")}</button></div>:<fieldset disabled={busy}>
        <label htmlFor="device-name">{t("device.name")}</label><input id="device-name" autoFocus required maxLength={80} value={draft.name} onChange={e=>change({name:e.target.value})}/>
        <div className="deviceFormGrid"><label>{t("device.resourcesLabel")}<Select value={draft.ram_mib} onChange={e=>change({ram_mib:Number(e.target.value)})}>{[2048,3072,4096].map(ram=><option key={ram} value={ram}>{ram/1024} GiB · 2 vCPU</option>)}</Select></label>
          <label>{t("device.display")}<Select value={draft.width} onChange={e=>change(Number(e.target.value)===1080?{width:1080,height:1920,density:420}:{width:720,height:1280,density:320})}><option value="720">720 × 1280</option><option value="1080">1080 × 1920</option></Select></label></div>
        <label htmlFor="device-route">{t("device.proxyLabel")}</label><Select id="device-route" aria-required="true" value={draft.pool_id?`pool:${draft.pool_id}`:draft.proxy_id?`proxy:${draft.proxy_id}`:""} onChange={e=>{const value=e.target.value;change({proxy_id:value.startsWith("proxy:")?value.slice(6):null,pool_id:value.startsWith("pool:")?value.slice(5):null});}}>
          <option value="">{t("device.chooseRoute")}</option><optgroup label={t("device.poolChoice")}>{pools.map(p=><option key={p.id} value={`pool:${p.id}`} disabled={!p.members.some(m=>m.available)}>{p.name} · {p.members.filter(m=>m.available).length}</option>)}</optgroup><optgroup label={t("device.fixedChoice")}>{proxies.map(p=><option key={p.id} value={`proxy:${p.id}`}>{p.name} · {p.host}:{p.port}</option>)}</optgroup></Select>
        <p className="hint">{t(!pools.length&&!proxies.length?"device.noRoutes":"device.routeHint")}</p>
        <label htmlFor="device-dns">{t("device.dns")}</label><input id="device-dns" type="url" pattern="https://.*" required value={draft.dns_url} placeholder="https://…/dns-query" spellCheck={false} onChange={e=>change({dns_url:e.target.value})} aria-describedby="device-dns-hint"/><p className="hint" id="device-dns-hint">{t("device.dnsHint")}</p>
        <details><summary>{t("device.advanced")}</summary><label htmlFor="device-ca">{t("device.certificate")}</label><textarea id="device-ca" rows={4} value={draft.dns_ca_pem??""} spellCheck={false} onChange={e=>change({dns_ca_pem:e.target.value||null})}/></details>
      </fieldset>}
    </div><div className="modalFoot"><button type="button" disabled={busy} onClick={()=>void close()}>{t("device.cancel")}</button><button type="submit" className="primary" disabled={loading||busy||!node||!draft.name.trim()||!draft.dns_url||!draft.proxy_id&&!draft.pool_id}>{t(busy?"device.saving":"device.save")}</button></div>
  </form></div></>;
}

function DeviceScreen({device,onClose}:{device:CloudDevice;onClose:()=>void}){
  const {t,say}=useI18n();const [image,setImage]=useState<string|null>(null);const [error,setError]=useState<string|null>(null);const [commandError,setCommandError]=useState<string|null>(null);const [busy,setBusy]=useState(false);
  const [text,setText]=useState("");const [notice,setNotice]=useState<"device.installed"|"device.textEntered"|null>(null);const [landscape,setLandscape]=useState(false);
  const guard=useRef(false),capturing=useRef(false),alive=useRef(true);const previous=useRef(document.activeElement as HTMLElement|null);
  const sayRef=useRef(say);sayRef.current=say;
  const drag=useRef<{x:number;y:number;at:number}|null>(null);
  const capture=useCallback(async()=>{if(capturing.current||guard.current||device.state!=="running"||document.hidden)return;capturing.current=true;
    try{const result=await api.deviceCall<{png:string}>(device,{action:"screenshot"});if(alive.current){setImage(`data:image/png;base64,${result.png}`);setError(null);}}
    catch(e){if(alive.current)setError(sayRef.current(e));}finally{capturing.current=false;}
  },[device.id,device.generation,device.state]);
  useEffect(()=>{alive.current=true;void capture();const timer=setInterval(()=>void capture(),1500);return()=>{alive.current=false;clearInterval(timer);};},[capture]);
  useEffect(()=>()=>{previous.current?.isConnected&&previous.current.focus();},[]);
  const work=async(action:()=>Promise<unknown>)=>{if(guard.current)return;guard.current=true;setBusy(true);setCommandError(null);setNotice(null);try{await action();}catch(e){if(alive.current)setCommandError(say(e));}finally{guard.current=false;if(alive.current){setBusy(false);void capture();}}};
  const command=(command:Record<string,unknown>)=>work(()=>api.deviceCall(device,command));
  const ready=device.state==="running";
  const point=(element:HTMLImageElement,x:number,y:number)=>{const box=element.getBoundingClientRect();return {x:Math.max(0,Math.min(element.naturalWidth-1,Math.round((x-box.left)*element.naturalWidth/box.width))),y:Math.max(0,Math.min(element.naturalHeight-1,Math.round((y-box.top)*element.naturalHeight/box.height)))};};
  return <div className="scrim"><section className="modal deviceViewer" role="dialog" aria-modal="true" aria-labelledby="device-screen-title" onKeyDown={e=>{trap(e);if(e.key==="Escape"&&!busy){e.preventDefault();e.stopPropagation();onClose();}}}>
    <header className="modalHead"><div><h2 id="device-screen-title">{device.name}</h2><span className={`deviceState is-${device.state}`}>{t(`device.state.${device.state}`)}</span></div><button autoFocus disabled={busy} onClick={onClose}>{t("device.closeScreen")}</button></header>
    <div className="modalBody deviceViewerBody"><div className="devicePhone">
      {ready&&image?<button className="deviceTouch" disabled={busy} aria-label={t("device.screen")} onKeyDown={e=>{if(e.key==="Backspace"){e.preventDefault();void command({action:"key",key:"back"});}}}>
        <img src={image} alt={t("device.screen")} draggable={false} onPointerDown={e=>{if(busy)return;e.preventDefault();e.currentTarget.setPointerCapture(e.pointerId);drag.current={...point(e.currentTarget,e.clientX,e.clientY),at:Date.now()};}}
          onPointerCancel={()=>{drag.current=null;}} onPointerUp={e=>{const start=drag.current;drag.current=null;if(!start||busy)return;const end=point(e.currentTarget,e.clientX,e.clientY);
            if(Math.hypot(start.x-end.x,start.y-end.y)<12)void command({action:"tap",x:end.x,y:end.y});else void command({action:"swipe",x1:start.x,y1:start.y,x2:end.x,y2:end.y,duration:Math.max(50,Math.min(2000,Date.now()-start.at))});}}/>
      </button>:<p role="status">{t(ready?"device.screenLoading":"device.screenStopped")}</p>}
    </div><div className="deviceControls">
      {error&&<p className="error" role="alert">{error}</p>}
      {commandError&&<p className="error" role="alert">{commandError}</p>}
      <fieldset disabled={busy||!ready}><div className="deviceNavigation">{(["back","home","recent"] as const).map(key=><button key={key} onClick={()=>void command({action:"key",key})}>{t(`device.${key}`)}</button>)}</div>
        <button onClick={()=>void work(async()=>{await api.deviceCall(device,{action:"rotate",landscape:!landscape});if(alive.current)setLandscape(!landscape);})}>{t("device.rotate")}</button>
        <button onClick={()=>void work(async()=>{const result=await api.deviceInstall(device);if(alive.current)setNotice(result?.installed?"device.installed":null);})}>{t("device.install")}</button>
        <form onSubmit={e=>{e.preventDefault();void work(async()=>{await api.deviceCall(device,{action:"text",text});if(alive.current){setText("");setNotice("device.textEntered");}});}}><label htmlFor="device-input">{t("device.text")}</label><textarea id="device-input" maxLength={8192} rows={3} value={text} onChange={e=>{const value=e.target.value;e.currentTarget.setCustomValidity([...value].length>4096?t("device.inputLimit"):"");setText(value);setNotice(null);}} aria-describedby="device-input-hint"/><p className="hint" id="device-input-hint">{t("device.textHint")}</p><button disabled={!text.length||[...text].length>4096||busy||!ready}>{t("device.sendText")}</button></form>
      </fieldset>{busy&&<p role="status">{t("device.working")}</p>}{notice&&<p className="notice" role="status">{t(notice)}</p>}
      <p className="hint">{t("device.dnsHint")}</p>
    </div></div>
  </section></div>;
}
