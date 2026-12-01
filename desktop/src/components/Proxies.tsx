// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
import { Icon, IconButton } from "./Icon";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { api, type FrontProxySettings, type LocalProxy, type Profile, type ProxyCheckResult, type ProxyPool, type ProxyPoolMember } from "../api";
import { useI18n } from "../i18n";
import { useAsk } from "./Ask";
import { ProxyForm, proxyLock } from "./ProxyForm";
import { runProxyBatch } from "../proxyBatch";
import { ProxyPaste } from "./ProxyPaste";
import { sortRows, useSort } from "../sort";
import { SortTh } from "./SortTh";
import type { ProxyAction } from "../proxyAction";
import { matchesProxy, proxyObservation, proxyExitCountry, groupProxiesByExit, proxyState, scopedSelection, type ProxyFilters } from "../proxyExperience";
import { ProxyResult } from "./ProxyResult";
import { ProxyChecker } from "./ProxyChecker";
import { ProxySession } from "./ProxySession";
import { NetworkReport } from "./NetworkReport";
import { flag } from "../flag";
import { useProxyDialog } from "../proxyDialog";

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
  const [pools, setPools] = useState<ProxyPool[]>([]);
  const [poolDataReady, setPoolDataReady] = useState(false);
  const [poolsOpen, setPoolsOpen] = useState(false);
  const [poolName, setPoolName] = useState("");
  const [poolKinds, setPoolKinds] = useState<Record<string, ProxyPoolMember["resource_kind"]>>({});
  const [poolBusy, setPoolBusy] = useState(false);
  const [poolError, setPoolError] = useState<string | null>(null);
  const [editingPoolId, setEditingPoolId] = useState<string | null>(null);
  const [editingPoolName, setEditingPoolName] = useState("");
  const [loading, setLoading] = useState(true);
  const [front, setFront] = useState<FrontProxySettings | null>(null);
  const [frontFailed, setFrontFailed] = useState(false);
  const [editing, setEditing] = useState<LocalProxy | null | undefined>(undefined);
  const [pasting, setPasting] = useState<"paste"|"api"|false>(false);
  const [diagnosing, setDiagnosing] = useState<LocalProxy | null>(null);
  const [detailId, setDetailId] = useState<string | null>(null);
  const scrollPane = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [importedCount, setImportedCount] = useState(0);
  const [checking, setChecking] = useState<{ done: number; total: number } | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [renewing, setRenewing] = useState<string | null>(null);
  const sessionMutation = useRef(false);
  const sessionRenewControl = useRef<HTMLButtonElement>(null);
  const [sessionFeedback, setSessionFeedback] = useState<{ id:string; error:boolean; text:string } | null>(null);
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
    let succeeded = false;
    try {
      const loaded = await api.proxies();
      if (!alive.current) return;
      setRows(loaded); succeeded = true;
      setSelected(previous => new Set([...previous].filter(id => loaded.some(p => p.id === id))));
    } catch (e) { if (alive.current) setError(say(e)); }
    finally { if (alive.current) setLoading(false); }
    if (local) {
      try { const loadedPools = await api.proxyPools(); if (alive.current) { setPools(loadedPools); setPoolDataReady(true); setPoolError(null); } }
      catch (e) { if (alive.current) { setPoolDataReady(false); setPoolError(say(e)); } }
    }
    void api.frontProxy().then(value => { if (alive.current) { setFront(value); setFrontFailed(false); } }, () => { if (alive.current) setFrontFailed(true); });
    if (local) void api.vaultStatus().then(v => { if (alive.current) setUnreadable(v.unreadable); }, () => {});
    return succeeded;
  }, [local, say]);
  useEffect(() => { if (!settingsOpen) void load(); }, [load, settingsOpen]);
  useEffect(() => {
    if (!local || !poolsOpen) return;
    let active = true;
    const refresh = () => void api.proxyPools().then(value => {
      if (active) { setPools(value); setPoolDataReady(true); setPoolError(null); }
    }).catch(e => { if (active) { setPoolDataReady(false); setPoolError(say(e)); } });
    refresh();
    const timer = setInterval(refresh, 5_000);
    return () => { active = false; clearInterval(timer); };
  }, [local, poolsOpen, say]);

  const used = new Map<string, Profile[]>();
  for (const p of profiles) if (p.proxy && p.origin === (local ? "local" : "team")) used.set(p.proxy.id, [...(used.get(p.proxy.id) ?? []), p]);
  const byId = new Map(rows.map(p=>[p.id,p]));
  const usedBy = (id: string) => { const p=byId.get(id); return Math.max(used.get(id)?.length ?? 0,p?.bound_count ?? p?.shared_with_profiles ?? 0); };
  const poolCount = (id: string) => pools.filter(pool => pool.members.some(member => member.proxy_id === id)).length;
  const usageCount = (id: string) => usedBy(id) + poolCount(id);
  const running = (id: string) => Math.max(
    used.get(id)?.filter(p => p.running).length ?? 0,
    byId.get(id)?.running_count ?? 0,
    pools.flatMap(pool => pool.members).filter(member => member.proxy_id === id && ["reserved", "active"].includes(member.lease_state ?? "")).length,
  );
  const observation = (p: LocalProxy) => proxyObservation(p, proxyActionFor(p));
  const state = (p: LocalProxy) => proxyState(observation(p), proxyActionFor(p)?.status === "pending");
  const sort = useSort<SortKey>("fury.sort.proxies", SORT_KEYS);
  const shown = sortRows(rows.filter(p => matchesProxy(p, filters, observation(p), proxyActionFor(p)?.status === "pending", usageCount(p.id))), sort, (p, key) => {
    switch (key) {
      case "name": return p.name;
      case "address": return [p.host, p.port];
      case "lastSeen": { const result = observation(p); return [result?.country, result?.ip, result?.checked_at]; }
      case "usedBy": return usageCount(p.id);
    }
  });
  const chosen = scopedSelection(shown, selected);
  const failed = shown.filter(p => ["failed", "limited", "stale"].includes(state(p)));
  const removable = chosen.filter(p => usedBy(p.id) === 0 && poolCount(p.id) === 0 && (!local || poolDataReady) && proxyLock(p, myEmail, t) === null && proxyActionFor(p)?.status !== "pending");
  const countries = [...new Set(rows.map(p => proxyExitCountry(p, observation(p))).filter(Boolean))].sort();
  const groups = groupProxiesByExit(shown, observation);
  const busy = checking !== null || deleting || renewing !== null;
  const changeFilter = (value: Partial<ProxyFilters>) => {
    setFilters(f => ({ ...f, ...value })); setSelected(new Set());
    scrollPane.current?.scrollTo({ top: 0 });
  };
  const counts = { total: rows.length, ok: 0, unchecked: 0, attention: 0 };
  for (const p of rows) { const s=state(p); if(s === "ok") counts.ok++; else if(s === "unchecked") counts.unchecked++; else if(["limited", "failed", "stale"].includes(s)) counts.attention++; }
  const detail = rows.find(p => p.id === detailId);
  const regionNames = new Intl.DisplayNames([document.documentElement.lang || "en"], { type: "region" });
  const regionName = (code: string) => { try { return regionNames.of(code) ?? code; } catch { return code; } };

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

  const renewSession = async (proxy: LocalProxy) => {
    if (busy || sessionMutation.current || !local || !proxy.session || running(proxy.id) || proxyActionFor(proxy)?.status === "pending") return;
    const snapshot = proxy.session.revision;
    if (await ask({ title:t("ps.confirmTitle"), detail:t("ps.confirmDetail",{n:usedBy(proxy.id)}), confirmLabel:t("ps.renew"), danger:true }) === null) return;
    if (sessionMutation.current) return;
    sessionMutation.current = true;
    setRenewing(proxy.id); setSessionFeedback(null); setError(null);
    try {
      await api.renewProxySession(proxy.id,snapshot,"local");
      onProxySaved(proxy.id);
      if (await load()) setSessionFeedback({id:proxy.id,error:false,text:t("ps.updated")});
      else {setDetailId(null);setError(t("ps.refreshNeeded"));}
    } catch (e) {setSessionFeedback({id:proxy.id,error:true,text:say(e)});}
    finally {sessionMutation.current=false;setRenewing(null);}
  };

  const resourceKind = (proxyId: string): ProxyPoolMember["resource_kind"] =>
    poolKinds[proxyId] ?? (rows.find(proxy => proxy.id === proxyId)?.session ? "session_template" : "fixed");
  const poolMembers = (pool: ProxyPool) => pool.members.map(member => ({ proxy_id: member.proxy_id, resource_kind: member.resource_kind }));
  const mutatePool = async (pool: ProxyPool, members: { proxy_id: string; resource_kind: ProxyPoolMember["resource_kind"] }[], name = pool.name) => {
    if (poolBusy) return;
    setPoolBusy(true); setPoolError(null);
    try {
      await api.saveProxyPool(name, members, pool.id);
      setEditingPoolId(null); setNotice(t("pool.saved"));
      await load();
    } catch (e) { setPoolError(say(e)); }
    finally { setPoolBusy(false); }
  };
  const createPool = async () => {
    if (poolBusy || !chosen.length) return;
    setPoolBusy(true); setPoolError(null);
    try {
      await api.saveProxyPool(poolName, chosen.map(proxy => ({ proxy_id: proxy.id, resource_kind: resourceKind(proxy.id) })));
      setPoolName(""); setSelected(new Set()); setNotice(t("pool.created"));
      await load();
    } catch (e) { setPoolError(say(e)); }
    finally { setPoolBusy(false); }
  };
  const addSelectedToPool = (pool: ProxyPool) => {
    const merged = new Map(pool.members.map(member => [member.proxy_id, member.resource_kind]));
    for (const proxy of chosen) merged.set(proxy.id, resourceKind(proxy.id));
    void mutatePool(pool, [...merged].map(([proxy_id, resource_kind]) => ({ proxy_id, resource_kind })));
  };
  const removePoolMember = (pool: ProxyPool, proxyId: string) => {
    void mutatePool(pool, pool.members.filter(member => member.proxy_id !== proxyId).map(member => ({ proxy_id: member.proxy_id, resource_kind: member.resource_kind })));
  };
  const movePoolMember = (pool: ProxyPool, proxyId: string, delta: -1 | 1) => {
    const members = [...pool.members];
    const index = members.findIndex(member => member.proxy_id === proxyId);
    const next = index + delta;
    if (index < 0 || next < 0 || next >= members.length) return;
    [members[index], members[next]] = [members[next], members[index]];
    void mutatePool(pool, members.map(member => ({ proxy_id: member.proxy_id, resource_kind: member.resource_kind })));
  };
  const changePoolMemberKind = (pool: ProxyPool, proxyId: string, kind: ProxyPoolMember["resource_kind"]) => {
    void mutatePool(pool, pool.members.map(member => ({ proxy_id: member.proxy_id, resource_kind: member.proxy_id === proxyId ? kind : member.resource_kind })));
  };
  const renamePool = (pool: ProxyPool) => {
    void mutatePool(pool, poolMembers(pool), editingPoolName.trim());
  };
  const deletePool = async (pool: ProxyPool) => {
    const occupied = pool.members.some(member => member.lease_state);
    if (poolBusy || pool.profile_count > 0 || occupied) return;
    if (await ask({ title: t("pool.delete"), detail: t("pool.deleteConfirm", { name: pool.name }), confirmLabel: t("pool.delete"), danger: true }) === null) return;
    setPoolBusy(true); setPoolError(null);
    try { await api.deleteProxyPool(pool.id); setNotice(t("pool.deleted")); await load(); }
    catch (e) { setPoolError(say(e)); }
    finally { setPoolBusy(false); }
  };
  const recoverPoolLease = async (member: ProxyPoolMember) => {
    if (poolBusy || member.lease_state !== "recovery_required" || !member.lease_id) return;
    const profile = member.lease_device_name || member.lease_profile_name || member.lease_profile_id || member.name;
    if (await ask({
      title: t("pool.confirmRecoverTitle"),
      detail: t("pool.confirmRecoverDetail", { profile }),
      confirmLabel: t("pool.recover"),
      danger: true,
    }) === null) return;
    setPoolBusy(true); setPoolError(null);
    try { await api.recoverProxyLease(member.lease_id, true); setNotice(t("pool.recovered")); await load(); }
    catch (e) { setPoolError(say(e)); }
    finally { setPoolBusy(false); }
  };

  return <>{dialog}<section className="proxyPage" aria-label={t("pv.workspace")}>
    <header className="proxyPageHead">
      <div><h1>{t("pv.title")}<span className="proxyTotal">{rows.length}</span></h1><p>{t("pv.subtitle")}</p></div>
      <div className="proxyHeadActions"><button onClick={() => setEditing(null)} disabled={busy}>{t("px.newOne")}</button><button disabled={busy} onClick={()=>setPasting("api")}>{t("src.apiTab")}</button><button className="primary" disabled={busy} onClick={() => setPasting("paste")} aria-label={t("bi.title")}><Icon name="upload" />{t("pv.import")}</button></div>
    </header>
    <div className={`proxyOverview${frontFailed ? " isWarning" : ""}`}>
      <span className="proxyRouteIcon"><Icon name="probe" size={16} /></span>
      <span className="proxyRouteLabel">{t("ux.routeTitle")}</span>
      <span className="proxyRoutePath">{frontFailed ? t("ux.routeUnknown") : !front ? t("ux.frontPending") : t(front.enabled ? "ux.routeViaFront" : "ux.frontOff")}</span>
      <button className="ghost proxyRouteSettings" onClick={onFrontSettings} aria-label={t("ux.routeSettings")} title={front?.enabled ? front.follow_system ? t("fp.follow.label") : `${front.kind.toUpperCase()} ${front.host}:${front.port}` : undefined}>{front?.enabled && <span className="proxyRouteDot" />}{t(front?.enabled ? "pv.frontEnabled" : "pv.frontSettings")}</button>
    </div>
    {local && <section className="proxyPoolShelf" aria-labelledby="proxy-pools-title">
      <header className="proxyPoolHead">
        <div><h2 id="proxy-pools-title">{t("pool.title")} <span className="proxyTotal">{pools.length}</span></h2><p>{t("pool.description")}</p></div>
        <button className="ghost" aria-expanded={poolsOpen} onClick={() => setPoolsOpen(open => !open)}>{t(poolsOpen ? "pool.close" : "pool.toggle")}</button>
      </header>
      {poolsOpen && <div className="proxyPoolContent">
        {poolError && <div className="proxyMessage isWarning" role="alert"><span>{poolError}</span><IconButton icon="close" label={t("pv.dismiss")} onClick={() => setPoolError(null)} /></div>}
        <div className="proxyPoolCreate">
          <div className="proxyPoolCreateTitle"><strong>{t("pool.create")}</strong><span className="small muted">{chosen.length ? t("pv.selected", { n: chosen.length }) : t("pool.createHint")}</span></div>
          <div className="proxyPoolCreateControls">
            <label><span>{t("pool.name")}</span><input value={poolName} maxLength={80} onChange={e => setPoolName(e.target.value)} placeholder={t("pool.namePlaceholder")} disabled={poolBusy} /></label>
            <button className="primary" disabled={poolBusy || chosen.length === 0 || !poolName.trim()} onClick={() => void createPool()}>{t("pool.create")}</button>
          </div>
          {chosen.length > 0 && <div className="proxyPoolPicked" role="group" aria-label={t("pool.memberKind")}>
            {chosen.map(proxy => <label key={proxy.id} className="proxyPoolPickedItem"><span>{proxy.name}</span><select aria-label={`${t("pool.memberKind")}: ${proxy.name}`} value={resourceKind(proxy.id)} disabled={poolBusy} onChange={e => setPoolKinds(current => ({ ...current, [proxy.id]: e.target.value as ProxyPoolMember["resource_kind"] }))}>
              <option value="fixed">{t("pool.kind.fixed")}</option><option value="session_template">{t("pool.kind.session_template")}</option><option value="dynamic_extracted">{t("pool.kind.dynamic_extracted")}</option>
            </select></label>)}
          </div>}
        </div>
        {pools.length === 0 && <p className="proxyPoolEmpty">{t("pool.noPools")}</p>}
        <div className="proxyPoolList">
          {pools.map(pool => {
            const bindings = profiles.filter(profile => profile.origin === "local" && profile.proxy_pool_id === pool.id);
            const occupied = pool.members.some(member => member.lease_state !== null);
            const free = pool.members.filter(member => member.available && !member.lease_state).length;
            return <article className="proxyPoolCard" key={pool.id}>
              <header className="proxyPoolCardHead">
                <div className="proxyPoolNameArea">{editingPoolId === pool.id ? <input aria-label={t("pool.name")} value={editingPoolName} maxLength={80} onChange={e => setEditingPoolName(e.target.value)} disabled={poolBusy || occupied} /> : <h3>{pool.name}</h3>}
                  <span className="small muted">{t("pool.freeCount", { free, total: pool.members.length })} · {t("pool.memberCount", { n: pool.members.length })}</span></div>
                {pool.profile_count > 0 && <span className="proxyPoolBindingCount">{t("pool.boundCount", { n: pool.profile_count })}</span>}
              </header>
              {bindings.length > 0 && <p className="proxyPoolBoundNames">{bindings.map(profile => profile.name).join(" · ")}</p>}
              {pool.trashed_profile_count > 0 && <p className="proxyPoolBoundNames">{t("pool.trashBoundCount", { n: pool.trashed_profile_count })}</p>}
              <ul className="proxyPoolMembers">
                {pool.members.map(member => {
                  const proxy = byId.get(member.proxy_id);
                  const inUse = member.lease_state === "active" || member.lease_state === "reserved";
                  return <li key={member.proxy_id}>
                    <span className="proxyPoolPriority" aria-label={t("pool.priority", { n: member.position + 1 })}>{member.position + 1}</span>
                    <div className="proxyPoolMemberIdentity"><strong>{proxy?.name ?? member.name}</strong><span className="small muted">{proxy ? `${proxy.host}:${proxy.port}` : t("pool.unavailable")}</span></div>
                    <select aria-label={`${t("pool.memberKind")}: ${member.name}`} value={member.resource_kind} disabled={poolBusy || occupied} onChange={e => changePoolMemberKind(pool, member.proxy_id, e.target.value as ProxyPoolMember["resource_kind"])}>
                      <option value="fixed">{t("pool.kind.fixed")}</option><option value="session_template">{t("pool.kind.session_template")}</option><option value="dynamic_extracted">{t("pool.kind.dynamic_extracted")}</option>
                    </select>
                    {member.lease_state === "recovery_required" ? <div className="proxyPoolRecovery" role="status"><span className="warn">{t("pool.recovery")}</span><span className="small">{member.lease_device_id?t("pool.deviceRecovery",{device:member.lease_device_name??member.lease_device_id}):t("pool.recoveryHint", { profile: member.lease_profile_name ?? member.lease_profile_id ?? "—", pid: member.lease_owner_pid ?? "?" })}</span>{!member.lease_device_id&&<button className="ghost" disabled={poolBusy} onClick={() => void recoverPoolLease(member)}>{t("pool.recover")}</button>}</div> : inUse ? <span className="proxyPoolLeaseBadge" role="status">{t("pool.inUse", { profile: member.lease_device_name ?? member.lease_profile_name ?? member.lease_profile_id ?? "—" })}</span> : <span className="proxyPoolLeaseBadge isFree">{t("pool.free")}</span>}
                    <div className="proxyPoolMemberActions">
                      <IconButton icon="arrowUp" label={t("pool.moveUp")} disabled={poolBusy || occupied || member.position <= 0} onClick={() => movePoolMember(pool, member.proxy_id, -1)} />
                      <IconButton icon="arrowDown" label={t("pool.moveDown")} disabled={poolBusy || occupied || member.position >= pool.members.length - 1} onClick={() => movePoolMember(pool, member.proxy_id, 1)} />
                      <IconButton icon="close" label={t("pool.removeMember")} disabled={poolBusy || occupied || pool.members.length <= 1} onClick={() => removePoolMember(pool, member.proxy_id)} />
                    </div>
                  </li>;
                })}
              </ul>
              <footer className="proxyPoolCardActions">
                {editingPoolId === pool.id ? <><button className="primary" disabled={poolBusy || occupied || !editingPoolName.trim()} onClick={() => renamePool(pool)}>{t("ui.save")}</button><button className="ghost" disabled={poolBusy} onClick={() => setEditingPoolId(null)}>{t("ui.cancel")}</button></> : <button className="ghost" disabled={poolBusy || occupied} onClick={() => { setEditingPoolId(pool.id); setEditingPoolName(pool.name); }}>{t("row.edit")}</button>}
                <button className="ghost" disabled={poolBusy || occupied || chosen.length === 0} title={occupied ? t("pool.leaseActive") : undefined} onClick={() => addSelectedToPool(pool)}>{t("pool.addSelected")}{chosen.length > 0 ? ` · ${chosen.length}` : ""}</button>
                <button className="ghost danger" disabled={poolBusy || occupied || pool.profile_count > 0} title={pool.profile_count ? t("pool.profileBound") : occupied ? t("pool.leaseActive") : undefined} onClick={() => void deletePool(pool)}>{t("pool.delete")}</button>
              </footer>
            </article>;
          })}
        </div>
      </div>}
    </section>}
    <div className="proxyBoard">
      <div className="proxyStatusBar" role="group" aria-label={t("ux.status")}>
        {(["", "ok", "attention", "unchecked"] as const).map((s, i) => <button key={s} className={`proxyStatusTab${filters.state === s ? " active" : ""}`} aria-pressed={filters.state === s} disabled={busy} onClick={() => changeFilter({ state: s })}><span className={`proxyStatusMarker proxyStatusMarker-${s || "all"}`} />{t((["pv.all", "pv.available", "pv.attention", "pv.unchecked"] as const)[i])}<span className="proxyTabCount">{counts[(["total", "ok", "attention", "unchecked"] as const)[i]]}</span></button>)}
        <div className="spacer" /><IconButton icon="refresh" label={t("bar.refresh")} disabled={busy} onClick={() => { setError(null); void load(); }} />
      </div>
      <div className="proxyFilters">
        <input id="proxy-search" type="search" aria-label={t("ux.search")} placeholder={t("pv.search")} value={filters.query} disabled={busy} onChange={e => changeFilter({ query: e.target.value })} />
        <select id="proxy-protocol-filter" aria-label={t("px.type")} value={filters.protocol} disabled={busy} onChange={e => changeFilter({ protocol: e.target.value })}>
          <option value="">{t("ux.allProtocols")}</option>{["socks5", "http", "https", "wireguard"].map(s => <option key={s} value={s}>{s.toUpperCase()}</option>)}
        </select>
        <select id="proxy-country-filter" aria-label={t("ux.country")} value={filters.country} disabled={busy} onChange={e => changeFilter({ country: e.target.value })}>
          <option value="">{t("ux.allCountries")}</option>{countries.map(s => <option key={s} value={s}>{flag(s)} {regionName(s)}</option>)}<option value="unknown">{t("pv.unknownExit")}</option>
        </select>
        <select id="proxy-usage-filter" aria-label={t("ux.usage")} value={filters.usage} disabled={busy} onChange={e => changeFilter({ usage: e.target.value })}>
          <option value="">{t("ux.allUsage")}</option><option value="unused">{t("ux.unused")}</option><option value="used">{t("ux.used")}</option>
        </select>
        <details className="proxyMoreFilters"><summary aria-label={t("pv.moreFilters")}>{t("pv.moreFilters")}</summary><select id="proxy-state-filter" aria-label={t("ux.status")} value={filters.state} disabled={busy} onChange={e => changeFilter({ state: e.target.value })}>
          <option value="">{t("ux.allStatus")}</option><option value="attention">{t("pv.attention")}</option>{(["unchecked", "checking", "ok", "limited", "failed", "stale"] as const).map(s => <option key={s} value={s}>{t(`ux.state.${s}`)}</option>)}
        </select><select aria-label={t("ps.filter")} value={filters.session ?? ""} disabled={busy} onChange={e=>changeFilter({session:e.target.value as ProxyFilters["session"]})}>
          <option value="">{t("ps.all")}</option><option value="dynamic">{t("ps.dynamic")}</option><option value="fixed">{t("ps.fixed")}</option>
        </select></details>
        {Object.values(filters).some(Boolean) && <button className="ghost proxyReset" disabled={busy} onClick={() => { changeFilter(EMPTY_FILTERS); }}>{t("ux.reset")}</button>}
      </div>
      <div className={`proxyBatchBar${chosen.length ? " hasSelection" : ""}`}>
        <div className="proxyBatchContext">{chosen.length ? <><strong>{t("pv.selected", { n: chosen.length })}</strong><button className="ghost" disabled={busy} onClick={() => setSelected(new Set())}>{t("ux.clearSelection")}</button></> : <span className="muted">{t("pv.visible", { n: shown.length })}</span>}</div>
        <div className="spacer" />
        <ProxyChecker value={checker} onChange={setChecker} disabled={busy} />
        {checking ? <div className="proxyCheckProgress"><span role="status">{t("px.checkingN", checking)}</span><progress value={checking.done} max={checking.total} aria-label={t("px.checking")} /><button disabled={stopping} onClick={() => { batch.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button></div> : canCheck && <><button className="proxyCheckButton" disabled={busy || !shown.length} onClick={() => void checkRows(chosen.length ? chosen : shown)}><Icon name="probe" />{chosen.length ? t("bi.checkSelected", { n: chosen.length }) : t("ux.checkVisible", { n: shown.length })}</button>
          {!chosen.length && failed.length > 0 && <button className="ghost" disabled={busy} onClick={() => void checkRows(failed)}>{t("ux.retryFailed", { n: failed.length })}</button>}</>}
        {chosen.length > 0 && <button className="ghost proxyDeleteBatch" title={removable.length ? undefined : t("ux.deleteProtected")} aria-label={t("ux.deleteSelected", { n: removable.length })} disabled={busy || !removable.length} onClick={() => void deleteRows(removable)}>{t("pv.deleteUnused", { n: removable.length })}</button>}
        {chosen.length > removable.length && <span className="proxyProtected small muted" title={t("ux.protectedSelected", { n: chosen.length - removable.length })}><Icon name="lock" size={12} />{chosen.length - removable.length}</span>}
      </div>
      {(notice || importedCount > 0 || error || unreadable.length > 0) && <div className="proxyMessages">
        {notice && <div className="proxyMessage" role="status"><span>{notice}</span><IconButton icon="close" label={t("pv.dismiss")} onClick={() => setNotice(null)} /></div>}
        {importedCount > 0 && <div className="proxyMessage" role="status"><span>{t("ux.importReady", { n: importedCount })}</span><button className="ghost" onClick={onOpenProfiles}>{t("ux.openProfiles")}</button></div>}
        {error && <div className="proxyMessage isWarning" role="alert"><span>{error}</span><IconButton icon="close" label={t("pv.dismiss")} onClick={() => setError(null)} /></div>}
        {unreadable.length > 0 && <div className="proxyMessage isWarning"><span>{t("px.vaultUnreadable", { n: unreadable.length, list: unreadable.join(", ") })}{stillLocked && <> {t("px.vaultStillLocked")}</>}</span><button onClick={async () => { const v = await api.vaultStatus(true).catch(() => null); setStillLocked(v !== null && v.unreadable.length > 0); await load(); }}>{t("px.vaultRetry")}</button></div>}
      </div>}
    <div className="tableWrap proxyTableScroll" ref={scrollPane}>
      {loading ? <p className="empty" role="status">{t("ux.loading")}</p> : !rows.length ? <div className="proxyEmpty"><h3>{t("ux.emptyTitle")}</h3><p className="hint">{t("ux.emptyHint")}</p><button className="primary" onClick={()=>setPasting("paste")}>{t("bi.title")}</button></div> : !shown.length ? <p className="empty">{t("ux.noMatches")}</p> : <table className="grid proxyInventory">
        <thead><tr><th><input type="checkbox" aria-label={t("ux.selectVisible")} disabled={busy} ref={e => { if (e) e.indeterminate = chosen.length > 0 && chosen.length < shown.length; }} checked={chosen.length === shown.length} onChange={e => setSelected(new Set(e.target.checked ? shown.map(p => p.id) : []))} /></th>
          <SortTh k="name" sort={sort}>{t("pv.identity")}</SortTh><SortTh k="lastSeen" sort={sort}>{t("ux.resultHeading")}</SortTh><th>{t("pv.location")}</th><th>{t("pv.checkTime")}</th><SortTh k="usedBy" sort={sort} first="desc">{t("ux.usage")}</SortTh><th>{t("pv.actions")}</th></tr></thead>
        {groups.map(group => <tbody key={group.country || "unknown"} data-exit-country={group.country || "unknown"}>
          <tr className="proxyRegionHeading"><td><input type="checkbox" aria-label={t("pv.selectRegion", { region:group.country ? regionName(group.country) : t("pv.unknownExit") })} disabled={busy}
            checked={group.rows.every(p => selected.has(p.id))} ref={e=>{if(e)e.indeterminate=group.rows.some(p=>selected.has(p.id))&&!group.rows.every(p=>selected.has(p.id));}}
            onChange={e=>{const checked=e.target.checked;setSelected(previous=>{const next=new Set(previous);for(const p of group.rows)checked?next.add(p.id):next.delete(p.id);return next;});}} /></td>
            <th colSpan={6} scope="rowgroup"><span>{group.country ? <><span className="flag">{flag(group.country)}</span> {regionName(group.country)}</> : t("pv.unknownExit")}</span><span className="proxyRegionCount">{t("pv.regionCount", { n:group.rows.length })}</span></th></tr>
          {group.rows.map((p, index) => {
          const action = proxyActionFor(p), locked = proxyLock(p, myEmail, t), live = running(p.id);
          const protectedReason = locked ?? (usedBy(p.id) || poolCount(p.id) ? t("ux.deleteProtected") : local && !poolDataReady ? t("pool.loadFailed") : undefined);
          const result=observation(p);
          return <tr key={p.id} className={selected.has(p.id) ? "proxySelectedRow" : undefined}>
            <td><input type="checkbox" aria-label={p.name} disabled={busy} checked={selected.has(p.id)} onChange={() => setSelected(s => { const next = new Set(s); next.has(p.id) ? next.delete(p.id) : next.add(p.id); return next; })} /></td>
            <td><div className="proxyIdentity"><span className="proxyIndex">{String(index+1).padStart(2,"0")}</span><div><button className="proxyName" title={p.name} aria-label={t("pv.openDetail", { name:p.name })} onClick={() => {setSessionFeedback(null);setDetailId(p.id);}}>{p.name}</button><div className="proxyIdentityMeta"><span className="proxyProtocol">{p.kind.toUpperCase()}</span><span className="proxyEndpoint" title={`${p.host}:${p.port}`}>{p.host}:{p.port}</span>{p.username && <span className="proxyAuth" title={t("bi.authFound")}><Icon name="lock" size={11} /></span>}</div><ProxySession info={p.session} compact /></div></div></td>
            <td><ProxyResult result={result} pending={action?.status === "pending"} compact />{action?.action === "rotate" && action.status === "error" && <div className="warn small">{t("px.rotateFailed")}</div>}</td>
            <td className="proxyLocation">{result?.ok && result.country ? <><div><span className="flag">{flag(result.country)}</span> {regionName(result.country)}</div><span className="proxyCellSecondary" title={[result.region,result.city,result.timezone].filter(Boolean).join(" · ")}>{result.city || result.region || result.timezone || "—"}</span></> : <span className="muted">—</span>}</td>
            <td className="proxyCheckTime">{result ? <><span className="proxyDuration">{result.network_ms ?? result.ms ?? "—"}{(result.network_ms ?? result.ms) !== undefined && <span> ms</span>}</span>{result.checked_at && <time className="proxyCellSecondary" dateTime={new Date(result.checked_at).toISOString()} aria-label={t("ux.checkedAt", {time:new Date(result.checked_at).toLocaleString()})} title={t("ux.checkedAt", {time:new Date(result.checked_at).toLocaleString()})}>{new Date(result.checked_at).toLocaleTimeString([], {hour:"2-digit",minute:"2-digit"})}</time>}</> : <span className="muted">—</span>}</td>
            <td className="proxyUsage" title={[...(used.get(p.id)?.map(profile => profile.name) ?? []), ...pools.filter(pool => pool.members.some(member => member.proxy_id === p.id)).map(pool => pool.name)].join(", ")}>{usedBy(p.id) ? <span className="proxyBound"><Icon name="people" size={12} />{t("px.usedByN", { n: usedBy(p.id) })}</span> : poolCount(p.id) === 0 ? <span className="muted">{t("pv.unassigned")}</span> : null}{poolCount(p.id) > 0 && <span className="proxyCellSecondary">{t("px.inPools", { n: poolCount(p.id) })}</span>}{live > 0 && <span className="proxyCellSecondary ok">{t("ux.running", { n: live })}</span>}</td>
            <td className="actions"><div>
              {canCheck && <IconButton icon="probe" label={t("px.check")} disabled={busy || action?.status === "pending"} onClick={async () => { await onCheckProxy(p, checker || null); await load(); }} />}
              <IconButton icon="pencil" label={t("row.edit")} disabled={busy || action?.status === "pending"} onClick={() => setEditing(p)} />
              <IconButton icon="trash" danger label={t("row.delete")} title={protectedReason} disabled={busy || !!protectedReason || action?.status === "pending"} onClick={() => void deleteRows([p])} />
            </div></td>
          </tr>;
        })}</tbody>)}
      </table>}
    </div><footer className="proxyTableFoot"><span aria-live="polite">{t("ux.visible", { shown:shown.length, total:rows.length, selected:chosen.length })}</span><span title={t("pv.detailHint")}>{t("pv.groupHint")}</span></footer></div></section>
    {detail && <ProxyDetail proxy={detail} result={observation(detail)} pending={proxyActionFor(detail)?.status === "pending"} boundCount={usedBy(detail.id)} onClose={() => {if(!busy)setDetailId(null);}}>
      {canCheck && <button disabled={busy || proxyActionFor(detail)?.status === "pending"} onClick={async () => {await onCheckProxy(detail, checker || null); await load();}}><Icon name="probe" />{t("px.check")}</button>}
      {canCheck && <button disabled={busy} onClick={() => {setDetailId(null); setDiagnosing(detail);}}>{t("net.diagnose")}</button>}
      {canRotate && !!detail.rotate_url && !proxyLock(detail,myEmail,t) && <button disabled={busy || !!running(detail.id) || proxyActionFor(detail)?.status === "pending"} title={running(detail.id) ? t("ux.runningProtected") : undefined} onClick={async () => {await onRotateProxy(detail);await load();}}>{t("px.rotateNow")}</button>}
      {local && detail.session && <button ref={sessionRenewControl} className="proxySessionRenew" disabled={busy || !!running(detail.id) || proxyActionFor(detail)?.status === "pending"} title={running(detail.id) ? t("ux.runningProtected") : undefined} onClick={() => void renewSession(detail)}>{t(renewing === detail.id ? "ps.renewing" : "ps.renew")}</button>}
      <button className="ghost" disabled={busy} onClick={() => {setDetailId(null);setEditing(detail);}}>{t("row.edit")}</button>
      {sessionFeedback?.id === detail.id && <p className={`proxySessionFeedback ${sessionFeedback.error ? "error" : ""}`} role={sessionFeedback.error ? "alert" : "status"}>{sessionFeedback.text}</p>}
      {sessionFeedback?.id === detail.id && sessionFeedback.error && <button disabled={busy} onClick={async()=>{if(await load()){setSessionFeedback(null);sessionRenewControl.current?.focus();}}}>{t("ps.refresh")}</button>}
    </ProxyDetail>}
    {editing !== undefined && <ProxyForm editing={editing} myEmail={myEmail} boundCount={editing ? usedBy(editing.id) : 0} runningCount={editing ? running(editing.id) : 0} onClose={() => setEditing(undefined)} onSaved={async id => { onProxySaved(id); setEditing(undefined); await load(); }} />}
    {pasting && <ProxyPaste scope={draftScope} initialMode={pasting} origin={local ? "local" : "team"} onClose={() => setPasting(false)} onSaved={result => {setImportedCount(result.saved.length);void load();}} />}
    {diagnosing && <NetworkReport proxy={{ id: diagnosing.id, name: diagnosing.name, kind: diagnosing.kind, display: `${diagnosing.host}:${diagnosing.port}`, country: diagnosing.last_country }} checkerUrl={checker || null} onClose={() => { setDiagnosing(null); void load(); }} />}
  </>;
}

function ProxyDetail({proxy, result, pending, boundCount, onClose, children}: {proxy:LocalProxy;result?:ProxyCheckResult;pending:boolean;boundCount:number;onClose:()=>void;children:ReactNode}) {
  const {t}=useI18n();
  const modal=useProxyDialog(onClose);
  return <div className="scrim proxyDetailScrim" onMouseDown={e=>e.target===e.currentTarget&&onClose()}><div ref={modal} className="modal proxyDetail" role="dialog" aria-modal="true" aria-labelledby="proxy-detail-title">
    <div className="proxyDetailHead"><div><span className="proxyEyebrow">{t("pv.proxyDetail")}</span><h2 id="proxy-detail-title">{proxy.name}</h2></div><IconButton icon="close" label={t("pv.closeDetail")} onClick={onClose} /></div>
    <div className="proxyDetailBody"><div className="proxyDetailVerdict"><ProxyResult result={result} pending={pending} /></div>
      <h3>{t("pv.connection")}</h3><dl className="proxyDetailFields"><dt>{t("px.type")}</dt><dd><span className="proxyProtocol">{proxy.kind.toUpperCase()}</span></dd><dt>{t("px.address")}</dt><dd className="mono">{proxy.host}:{proxy.port}</dd><dt>{t("bi.credentials")}</dt><dd>{t(proxy.username ? "bi.authFound" : "bi.noAuth")}</dd><dt>{t("ux.usage")}</dt><dd>{boundCount ? t("px.usedByN", {n:boundCount}) : t("ux.unused")}</dd>{proxy.added_by && <><dt>{t("pv.addedBy")}</dt><dd>{proxy.added_by}</dd></>}</dl>
      <ProxySession info={proxy.session} />
      <p className="proxyDetailNote">{t("ux.saveIndependent")}</p>
    </div><div className="proxyDetailActions">{children}</div>
  </div></div>;
}
