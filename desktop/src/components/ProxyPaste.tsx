// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
import { useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, isDesktop, type ImportProtocol, type ProxyDraft, type ProxyImportRow, type ProxyImportCheck, type ProxyImportResult, type ProxySourceView } from "../api";
import { dictionary, useI18n } from "../i18n";
import { runProxyBatch } from "../proxyBatch";
import { draftWriter, remainingDraft, readWithin } from "../proxyExperience";
import { useProxyDialog } from "../proxyDialog";
import { ProxyChecker } from "./ProxyChecker";
import { ProxyResult } from "./ProxyResult";
import { ProxySession } from "./ProxySession";
import { ProxySource } from "./ProxySource";
import { useAsk } from "./Ask";
import { Icon, IconButton } from "./Icon";

type Check = { pending?: boolean; queued?: boolean; result?: ProxyImportCheck };
/** Mixed formats always use the shared native parser. Drafts never use web storage. */
export function ProxyPaste({ scope, origin, initialMode="paste", onClose, onSaved }: { scope: string; origin: "local" | "team"; initialMode?:"paste"|"api"; onClose: () => void; onSaved: (result: ProxyImportResult) => void }) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const dict = dictionary();
  const [mode,setMode]=useState(initialMode);
  const modeRef=useRef(mode);modeRef.current=mode;
  const [source,setSource]=useState<ProxySourceView|null>(null);
  const [sourceBusy,setSourceBusy]=useState(false);
  const [sourceDirty,setSourceDirty]=useState(false);
  const [sourceRefresh,setSourceRefresh]=useState(0);
  const [text, setText] = useState("");
  const [prefix, setPrefix] = useState("");
  const [protocol, setProtocol] = useState<ImportProtocol>("auto");
  const [checker, setChecker] = useState("quick");
  const [custom, setCustom] = useState("");
  const checkerUrl = checker === "custom" ? custom.trim() : checker;
  const [rows, setRows] = useState<ProxyImportRow[]>([]);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [checks, setChecks] = useState<Map<number, Check>>(new Map());
  const [parsing, setParsing] = useState(false);
  const [previewFailed, setPreviewFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [imported, setImported] = useState<ProxyImportResult | null>(null);
  const [ready, setReady] = useState(false);
  const [draftState, setDraftState] = useState<"loading" | "saving" | "saved" | "error">("loading");
  const [draftError, setDraftError] = useState<string | null>(null);
  const [restoreAttempt, setRestoreAttempt] = useState(0);
  const controller = useRef<AbortController | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const discarded = useRef(false);
  const restoreSelection = useRef<number[] | undefined>(undefined);
  const parsedSource = useRef<string | null>(null);
  const snapshot = useRef<ProxyDraft | null>(null);
  const writer = useMemo(() => draftWriter(value => value ? api.saveProxyDraft(scope, value) : api.clearProxyDraft(scope)), [scope]);
  const busy = saving || progress !== null || sourceBusy;
  const current: ProxyDraft = { text, prefix, protocol, checker, custom, selected: parsedSource.current === `${protocol}\0${text}` ? [...selected] : undefined };
  if (ready && mode==="paste") snapshot.current = current;
  const persist = async (value = snapshot.current) => {
    if (mode==="api" || discarded.current || !value) return;
    setDraftState("saving");
    try { await writer.write(value.text.trim() ? value : null); if (alive.current) { setDraftState("saved"); setDraftError(null); } }
    catch (e) { if (alive.current) { setDraftState("error"); setDraftError(say(e)); } throw e; }
  };
  const close = async () => {
    if (busy) return;
    if(sourceDirty&&await ask({title:t("src.unsavedTitle"),detail:t("src.unsavedDetail"),confirmLabel:t("ui.continue")})===null)return;
    try { await persist(); onClose(); } catch { /* Keep unsaved work visible. */ }
  };
  const modal = useProxyDialog(() => { void close(); });
  const nativeFlush = useRef(async () => false);
  nativeFlush.current = async () => {
    if (saving||sourceBusy) return false;
    if(sourceDirty&&await ask({title:t("src.unsavedTitle"),detail:t("src.unsavedDetail"),confirmLabel:t("ui.continue")})===null)return false;
    if (!ready) return true;
    try { await persist(); return true; } catch { return false; }
  };
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false; controller.current?.abort();
      const value = snapshot.current;
      if (modeRef.current==="paste" && !discarded.current && value) void writer.write(value.text.trim() ? value : null).catch(() => {});
    };
  }, [writer]);
  useEffect(() => {
    let active = true;
    setReady(false); setDraftState("loading"); setDraftError(null);
    readWithin(api.proxyDraft(scope), t("ux.readTimeout")).then(draft => {
      if (!active) return;
      if (draft) {
        snapshot.current=draft;
        if(mode==="paste"){
          setText(draft.text); setPrefix(draft.prefix); setProtocol("auto"); setChecker(draft.checker); setCustom(draft.custom);
          restoreSelection.current = draft.selected; setSelected(new Set(draft.selected ?? []));
          setNotice(t("ux.draftRestored"));
        }
      }
      setReady(true); setDraftState("saved");
    }).catch(e => { if (active) { setDraftError(say(e)); setDraftState("error"); } });
    return () => { active = false; };
  }, [scope, restoreAttempt]);
  useEffect(() => {
    if (ready) modal.current?.querySelector<HTMLElement>(mode==="api"?"#source-provider":"#pp-text")?.focus();
  }, [ready,mode]);
  useEffect(() => {
    // Replacing Stop with the normal actions removes the focused button.
    // Keep keyboard navigation and Escape inside this dialog after the queue drains.
    if (ready && document.activeElement===document.body) {
      const control=modal.current?.querySelector<HTMLElement>(".proxyImportControls button:not(:disabled)");
      (control??modal.current)?.focus();
    }
  }, [ready,progress,stopping]);
  useEffect(() => {
    if (!ready || mode!=="paste" || discarded.current) return;
    const timer = setTimeout(() => { void persist().catch(() => {}); }, 350);
    return () => clearTimeout(timer);
  }, [ready, text, prefix, protocol, checker, custom, selected, writer,mode]);
  useEffect(() => {
    if (!isDesktop) return;
    const win = getCurrentWindow();
    const listener = win.onCloseRequested(async event => {
      // Tauri awaits this handler and destroys the window after success.
      // Keep the draft visible on failure instead of closing and losing work.
      if (!await nativeFlush.current()) event.preventDefault();
    });
    return () => { void listener.then(off => off()); };
  }, []);
  useEffect(() => {
    if (mode==="paste" && !ready) return;
    let active = true;
    setParsing(true); setPreviewFailed(false); setChecks(new Map()); setRows([]); setError(null);
    if(mode==="api"&&!source){setParsing(false);return;}
    const timer = setTimeout(() => {
      // Checker selection is independent of parsing and cannot reset selection.
      const preview=mode==="api"?api.proxySource<{rows:ProxyImportRow[]}>({action:"preview",scope,provider:source!.provider,source_id:source!.source_id,protocol,origin}):api.previewProxyImport(text, protocol, undefined, origin);
      readWithin(preview, t("ux.readTimeout")).then(({ rows }) => {
        if (!active) return;
        if(mode==="paste")parsedSource.current = `${protocol}\0${text}`;
        setRows(rows);
        const restored = mode==="paste"?restoreSelection.current:undefined; restoreSelection.current = undefined;
        setSelected(new Set(rows.filter(r => r.status === "valid" && (!restored || restored.includes(r.line))).map(r => r.line)));
      }).catch(e => { if (active) { setError(say(e)); setPreviewFailed(true); } }).finally(() => { if (active) setParsing(false); });
    }, 180);
    return () => { active = false; clearTimeout(timer); };
  }, [ready, text, protocol, origin,mode,source,sourceRefresh,scope]);
  const valid = rows.filter(r => r.status === "valid");
  const chosen = valid.filter(r => selected.has(r.line));
  const importFailures = new Map(imported?.rejected.map(row => [row.line,row]) ?? []);
  const failed = valid.filter(r => { const c = checks.get(r.line); return c?.result && !c.result.ok || importFailures.has(r.line); });
  const toggle = (line: number) => setSelected(s => { const next = new Set(s); next.has(line) ? next.delete(line) : next.add(line); return next; });
  const why = (r: { code?: string; error?: string }) => {
    if (r.code && `pp.why.${r.code}` in dict) return t(`pp.why.${r.code}` as never);
    if (r.code && `pxc.${r.code}` in dict) return t(`pxc.${r.code}` as never);
    return t("pp.why.saveFailed");
  };
  const editText = (value: string) => { restoreSelection.current=undefined;setText(value); setImported(null); setNotice(null); };
  const changeChecker = (value: string) => {
    setChecker(value); setCustom(""); setChecks(new Map()); setNotice(t("ux.checkerChanged"));
  };
  const startChecks = async (list: ProxyImportRow[]) => {
    if (busy || !list.length) return;
    const apiSource=source;
    const abort = new AbortController(); controller.current = abort;
    setStopping(false); setProgress({ done: 0, total: list.length }); setError(null); setImported(null);
    setChecks(previous=>{const next=new Map(previous);for(const row of list)next.set(row.line,{queued:true});return next;});
    const sourceLines = text.split(/\r?\n/);
    let done = 0;
    try {
      await runProxyBatch(list, async row => {
        if (alive.current) setChecks(m => new Map(m).set(row.line, { pending: true }));
        let result: ProxyImportCheck;
        try {
          const resultValue=mode==="api"?await api.proxySource<ProxyImportCheck>({action:"check",scope,provider:apiSource!.provider,source_id:apiSource!.source_id,protocol,checker_url:checkerUrl,line:row.line,origin}):await api.checkProxyImport(sourceLines[row.line - 1], protocol, checkerUrl);
          result = { ...resultValue, checked_at: Date.now() };
        }
        catch (e) { result = { ok: false, error: say(e), checked_at: Date.now() }; }
        if (alive.current) setChecks(m => new Map(m).set(row.line, { result }));
      }, (n, total) => { done = n; if (alive.current) setProgress({ done, total }); }, abort.signal);
    } catch (e) { if (alive.current) setError(say(e)); }
    finally {
      if (alive.current) { setProgress(null); setStopping(false); setChecks(previous=>new Map([...previous].map(([line,check])=>[line,check.queued?{}:check])));setNotice(t(abort.signal.aborted ? "ux.batchCancelled" : "ux.batchComplete", { done, total: list.length })); }
      controller.current = null;
    }
  };
  const discard = async () => {
    if (busy || await ask({ title: t("ux.discardTitle"), detail: t("ux.discardDetail"), confirmLabel: t("ux.draftDiscard"), danger: true }) === null) return;
    try { discarded.current = true; await writer.write(null); onClose(); }
    catch (e) { discarded.current = false; setDraftError(say(e)); setDraftState("error"); }
  };

  return <>{dialog}<div className="scrim" onMouseDown={e => e.target === e.currentTarget && void close()}>
    <div ref={modal} className="modal proxyImport" role="dialog" aria-modal="true" aria-labelledby="bi-title" tabIndex={-1}>
      <div className="modalHead"><div><h2 id="bi-title">{t(mode==="api"?"src.title":"bi.title")}</h2><p className="proxyImportSubtitle">{t(mode==="api"?"src.subtitle":"pv.importHint")}</p></div><div className="spacer" /><IconButton icon="close" label={t(mode==="api"?"src.keep":"ux.draftKeep")} onClick={() => void close()} disabled={busy} /></div>
      <div className="proxyImportBody">
        <div className="proxyImportInput">
        {draftError && <div className="notice warnBar" role="alert">{draftError} <button onClick={() => ready ? void persist().catch(() => {}) : setRestoreAttempt(n => n + 1)}>{t("ux.retry")}</button></div>}
        <h3 className="proxyStepTitle"><span>1</span>{t(mode==="api"?"src.inputTitle":"pv.inputTitle")}</h3>
        <div className="segmented proxyImportModes" aria-label={t("src.inputMode")}>{(["paste","api"] as const).map(value=><button key={value} aria-pressed={mode===value} disabled={busy} onClick={async()=>{
          if(mode===value)return;
          if(sourceDirty&&await ask({title:t("src.unsavedTitle"),detail:t("src.unsavedDetail"),confirmLabel:t("ui.continue")})===null)return;
          setMode(value);setSourceDirty(false);setSourceBusy(false);setImported(null);setNotice(null);setError(null);
          if(value==="api")setProtocol("auto");
          else if(snapshot.current){
            const draft=snapshot.current;setText(draft.text);setPrefix(draft.prefix);setProtocol("auto");setChecker(draft.checker);setCustom(draft.custom);
            restoreSelection.current=draft.selected;
          }
        }}>{t(value==="api"?"src.apiTab":"src.pasteTab")}</button>)}</div>
        {mode==="api"?<ProxySource scope={scope} disabled={saving||progress!==null} onSource={setSource} onBusy={setSourceBusy} onDirty={setSourceDirty} onError={setError}/>:<>
        <label className="srOnly" htmlFor="pp-text">{t("pp.list")}</label>
        <textarea id="pp-text" value={text} autoFocus spellCheck={false} wrap="off" rows={8} disabled={busy || !ready} maxLength={512 * 1024}
          placeholder={"HOST:PORT:USER:PASSWORD\nsocks5://USER:PASSWORD@HOST:PORT\nHOST,PORT,USER,PASSWORD"} onChange={e => editText(e.target.value)} />
        <div className="proxyImportFile">
          <input ref={file} type="file" accept=".txt,.csv,text/plain,text/csv" hidden disabled={busy || !ready} onChange={async e => {
            const input = e.currentTarget, selectedFile = input.files?.[0]; if (!selectedFile) return;
            try { if (selectedFile.size > 512 * 1024) throw new Error(t("bi.fileLarge")); editText(await selectedFile.text()); }
            catch (e) { setError(say(e)); } finally { input.value = ""; }
          }} />
          <button disabled={busy || !ready} onClick={() => file.current?.click()}><Icon name="upload" />{t("bi.file")}</button>
        </div></>}<div className="proxyImportSettings">
          <h4>{t("pv.importOptions")}</h4>
          <label htmlFor="bi-protocol">{t("bi.protocol")}</label>
          <select id="bi-protocol" value={protocol} disabled={busy || (mode==="paste"&&!ready)} onChange={e => {setImported(null);setProtocol(e.target.value as ImportProtocol);}}><option value="auto">{t("bi.auto")}</option><option value="socks5">SOCKS5</option><option value="http">HTTP</option><option value="https">HTTPS</option></select>
          {protocol!=="auto"&&<p className="hint">{t("bi.fixedHint",{kind:protocol.toUpperCase()})}</p>}
          <div className="proxyImportPrefix"><label htmlFor="pp-prefix">{t("pv.prefix")}</label><input id="pp-prefix" value={prefix} maxLength={80} disabled={busy || (mode==="paste"&&!ready)} onChange={e => setPrefix(e.target.value)} placeholder={t("pv.prefixExample")} /></div>
          <ProxyChecker id="bi-checker" value={checker === "custom" ? custom : checker} disabled={busy || (mode==="paste"&&!ready)} onChange={changeChecker} />
        </div>
        <details className="proxyHelp"><summary>{t("ux.parseHelp")}</summary><p className="hint">{t("bi.formats")}</p><p className="hint">{t("bi.route")}</p><p className="hint">{t("bi.quickHint")}</p><p className="hint">{t("bi.checkerHint")}</p></details>
        {mode==="paste"&&<div className={`proxyDraftStatus${draftState === "error" ? " isWarning" : ""}`} role="status"><Icon name="lock" size={12} />{t(!ready && draftState !== "error" ? "ux.draftLoading" : draftState === "saving" ? "ux.draftSaving" : draftState === "error" ? "ux.draftFailed" : "ux.draftSaved")}</div>}
        </div><div className="proxyImportReview">
        <div className="proxyReviewHead"><h3 className="proxyStepTitle"><span>2</span>{t("pv.reviewTitle")}</h3><span className="muted small" role="status">{parsing ? t("bi.parsing") : t("bi.selected", { selected: chosen.length, valid: valid.length, bad: rows.filter(r => r.status === "error").length })}</span></div>
        <div className="row proxyImportControls">
          {progress ? <><span role="status">{t("px.checkingN", progress)}</span><progress value={progress.done} max={progress.total} aria-label={t("px.checking")} /><button disabled={stopping} onClick={() => { controller.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button></> : <>
            <button disabled={busy || parsing || sourceDirty || !chosen.length} onClick={() => void startChecks(chosen)}>{t("bi.checkSelected", { n: chosen.length })}</button>
            {chosen.length !== valid.length && <button className="ghost" disabled={busy || parsing || sourceDirty || !valid.length} onClick={() => void startChecks(valid)}>{t("bi.checkAll")}</button>}
            {failed.length > 0 && <button disabled={busy || parsing || sourceDirty} onClick={() => void startChecks(failed)}>{t("bi.recheckFailed", { n: failed.length })}</button>}
          </>}
        </div>
        {notice && <p className="hint" role="status">{notice}</p>}
        {previewFailed && <button className="ghost" onClick={() => {
          modal.current?.querySelector<HTMLElement>(mode==="paste"?"#pp-text":"#source-provider")?.focus();
          setSourceRefresh(n=>n+1);
        }}>{t("ux.retry")}</button>}
        {mode==="api"&&sourceDirty&&<p className="hint" role="status">{t("src.previousPreview")}</p>}
        {!progress && checks.size > 0 && <p className="muted small" role="status">{t("bi.checkSummary", { ok: [...checks.values()].filter(c => c.result?.ok).length, limited: [...checks.values()].filter(c => c.result?.proxy_ok && !c.result.ok).length, bad: [...checks.values()].filter(c => c.result && !c.result.ok && !c.result.proxy_ok).length })}</p>}
        {rows.length ? <div className="proxyImportPreview"><table className="grid">
          <thead><tr><th><input type="checkbox" aria-label={t("bi.selectAll")} disabled={busy || !valid.length} checked={chosen.length > 0 && chosen.length === valid.length} ref={e => { if (e) e.indeterminate = chosen.length > 0 && chosen.length < valid.length; }} onChange={e => setSelected(new Set(e.target.checked ? valid.map(r => r.line) : []))} /></th><th>{t("pp.line")}</th><th>{t("pv.identity")}</th><th>{t("ux.resultHeading")}</th></tr></thead>
          <tbody>{rows.map(r => { const check = checks.get(r.line); const rejected=importFailures.get(r.line); return <tr key={r.line} data-import-line={r.line}>
            <td><input type="checkbox" aria-label={t("bi.select", { n: r.line })} disabled={busy || r.status !== "valid"} checked={selected.has(r.line)} onChange={() => toggle(r.line)} /></td><td>{r.line}</td>
            <td><div className="mono" title={r.shape ? t(`pp.shape.${r.shape}` as never) : undefined}>{r.host ? `${r.host}:${r.port}` : "—"}</div>{r.host && <div className="proxyIdentityMeta"><span className="proxyProtocol">{check?.result?.kind ?? (r.kind === "auto" ? t("pv.auto") : r.kind ?? "—")}</span>{r.has_auth && <span className="proxyAuth" title={t("bi.authFound")} aria-label={t("bi.authFound")}><Icon name="lock" size={11} /></span>}{r.has_rotation && <span className="muted small">{t("bi.rotation")}</span>}</div>}<ProxySession info={r.session} compact /></td>
            <td><div className="muted small">{r.existing ? t("ux.existing") : r.status === "duplicate" ? t("bi.duplicate") : r.status === "header" ? t("bi.header") : r.status === "valid" ? t("bi.valid") : r.code === "joinedRecords" ? t("ps.joinedRecords") : why(r)}</div>
              {rejected && <p className="warn small" role="alert">{t("bi.importFailed")} · {why(rejected)}</p>}
              {r.status === "valid" && (check?.queued?<p className="muted small" role="status">{t("bi.queued")}</p>:<ProxyResult result={check?.result} pending={check?.pending} />)}</td>
          </tr>; })}</tbody>
        </table></div> : <div className="proxyImportEmpty"><Icon name="globe" size={30} /><p>{t(parsing?"bi.parsing":mode==="api"?"src.emptyPreview":"bi.empty")}</p></div>}
        <p className="proxyImportHint">{t("ux.saveIndependent")}</p>
        {imported && <p role="status">{t("bi.summary", { saved: imported.saved.length, skipped: imported.skipped.length, bad: imported.rejected.length })}{imported.rejected.length>0 && <span className="muted small"> · {t("bi.failuresInRows")}</span>}</p>}
        {error && <p className="error" role="alert">{error}</p>}
      </div></div>
      <div className="modalFoot">
        {mode==="paste"&&text.trim() && <button className="ghost" disabled={busy || !ready} onClick={() => void discard()}>{t("ux.draftDiscard")}</button>}<div className="spacer" />
        <button disabled={busy} onClick={() => void close()}>{t(mode==="api"&&source?"src.keep":text.trim() ? "ux.draftKeep" : imported ? "ui.done" : "ui.cancel")}</button>
        <button className="primary" disabled={busy || sourceDirty || (mode==="paste"&&!ready) || parsing || !chosen.length || checkerUrl === "https://"} onClick={async () => {
          setSaving(true); setError(null);
          try {
            await persist();
            const kinds: Record<number, string> = {};
            for (const [line, check] of checks) if (["http","https","socks5"].includes(check.result?.kind ?? "")) kinds[line] = check.result!.kind!;
            const result = mode==="api"
              ?await api.proxySource<ProxyImportResult>({action:"import",scope,provider:source!.provider,source_id:source!.source_id,origin,protocol,name_prefix:prefix.trim(),selected:chosen.map(r=>r.line),kinds,checker_url:checkerUrl})
              :await api.importProxies(text, prefix.trim(), origin, { protocol, selected: chosen.map(r => r.line), kinds, checkerUrl });
            if(mode==="api"){setImported(result);setSourceRefresh(n=>n+1);onSaved(result);return;}
            const handled = new Set([...result.saved, ...result.skipped].map(r => r.line));
            const remaining = remainingDraft(current, handled);
            const lineNumbers=new Map(current.text.split(/\r?\n/).map((_,i)=>i+1).filter(line=>!handled.has(line)).map((line,i)=>[line,i+1]));
            setImported({...result,rejected:result.rejected.map(row=>({...row,line:lineNumbers.get(row.line)??row.line}))});
            restoreSelection.current = remaining.selected;
            setText(remaining.text); setSelected(new Set(remaining.selected)); snapshot.current = remaining;
            await persist(remaining); onSaved(result);
          } catch (e) { setError(say(e)); } finally { setSaving(false); }
        }}>{saving ? t("pp.importing") : t("bi.save", { n: chosen.length })}</button>
      </div>
    </div>
  </div></>;
}
