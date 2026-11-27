// SPDX-License-Identifier: AGPL-3.0-or-later
import type { LocalProxy, ProxyCheckResult, ProxyDraft } from "./api";
import type { ProxyAction } from "./proxyAction";

export type ProxyState = "unchecked" | "checking" | "ok" | "limited" | "failed" | "stale";
export function proxyState(result?: ProxyCheckResult | null, pending = false, now = Date.now()): ProxyState {
  if (pending) return "checking";
  if (!result) return "unchecked";
  if (result.route_changed || result.checked_at && now - result.checked_at > 15 * 60_000) return "stale";
  return result.ok ? "ok" : result.proxy_ok ? "limited" : "failed";
}
export function proxyObservation(proxy: LocalProxy, action?: ProxyAction): ProxyCheckResult | undefined {
  if (!action) return proxy.last_check;
  if (action.action === "rotate") return proxy.last_check;
  if (action.status === "pending") return action.afterRotation ? undefined : proxy.last_check;
  return {
    ok: action.status === "ok", proxy_ok: action.proxyConnected, error: action.error,
    error_code: action.errorCode, checker_status: action.checkerStatus, geo_source: action.geoSource,
    suggested_kind: action.suggestedKind, ms: action.ms, checked_at: action.checkedAt,
    route_changed: proxy.last_check?.route_changed && (proxy.last_check.checked_at ?? 0) >= (action.checkedAt ?? 0),
    ip: action.exit?.ip ?? undefined, country: action.exit?.country ?? undefined,
    region: action.exit?.region, city: action.exit?.city ?? undefined, timezone: action.exit?.timezone ?? undefined,
  };
}
export function validProxyEndpoint(host: string, port: string | number): boolean {
  return !!host.trim() && !/[\s/@?#\x00-\x1f\x7f]/.test(host.trim())
    && /^\d+$/.test(String(port)) && Number(port) >= 1 && Number(port) <= 65535;
}
/** All bulk actions use visible rows, even when a filter changes mid-session. */
export function scopedSelection<T extends { id: string }>(rows: readonly T[], selected: ReadonlySet<string>): T[] {
  return rows.filter(row => selected.has(row.id));
}
export interface ProxyFilters { session?: "" | "dynamic" | "fixed"; query: string; protocol: string; country: string; state: string; usage: string }
export function matchesProxy(proxy: LocalProxy, filters: ProxyFilters, result: ProxyCheckResult | undefined, pending: boolean, used: number): boolean {
  const q=filters.query.trim().toLocaleLowerCase();
  const text=[proxy.name, proxy.host, String(proxy.port), result?.ip, result?.country ?? proxy.last_country, result?.city, result?.region, proxy.session?.requested_country, proxy.session?.label].filter(Boolean).join(" ").toLocaleLowerCase();
  return (!q || text.includes(q)) && (!filters.protocol || proxy.kind === filters.protocol)
    && (!filters.country || (result?.country ?? proxy.last_country) === filters.country)
    && (!filters.state || (filters.state === "attention" ? ["limited", "failed", "stale"].includes(proxyState(result,pending)) : proxyState(result,pending) === filters.state))
    && (!filters.usage || (filters.usage === "used" ? used > 0 : used === 0))
    && (!filters.session || (filters.session === "dynamic" ? !!proxy.session : !proxy.session));
}
/** Order every write including clear; a slow old save never resurrects a draft. */
export function draftWriter(save: (value: ProxyDraft | null) => Promise<unknown>) {
  let pending: Promise<unknown>=Promise.resolve();
  return { write(value: ProxyDraft | null) { pending=pending.catch(() => {}).then(() => save(value)); return pending; } };
}
export function remainingDraft(draft: ProxyDraft, handled: ReadonlySet<number>): ProxyDraft {
  const lines=draft.text.split(/\r?\n/);
  const kept=lines.map((text,i) => ({ text, line:i+1 })).filter(row => !handled.has(row.line));
  return { ...draft, text:kept.map(row => row.text).join("\n"), selected:kept.flatMap((row,i) => draft.selected?.includes(row.line) ? [i+1] : []) };
}
