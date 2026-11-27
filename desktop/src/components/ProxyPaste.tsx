// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useEffect, useRef, useState } from "react";
import { api, type ImportProtocol, type ProxyImportRow, type ProxyImportCheck, type ProxyImportResult } from "../api";
import { dictionary, useI18n } from "../i18n";
import { runProxyBatch } from "../proxyBatch";

type Check = { pending?: boolean; result?: ProxyImportCheck; error?: string };

/** Mixed-format supplier lists use the native shared parser, never a second
 * browser-side parser. Only source-line selection happens in this component. */
export function ProxyPaste({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) {
  const { t, say } = useI18n();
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
  const [imported, setImported] = useState<ProxyImportResult | null>(null);
  const controller = useRef<AbortController | null>(null);
  const file = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const busy = saving || progress !== null;
  useEffect(() => { alive.current = true; return () => { alive.current = false; controller.current?.abort(); }; }, []);

  useEffect(() => {
    let active = true;
    setParsing(true); setChecks(new Map()); setImported(null); setRows([]); setSelected(new Set()); setError(null);
    const timer = setTimeout(() => {
      api.previewProxyImport(text, protocol, checkerUrl).then(({ rows }) => {
        if (!active) return;
        setRows(rows); setSelected(new Set(rows.filter(r => r.status === "valid").map(r => r.line)));
      }).catch(e => { if (active) setError(say(e)); }).finally(() => { if (active) setParsing(false); });
    }, 180);
    return () => { active = false; clearTimeout(timer); };
  }, [text, protocol, checkerUrl]);

  const handled = new Set([...(imported?.saved ?? []), ...(imported?.skipped ?? [])].map(r => r.line));
  const valid = rows.filter(r => r.status === "valid" && !handled.has(r.line));
  const toggle = (line: number) => setSelected(s => { const next = new Set(s); next.has(line) ? next.delete(line) : next.add(line); return next; });
  const why = (r: { code?: string; error?: string }) => r.code && `pp.why.${r.code}` in dict ? t(`pp.why.${r.code}` as never) : r.error;
  const checkError = (r: ProxyImportCheck) => {
    if (r.proxy_ok) return t(r.checker_status === 429 ? "bi.checkerLimited" : "bi.checkerFailed", { status: r.checker_status ?? "—" });
    if (r.error_code === "socksAuth" || r.error_code === "socksNoLogin") return t("bi.authFailed");
    if (r.error_code === "frontProxy") return t("bi.frontFailed");
    if (r.error_code === "protocol" || r.error_code === "notTls") return t("bi.protocolFailed");
    if (r.error_code === "timeout") return t("bi.timeout");
    return r.error_code ? t("bi.routeFailed") : r.error;
  };
  const startChecks = async (list: ProxyImportRow[]) => {
    if (busy || !list.length) return;
    const abort = new AbortController(); controller.current = abort;
    setStopping(false); setProgress({ done: 0, total: list.length }); setError(null);
    const source = text.split(/\r?\n/);
    try {
      await runProxyBatch(list, async row => {
        if (alive.current) setChecks(m => new Map(m).set(row.line, { pending: true }));
        let result: Check;
        try { result = { result: await api.checkProxyImport(source[row.line - 1], protocol, checkerUrl) }; }
        catch (e) { result = { error: say(e) }; }
        if (alive.current) setChecks(m => new Map(m).set(row.line, result));
      }, (done, total) => { if (alive.current) setProgress({ done, total }); }, abort.signal);
    } catch (e) { if (alive.current) setError(say(e)); }
    finally { if (alive.current) { setProgress(null); setStopping(false); } controller.current = null; }
  };
  const close = () => { if (!busy) onClose(); };
  const importedLines = new Set(imported?.saved.map(r => r.line) ?? []);

  return <div className="scrim" onMouseDown={e => e.target === e.currentTarget && close()}>
    <div className="modal proxyImport" role="dialog" aria-modal="true" aria-labelledby="bi-title">
      <div className="modalHead"><h2 id="bi-title">{t("bi.title")}</h2></div>
      <div className="form proxyImportBody">
        <label htmlFor="pp-text">{t("pp.list")}</label>
        <textarea id="pp-text" value={text} autoFocus spellCheck={false} rows={7} disabled={busy} maxLength={512 * 1024}
          placeholder={"HOST:PORT:USER:PASSWORD\nsocks5://USER:PASSWORD@HOST:PORT\nHOST,PORT,USER,PASSWORD"}
          onChange={e => setText(e.target.value)} />
        <p className="hint">{t("bi.formats")}</p>
        <div className="row proxyImportControls">
          <input ref={file} type="file" accept=".txt,.csv,text/plain,text/csv" hidden disabled={busy} onChange={async e => {
            const input = e.currentTarget; const selectedFile = input.files?.[0];
            if (!selectedFile) return;
            try { if (selectedFile.size > 512 * 1024) throw new Error(t("bi.fileLarge")); setText(await selectedFile.text()); }
            catch (e) { setError(say(e)); } finally { input.value = ""; }
          }} />
          <button disabled={busy} onClick={() => file.current?.click()}>{t("bi.file")}</button>
          <label htmlFor="bi-protocol">{t("bi.protocol")}</label>
          <select id="bi-protocol" value={protocol} disabled={busy} onChange={e => setProtocol(e.target.value as ImportProtocol)}>
            <option value="auto">{t("bi.auto")}</option><option value="socks5">SOCKS5</option><option value="http">HTTP</option><option value="https">HTTPS</option>
          </select>
          <label htmlFor="bi-checker">{t("bi.checker")}</label>
          <select id="bi-checker" value={checker} disabled={busy} onChange={e => setChecker(e.target.value)}>
            <option value="quick">{t("bi.quick")}</option><option value="https://ipapi.co/json/">ipapi.co</option><option value="https://api.ipify.org?format=json">ipify (IP)</option>
            <option value="">ipinfo.io ({t("bi.default")})</option><option value="custom">{t("bi.custom")}</option>
          </select>
        </div>
        {checker === "custom" && <div className="field"><label htmlFor="bi-custom">{t("bi.customUrl")}</label><input id="bi-custom" type="url" value={custom} disabled={busy} onChange={e => setCustom(e.target.value)} placeholder="https://HOST/json" /></div>}
        <div className="field"><label htmlFor="pp-prefix">{t("pp.prefix")}</label><input id="pp-prefix" value={prefix} maxLength={80} disabled={busy} onChange={e => setPrefix(e.target.value)} placeholder={t("pp.prefixPlaceholder")} /></div>
        <p className="hint">{t("bi.route")}</p>
        <p className="hint">{t("bi.quickHint")}</p>
        <div className="row proxyImportControls">
          <h3>{t("bi.preview")}</h3>
          <span className="muted small" role="status">{parsing ? t("bi.parsing") : t("bi.selected", { selected: selected.size, valid: valid.length, bad: rows.filter(r => r.status === "error").length })}</span>
          <div className="spacer" />
          {progress ? <><span role="status">{t("px.checkingN", progress)}</span><button disabled={stopping} onClick={() => { controller.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button></> : <>
            <button disabled={saving || parsing || !selected.size} onClick={() => void startChecks(valid.filter(r => selected.has(r.line)))}>{t("bi.checkSelected", { n: selected.size })}</button>
            <button disabled={saving || parsing || !valid.length} onClick={() => void startChecks(valid)}>{t("bi.checkAll")}</button>
          </>}
        </div>
        {!progress && checks.size > 0 && <p className="muted small" role="status">{t("bi.checkSummary", {
          ok: [...checks.values()].filter(c => c.result?.ok).length,
          limited: [...checks.values()].filter(c => c.result?.proxy_ok && !c.result.ok).length,
          bad: [...checks.values()].filter(c => c.error || c.result && !c.result.ok && !c.result.proxy_ok).length,
        })}</p>}
        {rows.length ? <div className="proxyImportPreview"><table className="grid">
          <thead><tr><th><input type="checkbox" aria-label={t("bi.selectAll")} disabled={busy || !valid.length} checked={valid.length > 0 && valid.every(r => selected.has(r.line))} onChange={e => setSelected(new Set(e.target.checked ? valid.map(r => r.line) : []))} /></th>
            <th>{t("pp.line")}</th><th>{t("px.type")}</th><th>{t("pp.address")}</th><th>{t("bi.credentials")}</th><th>{t("bi.result")}</th></tr></thead>
          <tbody>{rows.map(r => {
            const check = checks.get(r.line); const result = check?.result;
            const rejected = imported?.rejected.find(p => p.line === r.line);
            const duplicate = imported?.skipped.some(p => p.line === r.line);
            return <tr key={r.line}>
              <td><input type="checkbox" aria-label={t("bi.select", { n: r.line })} disabled={busy || r.status !== "valid" || importedLines.has(r.line)} checked={selected.has(r.line)} onChange={() => toggle(r.line)} /></td>
              <td>{r.line}</td><td>{result?.kind ?? (r.kind === "auto" ? t("bi.auto") : r.kind ?? "—")}</td>
              <td><div className="mono">{r.host ? `${r.host}:${r.port}` : "—"}</div>{r.shape && <div className="muted small">{t(`pp.shape.${r.shape}` as never)}</div>}{r.has_rotation && <div className="muted small">{t("bi.rotation")}</div>}</td>
              <td className="muted small">{r.has_auth ? t("bi.authFound") : t("bi.noAuth")}</td>
              <td><div className={importedLines.has(r.line) ? "ok" : "muted small"}>{importedLines.has(r.line) ? t("bi.saved") : duplicate || r.status === "duplicate" ? t("bi.duplicate") : r.status === "header" ? t("bi.header") : r.status === "valid" ? t("bi.valid") : why(r)}</div>
                {rejected && <div className="warn">{why(rejected)}</div>}
                {check?.pending ? <div role="status">{t("px.checking")}</div> : result?.ok ? <div className="ok">{[result.ip, result.country, result.region, result.city, result.timezone].filter(Boolean).join(" · ")}<div>{t("px.checkOk", { ms: result.network_ms ?? result.ms ?? 0 })}</div><div className="muted small">{result.geo_source === "local" ? t("bi.localGeo") : result.city || result.country ? t("bi.remoteGeo") : t("bi.geoMissing")}</div></div>
                  : result || check?.error ? <div className="warn" title={result?.error_detail ?? result?.error}>{check?.error ?? checkError(result!)}{result?.suggested_kind && <div>{t("bi.protocolSuggestion", { kind: result.suggested_kind })}</div>}</div> : <div className="muted small">{t("bi.idle")}</div>}
              </td>
            </tr>;
          })}</tbody>
        </table></div> : <p className="empty">{t("bi.empty")}</p>}
        <p className="hint">{t("bi.checkerHint")}</p>
        {imported && <p role="status">{t("bi.summary", { saved: imported.saved.length, skipped: imported.skipped.length, bad: imported.rejected.length })}</p>}
        {error && <p className="error" role="alert">{error}</p>}
      </div>
      <div className="modalFoot"><div className="spacer" />
        <button disabled={busy} onClick={close}>{t(imported ? "ui.done" : "ui.cancel")}</button>
        <button className="primary" disabled={busy || parsing || !selected.size || checker === "custom" && !checkerUrl} onClick={async () => {
          setSaving(true); setError(null);
          try {
            const kinds: Record<number, string> = {};
            for (const [line, check] of checks) if (check.result?.kind) kinds[line] = check.result.kind;
            const result = await api.importProxies(text, prefix.trim(), undefined, { protocol, selected: [...selected], kinds, checkerUrl });
            setImported(result);
            const handled = new Set([...result.saved, ...result.skipped].map(r => r.line));
            setSelected(s => new Set([...s].filter(line => !handled.has(line))));
            onSaved();
          } catch (e) { setError(say(e)); } finally { setSaving(false); }
        }}>{saving ? t("pp.importing") : t("bi.save", { n: selected.size })}</button>
      </div>
    </div>
  </div>;
}
