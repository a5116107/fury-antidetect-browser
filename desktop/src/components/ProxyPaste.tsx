// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
import { useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, isDesktop, type ImportProtocol, type ProxyDraft, type ProxyImportRow, type ProxyImportCheck, type ProxyImportResult } from "../api";
import { dictionary, useI18n } from "../i18n";
import { runProxyBatch } from "../proxyBatch";
import { draftWriter, remainingDraft } from "../proxyExperience";
import { useProxyDialog } from "../proxyDialog";
import { ProxyChecker } from "./ProxyChecker";
import { ProxyResult } from "./ProxyResult";
import { ProxySession } from "./ProxySession";
import { useAsk } from "./Ask";
import { Icon, IconButton } from "./Icon";

type Check = { pending?: boolean; result?: ProxyImportCheck };
/** Mixed formats always use the shared native parser. Drafts never use web storage. */
export function ProxyPaste({ scope, origin, onClose, onSaved }: { scope: string; origin: "local" | "team"; onClose: () => void; onSaved: (result: ProxyImportResult) => void }) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const dict = dictionary();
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
  const busy = saving || progress !== null;
  const current: ProxyDraft = { text, prefix, protocol, checker, custom, selected: parsedSource.current === `${protocol}\0${text}` ? [...selected] : undefined };
  if (ready) snapshot.current = current;
  const persist = async (value = snapshot.current) => {
    if (discarded.current || !value) return;
    setDraftState("saving");
    try { await writer.write(value.text.trim() ? value : null); if (alive.current) { setDraftState("saved"); setDraftError(null); } }
    catch (e) { if (alive.current) { setDraftState("error"); setDraftError(say(e)); } throw e; }
  };
  const close = async () => {
    if (busy) return;
    try { await persist(); onClose(); } catch { /* Keep unsaved work visible. */ }
  };
  const modal = useProxyDialog(() => { void close(); });
  const nativeFlush = useRef(async () => false);
  nativeFlush.current = async () => {
    if (saving) return false;
    if (!ready) return true;
    try { await persist(); return true; } catch { return false; }
  };
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false; controller.current?.abort();
      const value = snapshot.current;
      if (!discarded.current && value) void writer.write(value.text.trim() ? value : null).catch(() => {});
    };
  }, [writer]);
  useEffect(() => {
    let active = true;
    setReady(false); setDraftState("loading"); setDraftError(null);
    api.proxyDraft(scope).then(draft => {
      if (!active) return;
      if (draft) {
        setText(draft.text); setPrefix(draft.prefix); setProtocol(draft.protocol); setChecker(draft.checker); setCustom(draft.custom);
        restoreSelection.current = draft.selected; setSelected(new Set(draft.selected ?? []));
        setNotice(t("ux.draftRestored"));
      }
      setReady(true); setDraftState("saved");
    }).catch(e => { if (active) { setDraftError(say(e)); setDraftState("error"); } });
    return () => { active = false; };
  }, [scope, restoreAttempt]);
  useEffect(() => {
    if (ready) modal.current?.querySelector<HTMLTextAreaElement>("#pp-text")?.focus();
  }, [ready]);
  useEffect(() => {
    if (!ready || discarded.current) return;
    const timer = setTimeout(() => { void persist().catch(() => {}); }, 350);
    return () => clearTimeout(timer);
  }, [ready, text, prefix, protocol, checker, custom, selected, writer]);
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
    if (!ready) return;
    let active = true;
    setParsing(true); setChecks(new Map()); setRows([]); setError(null);
    const timer = setTimeout(() => {
      // Checker selection is independent of parsing and cannot reset selection.
      api.previewProxyImport(text, protocol, undefined, origin).then(({ rows }) => {
        if (!active) return;
        parsedSource.current = `${protocol}\0${text}`;
        setRows(rows);
        const restored = restoreSelection.current; restoreSelection.current = undefined;
        setSelected(new Set(rows.filter(r => r.status === "valid" && (!restored || restored.includes(r.line))).map(r => r.line)));
      }).catch(e => { if (active) setError(say(e)); }).finally(() => { if (active) setParsing(false); });
    }, 180);
    return () => { active = false; clearTimeout(timer); };
  }, [ready, text, protocol, origin]);
  const valid = rows.filter(r => r.status === "valid");
  const chosen = valid.filter(r => selected.has(r.line));
  const failed = valid.filter(r => { const c = checks.get(r.line); return c?.result && !c.result.ok; });
  const toggle = (line: number) => setSelected(s => { const next = new Set(s); next.has(line) ? next.delete(line) : next.add(line); return next; });
  const why = (r: { code?: string; error?: string }) => r.code && `pp.why.${r.code}` in dict ? t(`pp.why.${r.code}` as never) : r.error;
  const editText = (value: string) => { setText(value); setImported(null); setNotice(null); };
  const changeChecker = (value: string) => {
    setChecker(value); setCustom(""); setChecks(new Map()); setNotice(t("ux.checkerChanged"));
  };
  const startChecks = async (list: ProxyImportRow[]) => {
    if (busy || !list.length) return;
    const abort = new AbortController(); controller.current = abort;
    setStopping(false); setProgress({ done: 0, total: list.length }); setError(null);
    const source = text.split(/\r?\n/);
    let done = 0;
    try {
      await runProxyBatch(list, async row => {
        if (alive.current) setChecks(m => new Map(m).set(row.line, { pending: true }));
        let result: ProxyImportCheck;
        try { result = { ...await api.checkProxyImport(source[row.line - 1], protocol, checkerUrl), checked_at: Date.now() }; }
        catch (e) { result = { ok: false, error: say(e), checked_at: Date.now() }; }
        if (alive.current) setChecks(m => new Map(m).set(row.line, { result }));
      }, (n, total) => { done = n; if (alive.current) setProgress({ done, total }); }, abort.signal);
    } catch (e) { if (alive.current) setError(say(e)); }
    finally {
      if (alive.current) { setProgress(null); setStopping(false); setNotice(t(abort.signal.aborted ? "ux.batchCancelled" : "ux.batchComplete", { done, total: list.length })); }
      controller.current = null;
    }
  };
  const discard = async () => {
    if (busy || await ask({ title: t("ux.discardTitle"), detail: t("ux.discardDetail"), confirmLabel: t("ux.draftDiscard"), danger: true }) === null) return;
    try { discarded.current = true; await writer.write(null); onClose(); }
    catch (e) { discarded.current = false; setDraftError(say(e)); setDraftState("error"); }
  };

  return <>{dialog}<div className="scrim" onMouseDown={e => e.target === e.currentTarget && void close()}>
    <div ref={modal} className="modal proxyImport" role="dialog" aria-modal="true" aria-labelledby="bi-title">
      <div className="modalHead"><div><h2 id="bi-title">{t("bi.title")}</h2><p className="proxyImportSubtitle">{t("pv.importHint")}</p></div><div className="spacer" /><IconButton icon="close" label={t("ux.draftKeep")} onClick={() => void close()} disabled={busy} /></div>
      <div className="proxyImportBody">
        <div className="proxyImportInput">
        {draftError && <div className="notice warnBar" role="alert">{draftError} <button onClick={() => ready ? void persist().catch(() => {}) : setRestoreAttempt(n => n + 1)}>{t("ux.retry")}</button></div>}
        <h3 className="proxyStepTitle"><span>1</span>{t("pv.inputTitle")}</h3>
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
        </div><div className="proxyImportSettings">
          <h4>{t("pv.importOptions")}</h4>
          <label htmlFor="bi-protocol">{t("bi.protocol")}</label>
          <select id="bi-protocol" value={protocol} disabled={busy || !ready} onChange={e => setProtocol(e.target.value as ImportProtocol)}><option value="auto">{t("bi.auto")}</option><option value="socks5">SOCKS5</option><option value="http">HTTP</option><option value="https">HTTPS</option></select>
          <div className="proxyImportPrefix"><label htmlFor="pp-prefix">{t("pv.prefix")}</label><input id="pp-prefix" value={prefix} maxLength={80} disabled={busy || !ready} onChange={e => setPrefix(e.target.value)} placeholder={t("pv.prefixExample")} /></div>
          <ProxyChecker id="bi-checker" value={checker === "custom" ? custom : checker} disabled={busy || !ready} onChange={changeChecker} />
        </div>
        <details className="proxyHelp"><summary>{t("ux.parseHelp")}</summary><p className="hint">{t("bi.formats")}</p><p className="hint">{t("bi.route")}</p><p className="hint">{t("bi.quickHint")}</p><p className="hint">{t("bi.checkerHint")}</p></details>
        <div className={`proxyDraftStatus${draftState === "error" ? " isWarning" : ""}`} role="status"><Icon name="lock" size={12} />{t(!ready && draftState !== "error" ? "ux.draftLoading" : draftState === "saving" ? "ux.draftSaving" : draftState === "error" ? "ux.draftFailed" : "ux.draftSaved")}</div>
        </div><div className="proxyImportReview">
        <div className="proxyReviewHead"><h3 className="proxyStepTitle"><span>2</span>{t("pv.reviewTitle")}</h3><span className="muted small" role="status">{parsing ? t("bi.parsing") : t("bi.selected", { selected: chosen.length, valid: valid.length, bad: rows.filter(r => r.status === "error").length })}</span></div>
        <div className="row proxyImportControls">
          {progress ? <><span role="status">{t("px.checkingN", progress)}</span><progress value={progress.done} max={progress.total} aria-label={t("px.checking")} /><button disabled={stopping} onClick={() => { controller.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button></> : <>
            <button disabled={saving || parsing || !chosen.length} onClick={() => void startChecks(chosen)}>{t("bi.checkSelected", { n: chosen.length })}</button>
            {chosen.length !== valid.length && <button className="ghost" disabled={saving || parsing || !valid.length} onClick={() => void startChecks(valid)}>{t("bi.checkAll")}</button>}
            {failed.length > 0 && <button disabled={saving || parsing} onClick={() => void startChecks(failed)}>{t("ux.retryFailed", { n: failed.length })}</button>}
          </>}
        </div>
        {notice && <p className="hint" role="status">{notice}</p>}
        {!progress && checks.size > 0 && <p className="muted small" role="status">{t("bi.checkSummary", { ok: [...checks.values()].filter(c => c.result?.ok).length, limited: [...checks.values()].filter(c => c.result?.proxy_ok && !c.result.ok).length, bad: [...checks.values()].filter(c => c.result && !c.result.ok && !c.result.proxy_ok).length })}</p>}
        {rows.length ? <div className="proxyImportPreview"><table className="grid">
          <thead><tr><th><input type="checkbox" aria-label={t("bi.selectAll")} disabled={busy || !valid.length} checked={chosen.length > 0 && chosen.length === valid.length} ref={e => { if (e) e.indeterminate = chosen.length > 0 && chosen.length < valid.length; }} onChange={e => setSelected(new Set(e.target.checked ? valid.map(r => r.line) : []))} /></th><th>{t("pp.line")}</th><th>{t("pv.identity")}</th><th>{t("ux.resultHeading")}</th></tr></thead>
          <tbody>{rows.map(r => { const check = checks.get(r.line); return <tr key={r.line}>
            <td><input type="checkbox" aria-label={t("bi.select", { n: r.line })} disabled={busy || r.status !== "valid"} checked={selected.has(r.line)} onChange={() => toggle(r.line)} /></td><td>{r.line}</td>
            <td><div className="mono" title={r.shape ? t(`pp.shape.${r.shape}` as never) : undefined}>{r.host ? `${r.host}:${r.port}` : "—"}</div>{r.host && <div className="proxyIdentityMeta"><span className="proxyProtocol">{check?.result?.kind ?? (r.kind === "auto" ? t("pv.auto") : r.kind ?? "—")}</span>{r.has_auth && <span className="proxyAuth" title={t("bi.authFound")} aria-label={t("bi.authFound")}><Icon name="lock" size={11} /></span>}{r.has_rotation && <span className="muted small">{t("bi.rotation")}</span>}</div>}<ProxySession info={r.session} compact /></td>
            <td><div className="muted small">{r.existing ? t("ux.existing") : r.status === "duplicate" ? t("bi.duplicate") : r.status === "header" ? t("bi.header") : r.status === "valid" ? t("bi.valid") : r.code === "joinedRecords" ? t("ps.joinedRecords") : why(r)}</div>
              {r.status === "valid" && <ProxyResult result={check?.result} pending={check?.pending} />}</td>
          </tr>; })}</tbody>
        </table></div> : <div className="proxyImportEmpty"><Icon name="globe" size={30} /><p>{t("bi.empty")}</p></div>}
        <p className="proxyImportHint">{t("ux.saveIndependent")}</p>
        {imported && <p role="status">{t("bi.summary", { saved: imported.saved.length, skipped: imported.skipped.length, bad: imported.rejected.length })}{imported.rejected.map(r => <span className="warn small" key={r.line}> · {r.line}: {why(r)}</span>)}</p>}
        {error && <p className="error" role="alert">{error}</p>}
      </div></div>
      <div className="modalFoot">
        {text.trim() && <button className="ghost" disabled={busy || !ready} onClick={() => void discard()}>{t("ux.draftDiscard")}</button>}<div className="spacer" />
        <button disabled={busy} onClick={() => void close()}>{t(text.trim() ? "ux.draftKeep" : imported ? "ui.done" : "ui.cancel")}</button>
        <button className="primary" disabled={busy || !ready || parsing || !chosen.length || checkerUrl === "https://"} onClick={async () => {
          setSaving(true); setError(null);
          try {
            await persist();
            const kinds: Record<number, string> = {};
            for (const [line, check] of checks) if (check.result?.kind) kinds[line] = check.result.kind;
            const result = await api.importProxies(text, prefix.trim(), origin, { protocol, selected: chosen.map(r => r.line), kinds, checkerUrl });
            setImported(result);
            const handled = new Set([...result.saved, ...result.skipped].map(r => r.line));
            const remaining = remainingDraft(current, handled);
            restoreSelection.current = remaining.selected;
            setText(remaining.text); setSelected(new Set(remaining.selected)); snapshot.current = remaining;
            await persist(remaining); onSaved(result);
          } catch (e) { setError(say(e)); } finally { setSaving(false); }
        }}>{saving ? t("pp.importing") : t("bi.save", { n: chosen.length })}</button>
      </div>
    </div>
  </div></>;
}
