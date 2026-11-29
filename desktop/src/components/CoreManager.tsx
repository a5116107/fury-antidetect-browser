// SPDX-License-Identifier: AGPL-3.0-or-later
// List/row action structure adapted from Jolly UI (MIT); see NOTICE.
import {useEffect,useRef,useState} from "react";
import {api,type CoreInventory,type CoreProgress,type CoreRelease} from "../api";
import {useI18n,type Key} from "../i18n";
import {useAsk} from "./Ask";
import {coresEnglish} from "../locales/cores";
import {engineName,isGeckoVersion} from "../browserEngine";

export function CoreManager({onBusy,onChanged}:{onBusy:(busy:boolean)=>void;onChanged:()=>Promise<void>}){
  const {t,say}=useI18n();const {ask,dialog}=useAsk();
  const [inventory,setInventory]=useState<CoreInventory|null>(null);const [progress,setProgress]=useState<CoreProgress|null>(null);
  const [problem,setProblem]=useState<string|null>(null);const [busy,setBusy]=useState(false);const guard=useRef(false);
  const loaded=useRef(false);const priorStage=useRef("");
  const refresh=async()=>{setInventory(await api.coreVersions());loaded.current=true;};
  useEffect(()=>{let alive=true;let timer:ReturnType<typeof setTimeout>;
    const tick=async()=>{try{const p=await api.coreProgress();if(!alive)return;setProgress(p);onBusy(p.running||guard.current);
      if(!p.running&&(!loaded.current||priorStage.current!==p.stage)){const value=await api.coreVersions();if(alive){setInventory(value);loaded.current=true;}}
      priorStage.current=p.stage;
    }catch(e){if(alive)setProblem(say(e));}if(alive)timer=setTimeout(()=>void tick(),1500);};
    void tick();return()=>{alive=false;clearTimeout(timer);onBusy(false);};
  },[]);
  const act=async(fn:()=>Promise<void>)=>{if(guard.current)return;guard.current=true;setBusy(true);setProblem(null);onBusy(true);
    try{await fn();await refresh();await onChanged();}catch(e){setProblem(say(e));}finally{guard.current=false;setBusy(false);void api.coreProgress().then(p=>onBusy(p.running),()=>onBusy(false));}};
  const install=(release:CoreRelease,offline:boolean)=>void act(async()=>{
    let path:string|null=null;if(offline){path=await api.pickCoreArchive();if(!path)return;}
    if(await ask({title:t("core.installTitle",{version:engineName(release.version)}),detail:t("core.installDetail"),confirmLabel:t("core.installConfirm")})===null)return;
    await api.coreInstall(release.version,path??undefined);setProgress(await api.coreProgress());
  });
  const working=busy||!!progress?.running;
  const errorKey=progress?.error?.match(/core\.[A-Za-z]+/)?.[0];
  const translated=(key:string)=>t(key as Key);
  return <section className="coreManager" aria-labelledby="core-title">{dialog}
    <header className="coreHead"><div><h2 id="core-title">{t("core.title")}</h2><p>{t("core.intro")}</p></div><button disabled={working} onClick={()=>void act(refresh)}>{t("core.reload")}</button></header>
    {problem&&<p className="error" role="alert">{problem}</p>}
    {progress?.stage&&<div className={`coreProgress ${progress.error?"warning":""}`} role="status" aria-live="polite">
      <strong>{progress.version&&`${engineName(progress.version)} · `}{translated(`core.stage.${progress.stage}`)}</strong>
      {progress.running&&progress.total>0&&<><progress max={progress.total} value={progress.downloaded}/><span>{(progress.downloaded/1024/1024).toFixed(1)} / {(progress.total/1024/1024).toFixed(1)} MB</span></>}
      {progress.error&&progress.stage!=="cancelled"&&<p>{translated(errorKey&&Object.hasOwn(coresEnglish,errorKey)?errorKey:"core.error")}</p>}
      {progress.running&&<p className="hint">{t("core.cancelHint")}</p>}
      {progress.running&&progress.stage!=="installing"&&<button disabled={busy} onClick={()=>void act(async()=>{await api.coreCancel();setProgress(await api.coreProgress());})}>{t("core.cancel")}</button>}
    </div>}
    {!inventory?<p role="status">{t("core.loading")}</p>:<>
      {inventory.installed.filter(r=>!r.managed&&!inventory.available.some(v=>v.version===r.version)).map(r=><div className="coreDefault" key={r.version}><strong>{engineName(r.version)}</strong><span>{t("core.default")}</span></div>)}
      {!inventory.available.length?<p>{t("core.unavailable")}</p>:<ul className="coreList" aria-label={t("core.title")}>{inventory.available.map(release=>{
        const installed=inventory.installed.find(r=>r.managed&&r.version===release.version);const usable=inventory.installed.some(r=>r.version===release.version&&r.valid);const isDefault=inventory.installed.some(r=>!r.managed&&r.version===release.version);
        return <li className="coreRow" key={release.version}><div className="coreIdentity"><strong>{engineName(release.version)}</strong>{isDefault&&<span className="coreDefaultTag">{t("core.default")}</span>}<p>{t("core.source",{release:release.release,size:Math.round(release.size/1024/1024)})}</p>{isGeckoVersion(release.version)&&<p className="hint">{t("core.geckoHint")}</p>}{!release.recommended&&!isGeckoVersion(release.version)&&<span className="hint">{t("core.old")}</span>}
          {installed&&!installed.valid&&<p className="error">{t("core.damaged")}</p>}{!!installed?.references&&<p>{t("core.references",{n:installed.references})}</p>}
          <details><summary>SHA-256</summary><code>{release.sha256}</code></details></div>
          <div className="coreActions"><button className={usable?"ghost":"primary"} disabled={working||usable} onClick={()=>install(release,false)}>{usable?t("core.installed"):installed?t("core.repair"):t("core.download")}</button>
          {!usable&&<button disabled={working} onClick={()=>install(release,true)}>{t("core.import")}</button>}
          {installed&&<button className="ghost" disabled={working||installed.references>0} title={installed.references?t("core.referenced"):undefined} onClick={()=>void act(async()=>{if(await ask({title:t("core.removeTitle",{version:engineName(release.version)}),detail:t("core.removeDetail"),confirmLabel:t("core.remove"),danger:true})!==null)await api.coreRemove(release.version);})}>{t("core.remove")}</button>}</div>
        </li>;
      })}</ul>}
    </>}
  </section>;
}
