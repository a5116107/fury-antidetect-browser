// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ProxySessionInfo } from "../api";
import { useI18n } from "../i18n";
import { flag } from "../flag";

/** One safe explanation for the import preview, inventory and details. */
export function ProxySession({ info, compact = false }: { info?: ProxySessionInfo | null; compact?: boolean }) {
  const { t } = useI18n();
  if (!info) return null;
  if (compact) return <span className="proxySessionCompact" title={t("ps.hint")}>
    <span>{t("ps.short")}</span><span>{flag(info.requested_country)} {info.requested_country}</span><code>{info.label}</code>
  </span>;
  return <section className="proxySessionSection" aria-label={t("ps.title")}>
    <h3>{t("ps.title")}</h3>
    <dl className="proxyDetailFields">
      <dt>{t("ps.requestedCountry")}</dt><dd>{flag(info.requested_country)} {info.requested_country}</dd>
      <dt>{t("ps.label")}</dt><dd><code className="proxySessionLabel">{info.label}</code></dd>
      <dt>{t("ps.format")}</dt><dd>{t(`ps.format.${info.format}` as never)}</dd>
      <dt>{t("ps.duration")}</dt><dd>{info.requested_duration && info.duration_parameter ? <><code>{info.duration_parameter}-</code>{t("ps.durationValue", {n:info.requested_duration})}</> : t("ps.notSpecified")}</dd>
    </dl>
    {info.provider_options.length > 0 && <details className="proxySessionOptions"><summary>{t("ps.options")}</summary>
      <dl className="proxyDetailFields">{info.provider_options.map(([key,value]) => <div key={key}><dt>{key}</dt><dd>{value}</dd></div>)}</dl>
    </details>}
    <p className="proxySessionHint">{t("ps.hint")}</p>
  </section>;
}
