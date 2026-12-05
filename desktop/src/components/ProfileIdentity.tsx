// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type IdentityCopy, type IdentityRecord, type IdentityReceipt, type IdentityStatus, type Profile } from "../api";
import { isGeckoVersion } from "../browserEngine";
import { useI18n, type Key } from "../i18n";

export function ProfileIdentity({profile,scope,onBusy,onSeed}:{profile:Profile;scope:string;onBusy:(value:boolean)=>void;onSeed:(seed:string)=>void}) {
  const {t,say}=useI18n();
  const [status,setStatus]=useState<IdentityStatus|null>(null),[record,setRecord]=useState<IdentityRecord|null>(null);
  const [mode,setMode]=useState<"copy"|"replace">("copy");
  const [copy,setCopy]=useState<IdentityCopy>({name:`${profile.name} · ${t("identity.copyName")}`,proxy:true,locale:true,start_urls:false,annotations:false});
  const [ack,setAck]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState<string|null>(null),[unknown,setUnknown]=useState(false);
  const [result,setResult]=useState<IdentityReceipt|null>(null),[restore,setRestore]=useState<IdentityRecord|null>(null);
  const [pending,setPending]=useState(false);
  const [checked,setChecked]=useState(false);
  const flight=useRef(false),alive=useRef(true),panel=useRef<HTMLElement>(null);
  const persist=(id:string,action:"prepare"|"commit"|"restore")=>sessionStorage.setItem(key,JSON.stringify({id,action}));
  const key=`fury.identity.pending:${scope}:${profile.origin}:${profile.id}`;
  const canEdit=profile.origin==="local"||profile.permissions.includes("edit_fingerprint");
  const gecko=isGeckoVersion(profile.overrides?.core_version);
  const canCopy=profile.origin==="local"||profile.permissions.includes("create_profile");
  useLayoutEffect(()=>{onBusy(busy);return()=>onBusy(false)},[busy,onBusy]);
  const run=async(action:()=>Promise<void>)=>{
    if(flight.current)return;flight.current=true;setBusy(true);setError(null);
    try{await action()}catch(e){if(alive.current){setError(say(e));const failure=e as {code?:string;status?:number};if((failure.code?.startsWith("identity.")&&failure.code!=="identity.unconfirmed")||((failure.status??0)>=400&&(failure.status??0)<500)){setUnknown(false);sessionStorage.removeItem(key);setPending(false)}}}finally{flight.current=false;if(alive.current)setBusy(false)}
  };
  const load=async()=>{
    const next=await api.identityStatus(profile.id,profile.origin);
    if(!alive.current)return;
    setStatus(next);
    setChecked(true);
    const pointer=sessionStorage.getItem(key);
    if(pointer){
      setPending(true);
      let request:{id:string;action:string};
      try{request=JSON.parse(pointer);if(typeof request.id!=="string"||typeof request.action!=="string")throw new Error()}catch{setUnknown(true);setError(t("identity.notFound"));return}
      const found=next.records.find(value=>value.plan.operation_id===request.id);
      if(found?.result&&(request.action!=="restore"||found.restored)){setResult(found.result);setRecord(found);setUnknown(false);sessionStorage.removeItem(key);setPending(false);if(found.plan.mode==="replace")onSeed(next.seed)}
      else if(found?.result&&request.action==="restore"){setRestore(found);setResult(null);setUnknown(false);sessionStorage.removeItem(key);setPending(false)}
      else if(found){setRecord(found);setMode(found.plan.mode);if(found.plan.copy)setCopy(found.plan.copy);setUnknown(false)}
      else{setUnknown(true);setError(t("identity.notFound"))}
    }
  };
  useEffect(()=>{alive.current=true;if(canEdit)void run(load);return()=>{alive.current=false}},[profile.id,profile.origin,scope]);
  const prepare=()=>run(async()=>{
    const requestId=crypto.randomUUID();persist(requestId,"prepare");setPending(true);setUnknown(true);setChecked(false);
    const next=await api.prepareIdentity(profile.id,profile.origin,{request_id:requestId,mode,copy:mode==="copy"?copy:null});
    if(!alive.current)return;
    setRecord(next);setResult(null);setRestore(null);setAck(false);setUnknown(false);panel.current?.focus();
  });
  const apply=()=>run(async()=>{
    const selected=restore??record;if(!selected||!ack)return;
    const expected=restore ? selected.result?.version : selected.plan.expected_version;if(!expected)return;
    persist(selected.plan.operation_id,restore?"restore":"commit");setPending(true);setUnknown(true);setChecked(false);
    const response=await api.confirmIdentity(profile.id,profile.origin,restore?"restore":"commit",{operation_id:selected.plan.operation_id,expected_version:expected,ack:true});
    if(!alive.current)return;
    setResult(response);setUnknown(false);setRestore(null);setAck(false);sessionStorage.removeItem(key);setPending(false);
    if(response.mode==="replace")onSeed(response.seed);
    await load();panel.current?.focus();
  });
  const back=()=>{setRecord(null);setResult(null);setRestore(null);setAck(false);setUnknown(false);sessionStorage.removeItem(key);setPending(false);panel.current?.focus()};
  const recovery=status?.records.filter(value=>value.plan.mode==="replace"&&value.result&&!value.restored)??[];
  return <section className="identityPanel" ref={panel} tabIndex={-1} aria-labelledby="identity-title" aria-busy={busy}>
    <h3 id="identity-title">{t("identity.title")}</h3>
    <p className="hint">{t("identity.hint")}</p>
    {!canEdit?<p role="status">{t("identity.noPermission")}</p>:<>
      {gecko&&<p className="warn" role="status">{t("identity.engineUnsupported")}</p>}
      {profile.running&&<p className="warn" role="status">{t("identity.running")}</p>}
      {error&&<p role="alert" className="error">{error}</p>}
      {busy&&<p role="status">{t("identity.working")}</p>}
      {!status&&!busy&&<button onClick={()=>void run(load)}>{t("api.retry")}</button>}
      {unknown&&<div className="verdict bad"><p>{t("identity.unknown")}</p><button disabled={busy} onClick={()=>void run(load)}>{t("identity.check")}</button>{checked&&<button disabled={busy} className="ghost" onClick={back}>{t("identity.back")}</button>}</div>}
      {result&&<div className="verdict good" role="status"><strong>{t(result.state==="restored"?"identity.restored":result.mode==="copy"?"identity.copied":"identity.applied")}</strong>
        <p className="hint">{t(result.mode==="copy"?"identity.copyData":"identity.keepData")}</p><code>{result.target_id}</code>
        <div><button disabled={busy} onClick={back}>{t("ui.done")}</button></div>
      </div>}
      {!record&&!restore&&!result&&status&&<fieldset disabled={busy||profile.running||unknown}>
        <legend>{t("identity.choose")}</legend>
        <label className="check"><input type="radio" name="identity-mode" checked={mode==="copy"} disabled={!canCopy} onChange={()=>setMode("copy")} />{t("identity.copy")}</label>
        <p className="hint">{t("identity.copyData")}</p>
        <label className="check"><input type="radio" name="identity-mode" checked={mode==="replace"} disabled={gecko} onChange={()=>setMode("replace")} />{t("identity.replace")}</label>
        {mode==="copy"?<div className="identityOptions">
          <label htmlFor="identity-name">{t("pd.name")}<input id="identity-name" maxLength={160} value={copy.name} onChange={e=>setCopy({...copy,name:e.target.value})}/></label>
          {(["proxy","locale","start_urls","annotations"] as const).map(option=><label className="check" key={option}><input type="checkbox" checked={copy[option]} onChange={e=>setCopy({...copy,[option]:e.target.checked})}/>{t(`identity.option.${option}`)}</label>)}
          <p className="hint">{t("identity.copyScope")}</p>
        </div>:<p className="warn">{t("identity.risk")}</p>}
        <button disabled={mode==="copy"&&(!canCopy||!copy.name.trim())} onClick={()=>void prepare()}>{t("identity.preview")}</button>
      </fieldset>}
      {record&&!result&&!restore&&<>
        <h4>{t("identity.review")}</h4><p className="hint">{t("identity.savedOnly")}</p>
        <table className="identityDiff"><thead><tr><th>{t("identity.field")}</th><th>{t("identity.before")}</th><th>{t("identity.after")}</th></tr></thead><tbody>
          {record.plan.fields.map(field=><tr key={field.key}><th scope="row">{t(`identity.field.${field.key}` as Key)}</th><td>{field.changed?<code>{JSON.stringify(field.before)}</code>:t("identity.unchanged")}</td><td>{field.changed?<code>{JSON.stringify(field.after)}</code>:t("identity.unchanged")}</td></tr>)}
        </tbody></table>
        <p className={record.plan.mode==="replace"?"warn":"hint"}>{t(record.plan.mode==="replace"?"identity.risk":"identity.copyData")}</p>
        <label className="check"><input type="checkbox" checked={ack} disabled={busy||unknown} onChange={e=>setAck(e.target.checked)}/>{t(record.plan.mode==="copy"?"identity.confirmCopy":"identity.confirmReplace")}</label>
        <div className="row"><button disabled={busy||unknown||!ack||profile.running} className={record.plan.mode==="replace"?"danger":"primary"} onClick={()=>void apply()}>{t(record.plan.mode==="copy"?"identity.applyCopy":"identity.applyReplace")}</button><button className="ghost" disabled={busy||unknown} onClick={back}>{t("identity.back")}</button></div>
      </>}
      {restore&&<div className="verdict bad"><h4>{t("identity.restoreTitle")}</h4><p>{t("identity.restoreRisk")}</p>
        <label className="check"><input type="checkbox" checked={ack} disabled={busy||unknown} onChange={e=>setAck(e.target.checked)}/>{t("identity.confirmRestore")}</label>
        <button className="danger" disabled={busy||unknown||!ack||profile.running} onClick={()=>void apply()}>{t("identity.restore")}</button><button className="ghost" disabled={busy||unknown} onClick={back}>{t("ui.cancel")}</button>
      </div>}
      {!record&&!restore&&!unknown&&recovery.length>0&&<details><summary>{t("identity.recovery",{n:recovery.length})}</summary><p className="hint">{t("identity.retention")}</p>
        {recovery.map(item=><div className="identityRecovery" key={item.plan.operation_id}><span>{new Date(item.plan.created_at*1000).toLocaleString()}</span>
          <button disabled={busy||profile.running||status?.version!==item.result?.version} title={status?.version!==item.result?.version?t("identity.changed"):undefined} onClick={()=>{setRestore(item);setAck(false);setResult(null)}}>{t("identity.restore")}</button></div>)}
      </details>}
      {pending&&!unknown&&record&&<p className="hint">{t("identity.pending")}</p>}
    </>}
  </section>;
}
