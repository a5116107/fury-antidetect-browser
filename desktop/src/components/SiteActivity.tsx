// SPDX-License-Identifier: AGPL-3.0-or-later
import {useLayoutEffect, useRef, useState} from "react";
import {api, type ActivityKind, type ActivityPage, type ActivityRequest, type ActivitySite, type ActivityTab, type ActivityVisit, type Profile} from "../api";
import {useI18n} from "../i18n";

type ActivityLoad = Extract<ActivityRequest, {action: "read" | "page"}>;

export function SiteActivity({profile, onCookies,onClean}: {profile: Profile; onCookies: (host: string) => void;onClean?:(origin:string)=>void}) {
  const {t, say} = useI18n();
  const [days, setDays] = useState<7 | 30 | 90 | null>(30);
  const [data, setData] = useState<ActivityPage | null>(null);
  const kind = data?.kind ?? "sites";
  const [site, setSite] = useState<string | undefined>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [deadline, setDeadline] = useState(0);
  const expired = !!data && !deadline;
  // Keep the masked page intact. Hiding addresses must work even while offline.
  const [revealed, setRevealed] = useState<ActivityPage["items"] | null>(null);
  const snapshot = useRef<string | null>(null), pending = useRef<ActivityLoad | null>(null);
  const panel = useRef<HTMLElement>(null), focusBack = useRef<HTMLElement | null>(null);
  const readButton = useRef<HTMLButtonElement>(null);
  const previousButton = useRef<HTMLButtonElement>(null), nextButton = useRef<HTMLButtonElement>(null);
  const table = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (table.current) table.current.scrollTop = 0;
  }, [data]);
  useLayoutEffect(() => {
    const trigger = focusBack.current;
    if (busy || !trigger) return;
    const active = document.activeElement;
    // At a page boundary the same button remains present but disabled.
    // Focus the enabled direction without moving a user who already left it.
    if (active === document.body || (active?.matches(":disabled") && panel.current?.contains(active))) {
      const alternate = trigger === nextButton.current ? previousButton.current :
        trigger === previousButton.current ? nextButton.current : null;
      const restored = [trigger, alternate].find(node => node?.isConnected && !node.matches(":disabled"));
      (restored ?? panel.current)?.focus();
    }
    focusBack.current = null;
  }, [busy, expired]);
  const local = profile.origin === "local";
  const allowed = local || (["view", "launch", "read_site_activity"] as const).every(p => profile.permissions.includes(p));
  const canRead = allowed && (local || profile.running);
  const release = (id: string) => {void api.siteActivity(profile.id, profile.origin, {action: "close", snapshot: id}).catch(() => {});};
  function closeSnapshot() {
    if (snapshot.current) release(snapshot.current);
    snapshot.current = null;
  }
  function resetView() {
    closeSnapshot();
    setData(null); setRevealed(null); setSite(undefined); setDeadline(0); setError(null);
  }
  function discardRequest() {
    const op = pending.current;
    pending.current = null;
    if (op?.action === "read") {
      void api.siteActivity(profile.id, profile.origin, {action: "cancel", request_id: op.request_id}).catch(() => {});
    }
  }
  useLayoutEffect(() => {
    resetView(); setBusy(false);
    return () => {
      discardRequest();
      closeSnapshot();
    };
  }, [profile.id, profile.origin, canRead]);
  function expire() {
    if (focusBack.current || panel.current?.contains(document.activeElement)) focusBack.current = readButton.current;
    discardRequest(); closeSnapshot();
    setBusy(false); setRevealed(null); setDeadline(0);
  }
  useLayoutEffect(() => {
    if (!deadline) return;
    const timer = setTimeout(expire, deadline - Date.now());
    return () => clearTimeout(timer);
  }, [deadline]);

  async function load(op: ActivityLoad) {
    if (pending.current || !canRead) return;
    if (op.action === "page" && (expired || op.snapshot !== snapshot.current)) return;
    focusBack.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    pending.current = op;
    if (op.action === "read") resetView();
    else {setError(null); setRevealed(null);}
    setBusy(true);
    try {
      const result = await api.siteActivity(profile.id, profile.origin, op);
      if (pending.current !== op) {
        if (op.action === "read") release(result.snapshot);
        return;
      }
      // Paging and revealing may shorten a snapshot's lifetime, never renew it.
      const now = Date.now();
      const until = Math.min(op.action === "read" ? Infinity : deadline, now + result.expires_in_seconds * 1000);
      if (op.action === "read") snapshot.current = result.snapshot;
      if (op.action === "page" && op.full_url) {
        if (until > now) setRevealed(result.items);
      } else {
        setData(result); setSite(op.action === "page" ? op.site : undefined);
      }
      if (until > now) setDeadline(until);
      else expire();
    } catch (failure) {
      if (pending.current !== op) return;
      const code = (failure as {code?: string})?.code;
      // Team activity uses the shared site-data permission check in the Agent.
      if (code === "activity.accessChanged" || code === "activity.snapshotExpired" || code === "activity.startTeam" ||
          code === "activity.missing" || code === "ck.accessChanged" || code === "ck.accessUnavailable") resetView();
      setError(say(failure));
    } finally {
      if (pending.current === op) {pending.current = null; setBusy(false);}
    }
  }
  function page(nextKind: ActivityKind, offset = 0, nextSite: string | null = site ?? null, reveal = false) {
    if (data) void load({action: "page", snapshot: data.snapshot, kind: nextKind, offset, limit: 100, site: nextSite ?? undefined, full_url: reveal});
  }
  const date = (ms: number | null) => ms === null ? "—" : new Date(ms).toLocaleString();
  const count = (n: number | null) => n === null ? t("activity.unknownCount") : n.toLocaleString();
  const tabsCount = (n: number) => data?.tabs_state === "observed" || data?.tabs_state === "not_running" ? n.toLocaleString() : t("activity.unknownCount");
  const historyBusy = data?.history_state === "busy";
  const disabled = busy || !data || expired || !canRead;

  return <section ref={panel} tabIndex={-1} className="siteActivity" aria-label={t("activity.sites")} aria-busy={busy}>
    <div className="siteActivityToolbar">
      <label>{t("activity.range")}<select value={days ?? "all"} disabled={busy} onChange={e => {setDays(e.target.value === "all" ? null : Number(e.target.value) as 7 | 30 | 90); resetView();}}>
        {[7, 30, 90].map(n => <option key={n} value={n}>{t("activity.days", {n})}</option>)}<option value="all">{t("activity.allRetained")}</option>
      </select></label>
      <button ref={readButton} className="primary" disabled={busy || !canRead} onClick={() => {void load({action: "read", request_id: crypto.randomUUID(), days});}}>{t(data ? "activity.reread" : "activity.read")}</button>
      {busy && !data && <button onClick={() => {discardRequest(); setBusy(false); setError(t("activity.cancelled"));}}>{t("ui.cancel")}</button>}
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
        {(["sites", "visits", "tabs"] as const).map(view => <button key={view} aria-pressed={kind === view} disabled={disabled || (view === "visits" && historyBusy)} onClick={() => {page(view, 0);}}>{t(`activity.${view}`)}</button>)}
        {site && <button disabled={disabled} onClick={() => {page("sites", 0, null);}}>{t("activity.allSites")}</button>}
      </div>
      {site && <div className="siteActivityContext"><strong>{site}</strong><button disabled={busy} onClick={() => onCookies(site)}>{t("activity.cookies")}</button></div>}
      {kind !== "sites" && <div className="siteActivityPrivacy">
        <p className="hint">{t(revealed ? "activity.fullWarning" : "activity.redacted")}</p>
        <button disabled={disabled} onClick={() => revealed ? setRevealed(null) : page(kind, data.offset, site, true)}>
          {t(revealed ? "activity.hideFull" : "activity.showFull")}
        </button>
      </div>}
      <div ref={table} className="siteActivityTableWrap" role="region" tabIndex={0} aria-label={t(`activity.${kind}`)} onKeyDown={event => {
        if (event.target !== event.currentTarget || event.shiftKey || event.altKey || event.metaKey ||
            (event.key !== "Home" && event.key !== "End")) return;
        // The outer panel also scrolls in compact layouts. Keep edge keys on this table.
        event.preventDefault();
        event.currentTarget.scrollTop = event.key === "Home" ? 0 : event.currentTarget.scrollHeight;
      }}>
        {kind === "sites" ? <table className="grid siteActivityTable"><thead><tr><th>{t("activity.host")}</th><th>{t("activity.visits")}</th><th>{t("activity.lastVisit")}</th><th>{t("activity.tabs")}</th><th>{t("cm.actions")}</th></tr></thead><tbody>
          {(data.items as ActivitySite[]).map(row => <tr key={row.key}><td><button className="link" disabled={disabled || historyBusy} onClick={() => {page("visits", 0, row.key);}}>{row.key}</button><div className="hint">{row.origins.join(" · ")}</div></td><td>{count(row.retained_visits)}</td><td>{date(row.last_visit_ms)}</td><td>{tabsCount(row.current_tabs)}</td><td><button disabled={disabled} onClick={() => {page("tabs", 0, row.key);}}>{t("activity.current")}</button>{onClean&&(local||profile.permissions.includes("manage_site_data"))&&row.origins.map(origin=><button key={origin} className="link" disabled={disabled} onClick={()=>onClean(origin)}>{t("sc.cleanOrigin",{origin})}</button>)}</td></tr>)}
        </tbody></table> : <table className="grid siteActivityTable"><thead><tr>{kind === "visits" && <th>{t("activity.visitedAt")}</th>}<th>{t("activity.address")}</th><th>{t("activity.host")}</th></tr></thead><tbody>
          {((revealed ?? data.items) as (ActivityVisit | ActivityTab)[]).map(row => <tr key={row.id}>{"at_ms" in row && <td>{date(row.at_ms)}</td>}<td><code>{row.url}</code></td><td>{row.site_key}</td></tr>)}
        </tbody></table>}
        {!data.items.length && <div className="cookieEmpty"><strong>{t(kind === "tabs" ? "activity.noTabs" : "activity.noRetained")}</strong><p className="hint">{t("activity.notProof")}</p></div>}
      </div>
      <div className="cookiePagination"><span role="status">{t("activity.pageCount", {from: data.total ? data.offset + 1 : 0, to: data.offset + data.items.length, total: data.total})}</span><button ref={previousButton} disabled={disabled || data.offset === 0} onClick={() => {page(kind, Math.max(0, data.offset - 100));}}>{t("activity.previous")}</button><button ref={nextButton} disabled={disabled || data.next_offset === null} onClick={() => {page(kind, data.next_offset!);}}>{t("cm.nextPage")}</button></div>
    </>}
  </section>;
}
