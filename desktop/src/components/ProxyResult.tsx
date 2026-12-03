// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ProxyCheckResult } from "../api";
import { useI18n } from "../i18n";
import { proxyState } from "../proxyExperience";

/** The same verdict in import, saved inventory, proxy form and profile form. */
export function ProxyResult({ result, pending = false, compact = false }: { result?: ProxyCheckResult | null; pending?: boolean; compact?: boolean }) {
  const { t }=useI18n();
  const state=proxyState(result,pending);
  const failure=() => {
    if (!result) return "";
    if (result.proxy_ok) {
      if (result.error_code === "timeout") return t("ux.lookupTimeout");
      if (result.checker_status) return t(result.checker_status === 429 ? "bi.checkerLimited" : "bi.checkerFailed",{status:result.checker_status});
      return t("ux.lookupFailed");
    }
    if (["socksAuth","socksNoLogin"].includes(result.error_code ?? "")) return t("bi.authFailed");
    if (result.error_code === "frontProxy") return t("bi.frontFailed");
    if (["protocol","notTls"].includes(result.error_code ?? "")) return t("bi.protocolFailed");
    if (result.error_code === "timeout") return t("bi.timeout");
    if (result.error_code === "handshakeClosed") return t("pxc.handshakeClosed");
    return t("bi.routeFailed");
  };
  return <div className={`proxyResult proxyResult-${state}${compact ? " proxyResultCompact" : ""}`} data-proxy-state={state}>
    <div className="proxyState" role={pending ? "status" : undefined} title={t(`ux.state.${state}`)}><span className="proxyDot" />{t(compact ? `pv.state.${state}` : `ux.state.${state}`)}</div>
    {result && !pending && <>
      {result.ok && <><div className="mono proxyIp">{result.ip ?? "—"}</div>
        {!compact && <><div className="small">{[result.country,result.region,result.city,result.timezone].filter(Boolean).join(" · ") || t("bi.geoMissing")}</div>
        <div className="muted small">{t("px.checkOk",{ms:result.network_ms ?? result.ms ?? 0})} · {t(result.geo_source === "local" ? "bi.localGeo" : "bi.remoteGeo")}</div></>}</>}
      {!result.ok && <div className={compact ? "proxyFailureBrief" : "small"} title={failure()}>{failure()}</div>}
      {!compact && result.checked_at && <time className="muted small" dateTime={new Date(result.checked_at).toISOString()}>{t("ux.checkedAt",{time:new Date(result.checked_at).toLocaleString()})}</time>}
      {!compact && result.route_changed && <div className="hint">{t("ux.routeChanged")}</div>}
      {!compact && result.suggested_kind && <div className="hint">{t("bi.protocolSuggestion",{kind:result.suggested_kind})}</div>}
      {(result.error_detail || result.error || result.geo_warning) && !compact && <details className="proxyDetails"><summary>{t("ux.details")}</summary><p className="hint">{result.error_detail || result.error || result.geo_warning}</p></details>}
    </>}
  </div>;
}
