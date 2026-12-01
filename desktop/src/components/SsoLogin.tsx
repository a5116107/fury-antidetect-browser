// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect,useRef,useState} from "react";
import {api} from "../api";
import {useI18n,type Key} from "../i18n";
import {Brand} from "./Brand";

export function SsoLogin({onSuccess,onBack,version}:{onSuccess:()=>void;onBack:()=>void;version?:string}) {
  const {t,say}=useI18n();
  const [workspace,setWorkspace]=useState("");
  const [url,setUrl]=useState("");
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState<string|null>(null);
  const [challenge,setChallenge]=useState<string|null>(null);
  const [code,setCode]=useState("");
  const live=useRef(true);
  const polling=useRef(false);
  const report=(reason:unknown)=>{
    const err=reason as {code?:string;body?:{reason?:string}};
    const key=err?.code??err?.body?.reason;
    return key?.startsWith("sso.")?t(key as Key):say(reason);
  };
  useEffect(()=>{live.current=true;return()=>{live.current=false;void api.ssoCancel();};},[]);
  const complete=async()=>{
    const outcome=await api.ssoComplete(challenge,code);
    if(!live.current)return;
    if(outcome.challenge){setChallenge(outcome.challenge);setUrl("");return;}
    if(outcome.must_enrol_totp)sessionStorage.setItem("fury.mustEnrolTotp","1");
    onSuccess();
  };
  const check=async()=>{
    if(polling.current||busy||!url)return;
    polling.current=true;
    try{
      const progress=await api.ssoStatus();
      if(!live.current)return;
      if(progress.state==="ready"){setBusy(true);await complete();}
      else if(progress.state==="failed"){setError(t((progress.code??"sso.invalidIdentity") as Key));setUrl("");await api.ssoCancel();}
    }catch(reason){if(live.current){setError(report(reason));setUrl("");await api.ssoCancel();}}
    finally{polling.current=false;if(live.current)setBusy(false);}
  };
  useEffect(()=>{
    if(!url||challenge||busy)return;
    const timer=window.setInterval(()=>void check(),2000);
    return()=>window.clearInterval(timer);
  },[url,challenge,busy]);
  const submit=async(event:React.FormEvent)=>{
    event.preventDefault();if(busy)return;setBusy(true);setError(null);
    try{
      if(challenge){await complete();return;}
      const started=await api.ssoBegin(workspace.trim());
      if(!live.current){await api.ssoCancel();return;}
      setUrl(started.authorize_url);
    }catch(reason){setError(challenge&&(reason as {status?:number})?.status===401?t("auth.wrongCode"):report(reason));}
    finally{if(live.current)setBusy(false);}
  };
  const back=async()=>{if(busy)return;setBusy(true);try{await api.ssoCancel();onBack();}finally{if(live.current)setBusy(false);}};
  return <form className="login" onSubmit={submit} aria-label={t("sso.title")}>
    <Brand version={version}/><h1 className="sectionTitle">{t("sso.title")}</h1>
    <p className="hint">{t("sso.explain")}</p>
    {!url&&!challenge&&<label>{t("sso.workspace")}<input aria-label={t("sso.workspace")} autoFocus autoComplete="organization"
      value={workspace} maxLength={64} disabled={busy} onChange={e=>setWorkspace(e.target.value)}/></label>}
    {url&&<><p role="status">{t("sso.waiting")}</p><p className="hint">{t("sso.return")}</p>
      <a className="ssoBrowserLink" href={url} onClick={event=>{event.preventDefault();if(!busy)void api.openUrl(url).catch(reason=>setError(report(reason)));}}>{t("sso.reopen")}</a>
      <button type="button" className="quiet" disabled={busy} onClick={()=>void check()}>{t("sso.check")}</button></>}
    {challenge&&<label>{t("sso.code")}<input aria-label={t("sso.code")} autoFocus inputMode="numeric" autoComplete="one-time-code"
      maxLength={6} disabled={busy} value={code} onChange={e=>setCode(e.target.value.replace(/\D/g,""))}/></label>}
    {error&&<p className="error" role="alert">{error}</p>}
    {!url&&<button type="submit" disabled={busy||(challenge?code.length!==6:workspace.trim().length<3)}>{t(challenge?"sso.confirm":"sso.continue")}</button>}
    <button type="button" className="quiet" disabled={busy} onClick={()=>void back()}>{t(url||challenge?"sso.cancel":"sso.back")}</button>
  </form>;
}
