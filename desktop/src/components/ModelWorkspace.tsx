// SPDX-License-Identifier: AGPL-3.0-or-later
// Composer layout adapted from Ruixen UI, MIT; pinned source/license in NOTICE.
import {useEffect,useRef,useState} from "react";
import {api} from "../api";
import {useI18n,type Key} from "../i18n";
import {clearModelReference,modelReference,modelRequestId,modelTerminal,modelRepairSource,modelScriptDiff,retainModelReference,type ModelConnection,type ModelRepair,type ModelStart,type ModelTool,type ModelTurn} from "../model";
import {useAsk} from "./Ask";

function ModelEditor({connection,onClose,onSaved}:{connection:ModelConnection|null;onClose:()=>void;onSaved:(value:ModelConnection)=>void}) {
  const {t,say}=useI18n(); const {ask,dialog,cancel}=useAsk();
  const [name,setName]=useState(connection?.name??""),[address,setAddress]=useState(connection?.base_url??""),[model,setModel]=useState(connection?.model??"");
  const [key,setKey]=useState(""),[clearKey,setClearKey]=useState(false),[busy,setBusy]=useState(false),[error,setError]=useState<string|null>(null);
  const lock=useRef(false),id=useRef(connection?.id??crypto.randomUUID());
  useEffect(()=>()=>cancel(),[cancel]);
  const save=async()=>{
    if(lock.current)return;lock.current=true;setBusy(true);setError(null);
    try{
      const url=new URL(address);
      const local=/^127\./.test(url.hostname)||url.hostname==="[::1]";
      if(!local&&await ask({title:t("model.remote"),detail:`${t("model.remoteDetail")}\n\n${address}\n${model}`,confirmLabel:t("model.save")})===null)return;
      const value=await api.model<ModelConnection>("connections.save",{id:id.current,expected_revision:connection?.revision??0,
        name,base_url:address,model,ack_remote:!local,...(key?{key}:{}),clear_key:clearKey,timeout_secs:connection?.timeout_secs??60});
      setKey("");onSaved(value);
    }catch(problem){setError(say(problem));}finally{setBusy(false);lock.current=false;}
  };
  return <section className="modelEditor settingsGroup" aria-label={t(connection?"model.edit":"model.new")}>
    <h2>{t(connection?"model.edit":"model.new")}</h2><p className="hint">{t("model.local")}</p>
    {error&&<p className="notice warnBar" role="alert">{error}</p>}
    <form onSubmit={event=>{event.preventDefault();void save();}}>
      <label>{t("model.name")}<input aria-label={t("model.name")} required maxLength={160} value={name} disabled={busy} onChange={e=>setName(e.target.value)} autoFocus/></label>
      <label>{t("model.address")}<input aria-label={t("model.address")} required type="url" maxLength={2048} value={address} disabled={busy} onChange={e=>setAddress(e.target.value)} spellCheck={false}/></label>
      <label>{t("model.id")}<input aria-label={t("model.id")} required maxLength={256} value={model} disabled={busy} onChange={e=>setModel(e.target.value)} spellCheck={false}/></label>
      <label>{t("model.key")}<input aria-label={t("model.key")} type="password" autoComplete="new-password" minLength={8} maxLength={4096} value={key} disabled={busy||clearKey} onChange={e=>setKey(e.target.value)}/></label>
      {connection?.has_key&&<><p className="hint">{t("model.replaceKey")}</p><label className="check"><input type="checkbox" checked={clearKey} disabled={busy} onChange={e=>{setClearKey(e.target.checked);setKey("");}}/>{t("model.clearKey")}</label></>}
      <div className="modelActions"><button type="submit" className="primary" disabled={busy||!name.trim()||!address.trim()||!model.trim()}>{t("model.save")}</button>
      <button type="button" className="ghost" disabled={busy} onClick={()=>{setKey("");onClose();}}>{t("ui.cancel")}</button></div>
    </form>{dialog}
  </section>;
}

