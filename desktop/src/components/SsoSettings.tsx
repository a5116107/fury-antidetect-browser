// SPDX-License-Identifier: AGPL-3.0-or-later
import {useCallback,useEffect,useState} from "react";
import {api,type SsoBinding,type SsoProvider} from "../api";
import {useI18n,type Key} from "../i18n";
import {withStepUp} from "../stepUp";
import {Select} from "./Select";
import {useAsk} from "./Ask";
import {useProxyDialog} from "../proxyDialog";

type Member={user_id:string;email:string};
export function SsoSettings({isOwner,members}:{isOwner:boolean;members:Member[]}) {
  const {t,say}=useI18n();const {ask,dialog}=useAsk();
  const [provider,setProvider]=useState<SsoProvider|null>(null);
  const [saved,setSaved]=useState<SsoProvider|null>(null);
  const [bindings,setBindings]=useState<SsoBinding[]>([]);
  const [loading,setLoading]=useState(true),[busy,setBusy]=useState(false);
  const [error,setError]=useState<string|null>(null),[note,setNote]=useState<string|null>(null);
  const [member,setMember]=useState(""),[subject,setSubject]=useState("");
  const [editing,setEditing]=useState(false);
  const explain=(reason:unknown)=>{
    const e=reason as {code?:string;body?:{reason?:string;message?:string}};
    const key=e?.code??e?.body?.reason??e?.body?.message;
    return key?.startsWith("sso.")?t(key as Key):say(reason);
  };
  const load=useCallback(async()=>{
    setLoading(true);setError(null);
    try{
      const [config,list,me]=await Promise.all([api.ssoConfiguration(),api.ssoBindings(),api.me()]);
      setSaved(config.provider);setBindings(list.bindings);
      setProvider(config.provider??{org_id:me.org_id,slug:"",label:"",issuer:"",client_id:"",redirect_uri:"",enabled:false,revision:"00000000-0000-0000-0000-000000000000"});
    }catch(reason){setError(explain(reason));}
    finally{setLoading(false);}
  },[]);
  useEffect(()=>{void load();},[load]);
  const dirty=provider!==null&&JSON.stringify(provider)!==JSON.stringify(saved??{...provider,slug:"",label:"",issuer:"",client_id:"",redirect_uri:"",enabled:false});
  const close=async()=>{
    if(busy)return;
    if((dirty||subject)&&await ask({title:t("ux.settingsUnsaved"),confirmLabel:t("ux.draftDiscard"),danger:true})===null)return;
    setEditing(false);setSubject("");setMember("");setError(null);setNote(null);
    if(dirty)await load();
  };
  const modal=useProxyDialog<HTMLDivElement>(()=>void close(),editing);
  useEffect(()=>{
    const guard=(event:BeforeUnloadEvent)=>{if(dirty||subject||busy){event.preventDefault();event.returnValue="";}};
    window.addEventListener("beforeunload",guard);return()=>window.removeEventListener("beforeunload",guard);
  },[dirty,subject,busy]);
  const update=<K extends keyof SsoProvider>(key:K,value:SsoProvider[K])=>{if(provider){setProvider({...provider,[key]:value});setNote(null);setError(null);}};
  const submit=async(event:React.FormEvent)=>{
    event.preventDefault();if(!provider||busy)return;
    if(await ask({title:t("sso.saveConfirm"),detail:t("sso.saveDetail"),confirmLabel:t("sso.save"),danger:true})===null)return;
    setBusy(true);setError(null);setNote(null);
    try{const result=await withStepUp(ask,t,()=>api.ssoConfiguration(provider));if(!result)return;setProvider(result.provider);setSaved(result.provider);setNote(t("sso.saved"));}
    catch(reason){setError(explain(reason));}finally{setBusy(false);}
  };
  const bind=async(event:React.FormEvent)=>{
    event.preventDefault();if(busy)return;setBusy(true);setError(null);setNote(null);
    try{const result=await withStepUp(ask,t,()=>api.ssoBind(member,subject.trim()));if(!result)return;setBindings((await api.ssoBindings()).bindings);setSubject("");setMember("");setNote(t("sso.bound"));}
    catch(reason){setError(explain(reason));}finally{setBusy(false);}
  };
  const unbind=async(binding:SsoBinding)=>{
    if(await ask({title:t("sso.unbindConfirm"),detail:t("sso.unbindDetail"),confirmLabel:t("sso.unbind"),danger:true})===null)return;
    setBusy(true);setError(null);setNote(null);
    try{const result=await withStepUp(ask,t,()=>api.ssoUnbind(binding.id));if(!result)return;setBindings((await api.ssoBindings()).bindings);}
    catch(reason){setError(explain(reason));}finally{setBusy(false);}
  };
  const fields:[keyof Pick<SsoProvider,"slug"|"label"|"issuer"|"client_id"|"redirect_uri">,Key][]=[
    ["slug","sso.workspace"],["label","sso.label"],["issuer","sso.issuer"],["client_id","sso.client"],["redirect_uri","sso.callback"],
  ];
  return <section aria-labelledby="sso-settings-title">
    {dialog}<h2 id="sso-settings-title" className="sectionTitle">{t("sso.policy")}</h2><p className="hint">{t("sso.policyHint")}</p>
    {loading?<p role="status" className="hint">{t("ext.loading")}</p>:provider&&!editing&&<>
      <p className="hint">{t(saved?.enabled?"sso.enabled":"sso.disabled")}</p>
      {saved&&<p className="hint">{saved.label} · {saved.slug} · {bindings.length} {t("sso.bindings")}</p>}
      <button type="button" onClick={()=>setEditing(true)}>{t("sso.configure")}</button>
    </>}
    {editing&&provider&&<div className="scrim" onMouseDown={event=>{if(event.target===event.currentTarget)void close();}}>
      <div className="palette ssoSettingsDialog" ref={modal} role="dialog" aria-modal="true" aria-labelledby="sso-configure-title">
      <h2 id="sso-configure-title">{t("sso.policy")}</h2>
      <form onSubmit={e=>void submit(e)}>
        <fieldset disabled={busy||!isOwner} style={{border:0,padding:0,margin:0,minWidth:0}}>
          {fields.map(([key,label])=><div className="field" key={key}>
            <label htmlFor={`sso-${key}`}>{t(label)}</label><input id={`sso-${key}`} value={provider[key]} required maxLength={key==="slug"?64:key==="label"?80:2048}
              type={key==="issuer"||key==="redirect_uri"?"url":"text"} spellCheck={false} autoComplete="off" onChange={e=>update(key,e.target.value)}/>
          </div>)}
          <p className="hint">{t("sso.callbackHint")}</p>
          <label className="ssoToggle"><input type="checkbox" checked={provider.enabled} onChange={e=>update("enabled",e.target.checked)}/>{t("sso.enable")}</label>
        </fieldset>
        {isOwner&&<button type="submit" className="primary" disabled={busy||!dirty||fields.some(([key])=>!provider[key].trim())}>{t("sso.save")}</button>}
      </form>
      <h3 className="sectionTitle">{t("sso.bindings")}</h3><p className="hint">{t("sso.subjectHint")}</p>
      {bindings.length===0?<p className="empty pad">{t("sso.noBindings")}</p>:<div className="tableScroll"><table className="grid"><thead><tr>
        <th>{t("sso.member")}</th><th>{t("sso.subject")}</th><th/></tr></thead><tbody>{bindings.map(binding=><tr key={binding.id}>
          <td>{binding.email}</td><td className="mono small" style={{overflowWrap:"anywhere"}}>{binding.subject}</td><td className="actions">{isOwner&&<button type="button" className="danger" disabled={busy} onClick={()=>void unbind(binding)}>{t("sso.unbind")}</button>}</td>
        </tr>)}</tbody></table></div>}
      {isOwner&&<form onSubmit={e=>void bind(e)}>
        <fieldset disabled={busy||!saved||dirty} style={{border:0,padding:0,margin:0,minWidth:0}}>
          <div className="field"><label htmlFor="sso-member">{t("sso.member")}</label><Select id="sso-member" value={member} onChange={e=>setMember(e.target.value)}>
            <option value="">{t("sso.member")}</option>{members.filter(m=>!bindings.some(b=>b.user_id===m.user_id)).map(m=><option key={m.user_id} value={m.user_id}>{m.email}</option>)}
          </Select></div><div className="field"><label htmlFor="sso-subject">{t("sso.subject")}</label><input id="sso-subject" value={subject} maxLength={255} autoComplete="off" spellCheck={false} onChange={e=>setSubject(e.target.value)}/></div>
          <button type="submit" className="primary" disabled={!member||!subject.trim()}>{t("sso.bind")}</button>
        </fieldset>
      </form>}
      {error&&<div role="alert" className="notice warnBar">{error}</div>}
      {note&&<p role="status" className="notice">{note}</p>}
      <button type="button" className="quiet" disabled={busy} onClick={()=>void close()}>{t("ui.done")}</button>
      </div>
    </div>}
    {error&&!editing&&<div role="alert" className="notice warnBar">{error}<button type="button" onClick={()=>void load()}>{t("app.retry")}</button></div>}
  </section>;
}
