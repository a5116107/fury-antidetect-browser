// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
import { IconButton } from "./Icon";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type FrontProxySettings, type LocalProxy, type Profile } from "../api";
import { useI18n } from "../i18n";
import { useAsk } from "./Ask";
import { ProxyForm, addedByMe, proxyLock } from "./ProxyForm";
import { runProxyBatch } from "../proxyBatch";
import { ProxyPaste } from "./ProxyPaste";
import { sortRows, useSort } from "../sort";
import { SortTh } from "./SortTh";
import type { ProxyAction } from "../proxyAction";
import { matchesProxy, proxyObservation, proxyState, scopedSelection, type ProxyFilters } from "../proxyExperience";
import { ProxyResult } from "./ProxyResult";
import { ProxyChecker } from "./ProxyChecker";
import { NetworkReport } from "./NetworkReport";

const SORT_KEYS = ["name", "address", "lastSeen", "usedBy"] as const;
type SortKey = (typeof SORT_KEYS)[number];
const EMPTY_FILTERS: ProxyFilters = { query: "", protocol: "", country: "", state: "", usage: "" };

/** One inventory, with visible-row actions and a separate exit-IP verdict. */
export function Proxies({ profiles, local, draftScope, settingsOpen, onFrontSettings, onOpenProfiles, myEmail = null, canCheck, canRotate,
  onCheckProxy, onRotateProxy, proxyActionFor, onProxySaved }: {
  profiles: Profile[]; local: boolean; draftScope: string; settingsOpen: boolean; onFrontSettings: () => void; onOpenProfiles: () => void; myEmail?: string | null;
  canCheck: boolean; canRotate: boolean;
  onCheckProxy: (proxy: LocalProxy, checker?: string | null) => Promise<boolean>;
  onRotateProxy: (proxy: LocalProxy) => Promise<boolean>;
  proxyActionFor: (proxy: LocalProxy) => ProxyAction | undefined;
  onProxySaved: (id: string) => void;
}) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const [rows, setRows] = useState<LocalProxy[]>([]);
  const [loading, setLoading] = useState(true);
  const [front, setFront] = useState<FrontProxySettings | null>(null);
  const [frontFailed, setFrontFailed] = useState(false);
  const [editing, setEditing] = useState<LocalProxy | null | undefined>(undefined);
  const [pasting, setPasting] = useState(false);
  const [diagnosing, setDiagnosing] = useState<LocalProxy | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [importedCount, setImportedCount] = useState(0);
  const [checking, setChecking] = useState<{ done: number; total: number } | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [filters, setFilters] = useState(EMPTY_FILTERS);
  const [checker, setChecker] = useState("quick");
  const [stopping, setStopping] = useState(false);
  const [unreadable, setUnreadable] = useState<string[]>([]);
  const [stillLocked, setStillLocked] = useState(false);
  const batch = useRef<AbortController | null>(null);
  const alive = useRef(true);
  const [, tick] = useState(0);
  useEffect(() => {
    alive.current = true;
    const timer = setInterval(() => tick(n => n + 1), 60_000);
    return () => { alive.current = false; batch.current?.abort(); clearInterval(timer); };
  }, []);
  const load = useCallback(async () => {
    try {
      const loaded = await api.proxies();
      if (!alive.current) return;
      setRows(loaded);
      setSelected(previous => new Set([...previous].filter(id => loaded.some(p => p.id === id))));
    } catch (e) { if (alive.current) setError(say(e)); }
    finally { if (alive.current) setLoading(false); }
    void api.frontProxy().then(value => { if (alive.current) { setFront(value); setFrontFailed(false); } }, () => { if (alive.current) setFrontFailed(true); });
    if (local) void api.vaultStatus().then(v => { if (alive.current) setUnreadable(v.unreadable); }, () => {});
  }, [local]);
  useEffect(() => { if (!settingsOpen) void load(); }, [load, settingsOpen]);

  const used = new Map<string, Profile[]>();
  for (const p of profiles) if (p.proxy && p.origin === (local ? "local" : "team")) used.set(p.proxy.id, [...(used.get(p.proxy.id) ?? []), p]);
  const byId = new Map(rows.map(p=>[p.id,p]));
  const usedBy = (id: string) => { const p=byId.get(id); return Math.max(used.get(id)?.length ?? 0,p?.bound_count ?? p?.shared_with_profiles ?? 0); };
  const running = (id: string) => Math.max(used.get(id)?.filter(p => p.running).length ?? 0,byId.get(id)?.running_count ?? 0);
  const observation = (p: LocalProxy) => proxyObservation(p, proxyActionFor(p));
  const state = (p: LocalProxy) => proxyState(observation(p), proxyActionFor(p)?.status === "pending");
  const sort = useSort<SortKey>("fury.sort.proxies", SORT_KEYS);
  const shown = sortRows(rows.filter(p => matchesProxy(p, filters, observation(p), proxyActionFor(p)?.status === "pending", usedBy(p.id))), sort, (p, key) => {
    switch (key) {
      case "name": return p.name;
      case "address": return [p.host, p.port];
      case "lastSeen": { const result = observation(p); return [result?.country, result?.ip, result?.checked_at]; }
      case "usedBy": return usedBy(p.id);
    }
  });
  const chosen = scopedSelection(shown, selected);
  const failed = shown.filter(p => ["failed", "limited", "stale"].includes(state(p)));
  const removable = chosen.filter(p => usedBy(p.id) === 0 && proxyLock(p, myEmail, t) === null && proxyActionFor(p)?.status !== "pending");
  const countries = [...new Set(rows.map(p => observation(p)?.country ?? p.last_country).filter((c): c is string => !!c))].sort();
  const busy = checking !== null || deleting;
  const changeFilter = (value: Partial<ProxyFilters>) => { setFilters(f => ({ ...f, ...value })); setSelected(new Set()); };

  const checkRows = async (list: LocalProxy[]) => {
    list = list.filter(p => proxyActionFor(p)?.status !== "pending");
    if (!canCheck || !list.length || batch.current || deleting) return;
    const abort = new AbortController(); batch.current = abort;
    setStopping(false); setChecking({ done: 0, total: list.length }); setError(null); setNotice(null);
    let completed = 0;
    try {
      await runProxyBatch(list, async p => { await onCheckProxy(p, checker || null); }, (done, total) => {
        completed = done;
        if (alive.current) setChecking({ done, total });
      }, abort.signal);
    } catch (e) { if (alive.current) setError(say(e)); }
    finally {
      batch.current = null;
      if (alive.current) {
        setNotice(t(abort.signal.aborted ? "ux.batchCancelled" : "ux.batchComplete", { done: completed, total: list.length }));
        setChecking(null); setStopping(false); await load();
      }
    }
  };
  const deleteRows = async (list: LocalProxy[]) => {
    if (busy || !list.length) return;
    if (await ask({ title: t("row.delete"), detail: list.length === 1 ? t("px.confirmDelete", { name: list[0].name }) : t("ux.deleteMany", { n: list.length }), confirmLabel: t("ui.delete"), danger: true }) === null) return;
    setDeleting(true); setError(null); setNotice(null);
    let ok = 0, bad = 0;
    for (const p of list) {
      try { await api.deleteProxy(p.id); ok++; onProxySaved(p.id); }
      catch (e) { bad++; setError(say(e)); }
    }
    setNotice(t("ux.deleteSummary", { ok, bad, kept: Math.max(0, chosen.length - list.length) }));
    setDeleting(false); await load();
  };

  return <>{dialog}
    <div className="proxyOverview">
      <div><strong>{t("ux.routeTitle")}</strong><p className="small">{frontFailed ? t("ux.routeUnknown") : !front ? t("ux.frontPending") : t(front.enabled ? "ux.routeViaFront" : "ux.frontOff")}</p>
        {front?.enabled && <details className="proxyDetails"><summary>{t("ux.frontDetails")}</summary><p className="small mono">{t("ux.frontOn", { kind: front.kind.toUpperCase(), host: front.host, port: front.port })}</p></details>}</div>
      <button className="ghost" onClick={onFrontSettings}>{t("ux.routeSettings")}</button>
    </div>
    <div className="toolbar proxyToolbar">
      <button className="primary" disabled={busy} onClick={() => setEditing(null)}>{t("px.newOne")}</button>
      <button disabled={busy} onClick={() => setPasting(true)}>{t("bi.title")}</button>
      <div className="spacer" /><IconButton icon="refresh" label={t("bar.refresh")} disabled={busy} onClick={() => { setError(null); void load(); }} />
    </div>
    <div className="proxyFilters">
      <input id="proxy-search" type="search" aria-label={t("ux.search")} placeholder={t("ux.search")} value={filters.query} disabled={busy} onChange={e => changeFilter({ query: e.target.value })} />
      <select id="proxy-state-filter" aria-label={t("ux.status")} value={filters.state} disabled={busy} onChange={e => changeFilter({ state: e.target.value })}>
        <option value="">{t("ux.allStatus")}</option>{(["unchecked", "checking", "ok", "limited", "failed", "stale"] as const).map(s => <option key={s} value={s}>{t(`ux.state.${s}`)}</option>)}
      </select>
      <select id="proxy-protocol-filter" aria-label={t("px.type")} value={filters.protocol} disabled={busy} onChange={e => changeFilter({ protocol: e.target.value })}>
        <option value="">{t("ux.allProtocols")}</option>{["socks5", "http", "https", "wireguard"].map(s => <option key={s} value={s}>{s.toUpperCase()}</option>)}
      </select>
      <select id="proxy-country-filter" aria-label={t("ux.country")} value={filters.country} disabled={busy} onChange={e => changeFilter({ country: e.target.value })}>
        <option value="">{t("ux.allCountries")}</option>{countries.map(s => <option key={s}>{s}</option>)}
      </select>
      <select id="proxy-usage-filter" aria-label={t("ux.usage")} value={filters.usage} disabled={busy} onChange={e => changeFilter({ usage: e.target.value })}>
        <option value="">{t("ux.allUsage")}</option><option value="unused">{t("ux.unused")}</option><option value="used">{t("ux.used")}</option>
      </select>
      {Object.values(filters).some(Boolean) && <button className="ghost" disabled={busy} onClick={() => { setFilters(EMPTY_FILTERS); setSelected(new Set()); }}>{t("ux.reset")}</button>}
    </div>
    <div className="proxyBatchBar">
      <ProxyChecker value={checker} onChange={setChecker} disabled={busy} />
      {canCheck && <><button disabled={busy || !shown.length} onClick={() => void checkRows(chosen.length ? chosen : shown)}>{chosen.length ? t("bi.checkSelected", { n: chosen.length }) : t("ux.checkVisible", { n: shown.length })}</button>
        {!chosen.length && failed.length > 0 && <button disabled={busy} onClick={() => void checkRows(failed)}>{t("ux.retryFailed", { n: failed.length })}</button>}</>}
      {checking && <><span role="status">{t("px.checkingN", checking)}</span><button disabled={stopping} onClick={() => { batch.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button><progress value={checking.done} max={checking.total} aria-label={t("px.checking")} /></>}
      {chosen.length > 0 && <button className="danger" title={removable.length ? undefined : t("ux.deleteProtected")} disabled={busy || !removable.length} onClick={() => void deleteRows(removable)}>{t("ux.deleteSelected", { n: removable.length })}</button>}
      {chosen.length > removable.length && <span className="small muted">{t("ux.protectedSelected", { n: chosen.length - removable.length })}</span>}
      {selected.size > 0 && <button className="ghost" disabled={busy} onClick={() => setSelected(new Set())}>{t("ux.clearSelection")}</button>}
    </div>
    <div className="proxyCounts small muted" aria-live="polite"><span>{t("ux.visible", { shown: shown.length, total: rows.length, selected: chosen.length })}</span><span>{t("ux.stats", { total: rows.length, ok: rows.filter(p => state(p) === "ok").length, limited: rows.filter(p => state(p) === "limited").length, bad: rows.filter(p => state(p) === "failed").length })}</span></div>
    {notice && <div className="notice" role="status">{notice}</div>}
    {importedCount > 0 && <div className="notice" role="status"><span>{t("ux.importReady", { n: importedCount })}</span><button className="linky" onClick={onOpenProfiles}>{t("ux.openProfiles")}</button></div>}
    {error && <div className="notice warnBar" role="alert">{error}</div>}
    {unreadable.length > 0 && <div className="notice warnBar">{t("px.vaultUnreadable", { n: unreadable.length, list: unreadable.join(", ") })}{stillLocked && <> {t("px.vaultStillLocked")}</>} <button className="linky" onClick={async () => { const v = await api.vaultStatus(true).catch(() => null); setStillLocked(v !== null && v.unreadable.length > 0); await load(); }}>{t("px.vaultRetry")}</button></div>}
    <div className="tableWrap">
      {loading ? <p className="empty" role="status">{t("ux.loading")}</p> : !rows.length ? <div className="proxyEmpty"><h3>{t("ux.emptyTitle")}</h3><p className="hint">{t("ux.emptyHint")}</p><button className="primary" onClick={()=>setPasting(true)}>{t("bi.title")}</button></div> : !shown.length ? <p className="empty">{t("ux.noMatches")}</p> : <table className="grid proxyInventory">
        <thead><tr><th><input type="checkbox" aria-label={t("ux.selectVisible")} disabled={busy} ref={e => { if (e) e.indeterminate = chosen.length > 0 && chosen.length < shown.length; }} checked={chosen.length === shown.length} onChange={e => setSelected(new Set(e.target.checked ? shown.map(p => p.id) : []))} /></th>
          <SortTh k="name" sort={sort}>{t("px.label")}</SortTh><SortTh k="address" sort={sort}>{t("px.address")}</SortTh><SortTh k="lastSeen" sort={sort}>{t("ux.resultHeading")}</SortTh><SortTh k="usedBy" sort={sort} first="desc">{t("ux.usage")}</SortTh><th /></tr></thead>
        <tbody>{shown.map(p => {
          const action = proxyActionFor(p), locked = proxyLock(p, myEmail, t), live = running(p.id);
          const protectedReason = locked ?? (usedBy(p.id) ? t("ux.deleteProtected") : undefined);
          return <tr key={p.id}>
            <td><input type="checkbox" aria-label={p.name} disabled={busy} checked={selected.has(p.id)} onChange={() => setSelected(s => { const next = new Set(s); next.has(p.id) ? next.delete(p.id) : next.add(p.id); return next; })} /></td>
            <td><div className="name">{p.name}</div><div className="muted small">{p.kind.toUpperCase()}{p.added_by && <> · {addedByMe(p, myEmail) ? t("px.addedByYou") : t("px.addedBy", { who: p.added_by })}</>}</div></td>
            <td className="mono">{p.host}:{p.port}{p.username && <div className="muted small">{t("bi.authFound")}</div>}</td>
            <td><ProxyResult result={observation(p)} pending={action?.status === "pending"} compact />{action?.action === "rotate" && action.status === "error" && <div className="warn small">{action.error ?? t("px.rotateFailed")}</div>}</td>
            <td className="small" title={used.get(p.id)?.map(p => p.name).join(", ")}>{usedBy(p.id) ? t("px.usedByN", { n: usedBy(p.id) }) : t("ux.unused")}{live > 0 && <div className="ok">{t("ux.running", { n: live })}</div>}</td>
            <td className="actions"><div>
              {canCheck && <IconButton icon="probe" label={t("px.check")} disabled={busy || action?.status === "pending"} onClick={async () => { await onCheckProxy(p, checker || null); await load(); }} />}
              {canCheck && <IconButton icon="globe" label={t("net.diagnose")} disabled={busy || action?.status === "pending"} onClick={() => setDiagnosing(p)} />}
              {canRotate && !!p.rotate_url && !locked && <IconButton icon="refresh" label={t("px.rotateNow")} title={live ? t("ux.runningProtected") : undefined} disabled={busy || !!live || action?.status === "pending"} onClick={async () => { await onRotateProxy(p); await load(); }} />}
              <IconButton icon="pencil" label={t("row.edit")} disabled={busy || action?.status === "pending"} onClick={() => setEditing(p)} />
              <IconButton icon="trash" danger label={t("row.delete")} title={protectedReason} disabled={busy || !!protectedReason || action?.status === "pending"} onClick={() => void deleteRows([p])} />
            </div></td>
          </tr>;
        })}</tbody>
      </table>}
    </div>
    {editing !== undefined && <ProxyForm editing={editing} myEmail={myEmail} boundCount={editing ? usedBy(editing.id) : 0} runningCount={editing ? running(editing.id) : 0} onClose={() => setEditing(undefined)} onSaved={async id => { onProxySaved(id); setEditing(undefined); await load(); }} />}
    {pasting && <ProxyPaste scope={draftScope} origin={local ? "local" : "team"} onClose={() => setPasting(false)} onSaved={result => {setImportedCount(result.saved.length);void load();}} />}
    {diagnosing && <NetworkReport proxy={{ id: diagnosing.id, name: diagnosing.name, kind: diagnosing.kind, display: `${diagnosing.host}:${diagnosing.port}`, country: diagnosing.last_country }} checkerUrl={checker || null} onClose={() => { setDiagnosing(null); void load(); }} />}
  </>;
}
