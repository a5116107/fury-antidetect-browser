// SPDX-License-Identifier: AGPL-3.0-or-later
import {useEffect, useRef, useState} from "react";
import {api, type ActivityKind, type ActivityPage, type ActivitySite, type ActivityTab, type ActivityVisit, type Profile} from "../api";
import {useI18n} from "../i18n";

export function SiteActivity({profile, onCookies,onClean}: {profile: Profile; onCookies: (host: string) => void;onClean?:(origin:string)=>void}) {
  const {t, say} = useI18n();
  const [days, setDays] = useState<7 | 30 | 90 | null>(30);
  const [data, setData] = useState<ActivityPage | null>(null);
  const [kind, setKind] = useState<ActivityKind>("sites");
  const [site, setSite] = useState<string | undefined>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [expired, setExpired] = useState(false);
  const [full, setFull] = useState(false);
  const alive = useRef(true), flight = useRef(false), snapshot = useRef<string | null>(null), request = useRef<string | null>(null);
  const panel = useRef<HTMLElement>(null), focusBack = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (!busy && focusBack.current) {
      if (document.activeElement === document.body) {
        (focusBack.current.isConnected && !focusBack.current.matches(":disabled") ? focusBack.current : panel.current)?.focus();
      }
      focusBack.current = null;
    }
  }, [busy]);
  const local = profile.origin === "local";
  const allowed = local || ["view", "launch", "read_site_activity"].every(p => profile.permissions.includes(p as "view" | "launch" | "read_site_activity"));
  const canRead = allowed && (local || profile.running);
  const readable = useRef(canRead); readable.current = canRead;
  const release = (id: string) => {void api.siteActivity(profile.id, profile.origin, {action: "close", snapshot: id}).catch(() => {});};

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (request.current) void api.siteActivity(profile.id, profile.origin, {action: "cancel", request_id: request.current}).catch(() => {});
      if (snapshot.current) release(snapshot.current);
    };
  }, [profile.id, profile.origin]);
  useEffect(() => {
    if (!canRead) {setData(null); if (snapshot.current) release(snapshot.current); snapshot.current = null;}
  }, [canRead]);
  useEffect(() => {
    if (!data) return;
    setExpired(false);
    const timer = setTimeout(() => setExpired(true), data.expires_in_seconds * 1000);
    return () => clearTimeout(timer);
  }, [data]);

  async function read() {
    if (flight.current || !canRead) return;
    focusBack.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    flight.current = true; setBusy(true); setError(null);
    if (snapshot.current) release(snapshot.current);
    snapshot.current = null; setData(null); setFull(false); setSite(undefined); setKind("sites");
    const id = crypto.randomUUID(); request.current = id;
    try {
      const result = await api.siteActivity(profile.id, profile.origin, {action: "read", request_id: id, days});
      if (!alive.current || !readable.current) {release(result.snapshot); return;}
      snapshot.current = result.snapshot; setData(result);
    } catch (failure) {if (alive.current) setError(say(failure));}
    finally {flight.current = false; request.current = null; if (alive.current) setBusy(false);}
  }
  async function page(nextKind: ActivityKind, offset = 0, nextSite: string | null | undefined = site, nextFull = full) {
    if (flight.current || !snapshot.current || !canRead || expired) return;
    focusBack.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    flight.current = true; setBusy(true); setError(null);
    try {
      const result = await api.siteActivity(profile.id, profile.origin, {action: "page", snapshot: snapshot.current, kind: nextKind, offset, limit: 100, site: nextSite ?? undefined, full_url: nextFull});
      if (!alive.current || !readable.current) return;
      setData(result); setKind(nextKind); setSite(nextSite ?? undefined); setFull(nextFull);
    } catch (failure) {if (alive.current) {setError(say(failure)); setFull(false);}}
    finally {flight.current = false; if (alive.current) setBusy(false);}
  }
  const date = (ms: number | null) => ms === null ? "—" : new Date(ms).toLocaleString();
  const count = (n: number | null) => n === null ? t("activity.unknownCount") : n.toLocaleString();
  const tabsCount = (n: number) => data?.tabs_state === "observed" || data?.tabs_state === "not_running" ? n.toLocaleString() : t("activity.unknownCount");
  const historyBusy = data?.history_state === "busy";
  const disabled = busy || !data || expired || !canRead;

  return <section ref={panel} tabIndex={-1} className="siteActivity" aria-label={t("activity.sites")} aria-busy={busy}>
    <div className="siteActivityToolbar">
      <label>{t("activity.range")}<select value={days ?? "all"} disabled={busy} onChange={e => {setDays(e.target.value === "all" ? null : Number(e.target.value) as 7 | 30 | 90); setData(null); if (snapshot.current) release(snapshot.current); snapshot.current = null;}}>
        {[7, 30, 90].map(n => <option key={n} value={n}>{t("activity.days", {n})}</option>)}<option value="all">{t("activity.allRetained")}</option>
      </select></label>
      <button className="primary" disabled={busy || !canRead} onClick={() => {void read();}}>{t(data ? "activity.reread" : "activity.read")}</button>
      {busy && request.current && <button onClick={() => {void api.siteActivity(profile.id, profile.origin, {action: "cancel", request_id: request.current!}).catch(failure => setError(say(failure)));}}>{t("ui.cancel")}</button>}
    </div>
    {!allowed && <p className="warn" role="status">{t("activity.noPermission")}</p>}
    {allowed && !canRead && <p className="warn" role="status">{t("activity.startTeam")}</p>}
    {error && <p className="error" role="alert">{error}</p>}
    {busy && <p role="status">{t("activity.reading")}</p>}
    {!data && !busy && <div className="cookieEmpty"><strong>{t("activity.notRead")}</strong><p className="hint">{t("activity.notReadHint")}</p></div>}
    {data && canRead && <>
      <div className="siteActivitySummary">
        <div><span>{t("activity.visits")}</span><strong>{count(data.retained_visits)}</strong></div>
        <div><span>{t("activity.tabs")}</span><strong>{tabsCount(data.current_tabs)}</strong></div>
        <p className="hint">{t("activity.observed", {at: date(data.observed_at_ms)})}<br/>{t("activity.snapshotHint")}</p>
      </div>
      {historyBusy && <p className="warn" role="status">{t("activity.historyBusy")}</p>}
      {data.history_state === "not_retained" && <p className="hint">{t("activity.notRetained")}</p>}
      {data.tabs_state === "connection_required" && <p className="hint">{t("activity.connectionRequired")}</p>}
      {data.tabs_state === "unavailable" && <p className="warn">{t("activity.tabsUnavailable")}</p>}
      {expired && <p className="warn" role="status">{t("activity.snapshotExpired")}</p>}
      <div className="siteActivityViews" role="group" aria-label={t("activity.view")}>
        {(["sites", "visits", "tabs"] as const).map(view => <button key={view} aria-pressed={kind === view} disabled={disabled || (view === "visits" && historyBusy)} onClick={() => {void page(view, 0);}}>{t(`activity.${view}`)}</button>)}
        {site && <button disabled={disabled} onClick={() => {void page("sites", 0, null, false);}}>{t("activity.allSites")}</button>}
      </div>
      {site && <div className="siteActivityContext"><strong>{site}</strong><button disabled={busy} onClick={() => onCookies(site)}>{t("activity.cookies")}</button></div>}
      {kind !== "sites" && <div className="siteActivityPrivacy"><p className="hint">{t(full ? "activity.fullWarning" : "activity.redacted")}</p><button disabled={disabled} onClick={() => {void page(kind, data.offset, site, !full);}}>{t(full ? "activity.hideFull" : "activity.showFull")}</button></div>}
      <div className="cookieTableWrap" tabIndex={0} aria-label={t(`activity.${kind}`)}>
        {kind === "sites" ? <table className="grid siteActivityTable"><thead><tr><th>{t("activity.host")}</th><th>{t("activity.visits")}</th><th>{t("activity.lastVisit")}</th><th>{t("activity.tabs")}</th><th>{t("cm.actions")}</th></tr></thead><tbody>
          {(data.items as ActivitySite[]).map(row => <tr key={row.key}><td><button className="link" disabled={disabled || historyBusy} onClick={() => {void page("visits", 0, row.key, false);}}>{row.key}</button><div className="hint">{row.origins.join(" · ")}</div></td><td>{count(row.retained_visits)}</td><td>{date(row.last_visit_ms)}</td><td>{tabsCount(row.current_tabs)}</td><td><button disabled={disabled} onClick={() => {void page("tabs", 0, row.key, false);}}>{t("activity.current")}</button>{onClean&&(local||profile.permissions.includes("manage_site_data"))&&row.origins.map(origin=><button key={origin} className="link" disabled={disabled} onClick={()=>onClean(origin)}>{t("sc.cleanOrigin",{origin})}</button>)}</td></tr>)}
        </tbody></table> : <table className="grid siteActivityTable"><thead><tr>{kind === "visits" && <th>{t("activity.visitedAt")}</th>}<th>{t("activity.address")}</th><th>{t("activity.host")}</th></tr></thead><tbody>
          {(data.items as (ActivityVisit | ActivityTab)[]).map(row => <tr key={row.id}>{"at_ms" in row && <td>{date(row.at_ms)}</td>}<td><code>{row.url}</code></td><td>{row.site_key}</td></tr>)}
        </tbody></table>}
        {!data.items.length && <div className="cookieEmpty"><strong>{t(kind === "tabs" ? "activity.noTabs" : "activity.noRetained")}</strong><p className="hint">{t("activity.notProof")}</p></div>}
      </div>
      <div className="cookiePagination"><span>{t("activity.pageCount", {from: data.total ? data.offset + 1 : 0, to: data.offset + data.items.length, total: data.total})}</span><button disabled={disabled || data.offset === 0} onClick={() => {void page(kind, Math.max(0, data.offset - 100));}}>{t("activity.previous")}</button><button disabled={disabled || data.next_offset === null} onClick={() => {void page(kind, data.next_offset!);}}>{t("cm.nextPage")}</button></div>
    </>}
  </section>;
}