export function ModelWorkspace({repair}:{repair?:ModelRepair}={}) {
  const {t,say}=useI18n(); const {ask,dialog,cancel}=useAsk();
  const [connections,setConnections]=useState<ModelConnection[]>([]),[catalog,setCatalog]=useState<ModelTool[]>([]),[selected,setSelected]=useState(()=>modelReference()?.connection_id??"");
  const [editing,setEditing]=useState<ModelConnection|null|undefined>(),[loading,setLoading]=useState(true),[error,setError]=useState<string|null>(null),[notice,setNotice]=useState<string|null>(null);
  const [prompt,setPrompt]=useState(""),[allowed,setAllowed]=useState<string[]>([]),[busy,setBusy]=useState(false),[polling,setPolling]=useState(true);
  const [requestId,setRequestId]=useState(()=>modelReference()?.request_id??""),[turn,setTurn]=useState<ModelTurn|null>(null),[retry,setRetry]=useState<ModelStart|null>(null);
  const [repairBase,setRepairBase]=useState<{source:string;language:ModelRepair["language"]}|null>(null),[repairRequest,setRepairRequest]=useState(""),[candidate,setCandidate]=useState<string|null>(null);
  const lock=useRef(false),alive=useRef(true),latest=useRef(turn);latest.current=turn;
  const input=useRef<HTMLTextAreaElement>(null);
  const current=connections.find(value=>value.id===selected);
  const active=Boolean(requestId&&(!turn||!modelTerminal(turn.state)));
  const repairCurrent=!!(repair&&repairBase&&repair.source===repairBase.source&&repair.language===repairBase.language);
  useEffect(()=>{setCandidate(null);},[requestId,repair?.source,repair?.language]);
  useEffect(()=>{alive.current=true;void refresh();return()=>{alive.current=false;cancel();};},[]);
  useEffect(()=>{const el=input.current;if(el){el.style.height="auto";el.style.height=Math.min(el.scrollHeight,384)+"px";}},[prompt]);
  useEffect(()=>{cancel();},[selected,turn?.pending?.confirmation_id,cancel]);
  async function refresh(){
    setLoading(true);setError(null);
    try{const [saved,tools]=await Promise.all([api.model<{connections:ModelConnection[]}>("connections.list"),api.model<{tools:ModelTool[]}>("tools")]);
      if(alive.current){setConnections(saved.connections);setCatalog(tools.tools);setSelected(value=>saved.connections.some(item=>item.id===value)?value:saved.connections[0]?.id??"");}
    }catch(problem){if(alive.current)setError(say(problem));}finally{if(alive.current)setLoading(false);}
  }
  useEffect(()=>{
    if(!requestId||!polling||turn&&modelTerminal(turn.state))return;
    let live=true,timer:ReturnType<typeof setTimeout>|undefined;
    const read=async()=>{
      try{const value=await api.model<ModelTurn>("turn.status",{request_id:requestId});if(!live)return;setTurn(value);setRetry(null);timer=setTimeout(()=>void read(),350);}
      catch(problem){if(live){setPolling(false);setError(say(problem));}}
    };void read();return()=>{live=false;clearTimeout(timer);};
  },[requestId,polling,turn?.state]);
  async function action(work:()=>Promise<void>){
    if(lock.current)return;lock.current=true;setBusy(true);setError(null);setNotice(null);
    try{await work();}catch(problem){if(alive.current)setError(say(problem));}finally{if(alive.current)setBusy(false);lock.current=false;}
  }
  const remember=(id:string,connection:string)=>{retainModelReference({request_id:id,connection_id:connection});setRequestId(id);setTurn(null);setPolling(false);};
  const check=async()=>{
    if(!requestId)return;
    const value=await api.model<ModelTurn>("turn.status",{request_id:requestId});setTurn(value);setRetry(null);setPolling(true);setError(null);
  };
  const send=()=>void action(async()=>{
    if(!current||active||!prompt.trim())return;
    const text=prompt,tools=repair?[]:[...allowed],connection=current;
    const detail=`${t("model.sendDetail")}\n\n${connection.name}\n${connection.base_url}\n${connection.model}\n\n${tools.join(", ")||t("model.none")}\n\n${text}`;
    if(await ask({title:t("model.sendTitle"),detail,confirmLabel:t("model.send")})===null)return;
    const request:ModelStart={request_id:modelRequestId(),connection_id:connection.id,expected_revision:connection.revision,prompt:text,tools,ack_send:true,...(repair?{max_tokens:4096}:{})};
    setRepairRequest(repairCurrent?request.request_id:"");
    remember(request.request_id,connection.id);setRetry(request);
    try{const value=await api.model<ModelTurn>("turn.start",request);setTurn(value);setRetry(null);setPolling(true);setPrompt("");}
    catch(problem){try{await checkId(request.request_id);}catch{setPolling(false);}throw problem;}
  });
  const checkId=async(id:string)=>{const value=await api.model<ModelTurn>("turn.status",{request_id:id});setTurn(value);setRetry(null);setPolling(true);};
  const test=()=>void action(async()=>{
    if(!current||active)return;
    if(await ask({title:t("model.test"),detail:`${t("model.testDetail")}\n\n${current.base_url}\n${current.model}`,confirmLabel:t("model.test")})===null)return;
    const id=modelRequestId();setRepairRequest("");remember(id,current.id);
    try{setTurn(await api.model<ModelTurn>("connections.test",{request_id:id,connection_id:current.id,expected_revision:current.revision,ack_send:true}));setPolling(true);}
    catch(problem){try{await checkId(id);}catch{setPolling(false);}throw problem;}
  });
  const confirm=()=>void action(async()=>{
    const pending=turn?.pending,connection=connections.find(v=>v.id===turn?.connection_id&&v.revision===turn?.revision);
    if(!pending||!connection)return;
    if(await ask({title:t("model.confirmToolTitle"),detail:`${t("model.confirmToolDetail")}\n\n${connection.base_url}\n${connection.model}\n\n${pending.name}\n${JSON.stringify(pending.arguments,null,2)}`,confirmLabel:t("model.confirmToolAction"),danger:true})===null)return;
    if(latest.current?.pending?.confirmation_id!==pending.confirmation_id)return;
    try{setTurn(await api.model<ModelTurn>("turn.confirm",{request_id:requestId,confirmation_id:pending.confirmation_id,ack:true}));setPolling(true);}
    catch(problem){try{await check();}catch{setPolling(false);}throw problem;}
  });
  return <div className="modelWorkspace settings" aria-label={t("model.workspace")}>
    <section className="settingsGroup" aria-label={t("model.connections")}>
      <div className="modelActions"><h2>{t("model.connections")}</h2><button className="ghost" disabled={busy||editing!==undefined} onClick={()=>setEditing(null)}>{t("model.new")}</button>
        <button className="ghost" disabled={busy||loading} onClick={()=>void refresh()}>{t("bar.refresh")}</button></div>
      {loading&&<p role="status">{t("model.loading")}</p>}
      {!loading&&!connections.length&&<p>{t("model.empty")}</p>}
      {connections.length>0&&<><label>{t("model.choose")}<select aria-label={t("model.choose")} value={selected} disabled={busy} onChange={e=>{cancel();setSelected(e.target.value);setAllowed([]);setEditing(undefined);}}>
        <option value="">{t("model.choose")}</option>{connections.map(value=><option key={value.id} value={value.id}>{value.name} · {value.model}</option>)}</select></label>
        {current&&<><p className="modelDestination mono">{current.base_url}</p><p className="hint">{t(current.has_key?"model.keySaved":"model.noKey")}</p>
        <div className="modelActions"><button className="ghost" disabled={busy||editing!==undefined} onClick={()=>{cancel();setEditing(current);}}>{t("model.edit")}</button>
        <button className="ghost" disabled={busy||active||editing!==undefined} onClick={test}>{t("model.test")}</button>
        <button className="ghost dangerText" disabled={busy||editing!==undefined} onClick={()=>void action(async()=>{
          if(await ask({title:t("model.remove"),detail:`${t("model.removeDetail")}\n\n${current.name}\n${current.base_url}`,confirmLabel:t("model.remove"),danger:true})===null)return;
          await api.model("connections.remove",{id:current.id,expected_revision:current.revision,ack:true});setSelected("");setAllowed([]);await refresh();if(requestId)await check();
        })}>{t("model.remove")}</button></div></>}
      </>}
    </section>
    {editing!==undefined&&<ModelEditor key={editing?.id??"new"} connection={editing} onClose={()=>setEditing(undefined)} onSaved={value=>{
      setEditing(undefined);setConnections(items=>[...items.filter(v=>v.id!==value.id),value]);setSelected(value.id);setAllowed([]);setNotice(t("model.saved"));if(requestId)void check().catch(problem=>setError(say(problem)));
    }}/>}
    {notice&&<p className="notice" role="status">{notice}</p>}
    {error&&<p className="notice warnBar" role="alert">{error}</p>}
    {repair&&<section className="settingsGroup" aria-label={t("model.repair")}><h2>{t("model.repair")}</h2><p>{t("model.repairHint")}</p>
      <button className="ghost" disabled={busy||active||repair.disabled} onClick={()=>{
        const text=`Repair the following ${repair.language} script. Return only a JSON object with exactly one field, source, containing the complete replacement source string. Do not call tools.\n${JSON.stringify({language:repair.language,source:repair.source},null,2)}`;
        if(new TextEncoder().encode(text).length>32768){setError(t("model.repairTooLarge"));return;}
        setRepairBase({source:repair.source,language:repair.language});setRepairRequest("");setCandidate(null);setPrompt(text);setAllowed([]);setError(null);
      }}>{t("model.repairPrepare")}</button>
      {repairBase&&!repairCurrent&&<p className="notice warnBar">{t("model.repairStale")}</p>}
      {repairRequest===requestId&&turn?.state==="completed"&&<button className="ghost" disabled={busy||repair.disabled||!repairCurrent||turn.finish!=="stop"||!turn.content_retained} onClick={()=>{
        const source=modelRepairSource(turn.text);if(source===null){setError(t("model.repairFormat"));return;}
        if(source===repairBase?.source){setError(t("model.repairUnchanged"));return;}setCandidate(source);setError(null);
      }}>{t("model.repairReview")}</button>}
      {candidate!==null&&repairBase&&<><pre className="modelResponse mono" aria-label={t("model.repairDiff")}>{modelScriptDiff(repairBase.source,candidate)}</pre><p className="hint">{t("model.repairDiffHint")}</p>
        <button className="primary" disabled={busy||repair.disabled||!repairCurrent} onClick={()=>void action(async()=>{
          if(await ask({title:t("model.repairApply"),detail:t("model.repairApplyHint"),confirmLabel:t("model.repairApply"),danger:true})===null)return;
          await repair.onApply(repairBase.source,candidate,repairBase.language);setCandidate(null);setRepairBase(null);setRepairRequest("");setNotice(t("model.repairApplied"));
        })}>{t("model.repairApply")}</button><button className="ghost" disabled={busy} onClick={()=>setCandidate(null)}>{t("ui.cancel")}</button></>}
    </section>}
    <section className="settingsGroup modelTask" aria-label={t("model.result")}>
      {turn&&<><div className="modelActions"><h2>{t("model.result")}</h2><span role="status">{t(`model.state.${turn.state}` as Key)}</span></div>
        <p className="hint mono modelDestination">{turn.model} · {turn.request_id}</p>
        {!turn.content_retained&&<p className="notice">{t("model.lostContent")}</p>}
        {turn.state==="unknown"&&<p className="notice warnBar">{t("model.uncertain")}</p>}
        {turn.finish==="length"&&<p className="notice warnBar">{t("model.truncated")}</p>}
        {turn.code&&<p className="notice warnBar">{say({code:turn.code,message:turn.code})}</p>}
        {turn.retry_after_secs&&<p>{t("model.wait",{seconds:turn.retry_after_secs})}</p>}
        <pre className="modelResponse" aria-label={t("model.result")}>{turn.text||t("model.noText")}</pre>
        {turn.tools.length>0&&<ul className="modelReceipts">{turn.tools.map((tool,index)=><li key={index}><code>{tool.name}</code> · {tool.state}</li>)}</ul>}
        {turn.pending&&<div className="modelPending"><strong>{turn.pending.name}</strong><pre>{JSON.stringify(turn.pending.arguments,null,2)}</pre>
          <button className="primary" disabled={busy||!connections.some(v=>v.id===turn.connection_id&&v.revision===turn.revision)} onClick={confirm}>{t("model.confirmTool")}</button></div>}
      </>}
      {requestId&&<div className="modelActions"><button className="ghost" disabled={busy} onClick={()=>void action(check)}>{t("model.refresh")}</button>
        {active&&<button className="ghost" disabled={busy} onClick={()=>void action(async()=>{setTurn(await api.model<ModelTurn>("turn.stop",{request_id:requestId}));setPolling(true);})}>{t("model.stop")}</button>}
        {retry&&<button className="ghost" disabled={busy} onClick={()=>void action(async()=>{setTurn(await api.model<ModelTurn>("turn.start",retry));setRetry(null);setPolling(true);setPrompt("");})}>{t("model.retry")}</button>}
        {(!active||!polling)&&<button className="ghost" disabled={busy} onClick={()=>void action(async()=>{
          if((!turn||turn.state==="unknown")&&await ask({title:t("model.newTask"),detail:t("model.newTaskDetail"),confirmLabel:t("model.newTask"),danger:true})===null)return;
          clearModelReference();setRequestId("");setTurn(null);setRetry(null);setPolling(true);
        })}>{t("model.newTask")}</button>}
      </div>}
    </section>
    {!repair&&<fieldset className="modelTools" disabled={busy||active||editing!==undefined}><legend>{t("model.tools")}</legend><p className="hint">{t("model.toolsHint")}</p>
      <div>{catalog.map(tool=><label className="check" key={tool.name} title={tool.description}><input type="checkbox" checked={allowed.includes(tool.name)} onChange={e=>setAllowed(items=>e.target.checked?[...items,tool.name]:items.filter(v=>v!==tool.name))}/><span>{tool.name}</span></label>)}</div>
    </fieldset>}
    <div className="modelComposer"><label htmlFor="model-prompt" className="srOnly">{t("model.prompt")}</label>
      <textarea id="model-prompt" ref={input} value={prompt} maxLength={32768} disabled={busy||active||editing!==undefined} placeholder={t("model.promptHint")} rows={3}
        onChange={e=>setPrompt(e.target.value)} onKeyDown={event=>{if(event.key==="Enter"&&(event.ctrlKey||event.metaKey)&&!event.nativeEvent.isComposing){event.preventDefault();send();}}}/>
      <div className="modelComposerActions"><span className="hint">{current?.name??t("model.choose")}</span><button className="primary" disabled={busy||active||editing!==undefined||!current||!prompt.trim()} onClick={send}>{t("model.send")}</button></div>
    </div>{dialog}
  </div>;
}
