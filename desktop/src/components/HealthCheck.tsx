// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api, type HealthReport, type HealthSettings, type HealthStatus, type Profile } from "../api";
import { useI18n } from "../i18n";
import { useProxyDialog } from "../proxyDialog";
import { useAsk } from "./Ask";

type Draft = Omit<HealthSettings, "dns_expected" | "ipv6_expected" | "stun_urls"> & {
  dns_expected: string; ipv6_expected: string; stun_urls: string;
};
const draftOf = (value: HealthSettings): Draft => ({ ...value, dns_expected: value.dns_expected.join(", "), ipv6_expected: value.ipv6_expected.join(", "), stun_urls: value.stun_urls.join("\n") });
const parseDraft = (draft: Draft): HealthSettings => ({ ...draft,
  dns_url: draft.dns_url.trim(), ipv6_url: draft.ipv6_url.trim(),
  dns_expected: draft.dns_expected.split(/[,\n]/).map(s => s.trim()).filter(Boolean),
  ipv6_expected: draft.ipv6_expected.split(/[,\n]/).map(s => s.trim()).filter(Boolean),
  stun_urls: draft.stun_urls.split(/\n/).map(s => s.trim()).filter(Boolean),
});
type Tab = "result" | "history" | "settings";
const tabs: Tab[] = ["result", "history", "settings"];

export function HealthCheck({ profile, onClose, onStarted }: {
  profile: Profile; onClose: () => void; onStarted: () => Promise<void>;
}) {
  const { t, say } = useI18n();
  const formatter = useRef(say); formatter.current = say;
  const [tab, setTab] = useState<Tab>("result");
  const [status, setStatus] = useState<HealthStatus | null>(null);
  const [history, setHistory] = useState<HealthReport[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [savedDraft, setSavedDraft] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [acknowledged, setAcknowledged] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const { ask, dialog } = useAsk();
  const alive = useRef(true);
  const settingsGeneration = useRef(0);
  const dirty = !!draft && JSON.stringify(draft) !== savedDraft;
  const close = async () => {
    if (busy) return;
    if (dirty && await ask({ title: t("hc.unsaved"), confirmLabel: t("ux.draftDiscard"), danger: true }) === null) return;
    onClose();
  };
  const modal = useProxyDialog(() => { void close(); });
  const call = <T,>(action: string, value?: HealthSettings, runId?: string) => api.health<T>(action, profile.id, profile.origin, value, runId);
  const load = async (includeSettings = false) => {
    const generation = settingsGeneration.current;
    try {
      const [next, reports, settings] = await Promise.all([
        call<HealthStatus>("status"), call<HealthReport[]>("history"),
        includeSettings ? call<HealthSettings>("settings.get") : Promise.resolve(null),
      ]);
      if (!alive.current || generation !== settingsGeneration.current) return;
      setStatus(next); setHistory(reports); setProblem(null);
      if (settings) { const edited = draftOf(settings); setDraft(edited); setSavedDraft(JSON.stringify(edited)); }
    } catch (error) { if (alive.current && generation === settingsGeneration.current) setProblem(formatter.current(error)); }
    finally { if (alive.current) setLoading(false); }
  };
  useEffect(() => {
    alive.current = true;
    void load(true);
    return () => { alive.current = false; };
  }, [profile.id, profile.origin]);
  const running = status?.report?.state === "running";
  useEffect(() => {
    if (!running) return;
    let active = true, failures = 0;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      const generation = settingsGeneration.current;
      try {
        const next = await call<HealthStatus>("status");
        if (!active) return;
        failures = 0;
        if (generation === settingsGeneration.current) {
          setStatus(next);
          if (next.report?.state !== "running") { await load(); return; }
        }
      } catch (error) {
        if (!active) return;
        if (generation === settingsGeneration.current && ++failures >= 3) { setProblem(formatter.current(error)); return; }
      }
      if (active) timer = setTimeout(poll, 900);
    };
    timer = setTimeout(poll, 300);
    return () => { active = false; clearTimeout(timer); };
  }, [running, profile.id, profile.origin]);

  const action = async (operation: () => Promise<void>) => {
    setBusy(true); setProblem(null); setNotice(null);
    try { await operation(); } catch (error) { if (alive.current) setProblem(say(error)); }
    finally { if (alive.current) setBusy(false); }
  };
  const report = selected ? history.find(r => r.id === selected) ?? null : status?.report ?? history[0] ?? null;
  const historical = !!report && (report.launch_id !== status?.current_launch_id || report.settings_revision !== status?.settings_revision);
  const counts = { pass: 0, warn: 0, unknown: 0 };
  const standard = new Set(["core", "identity", "contexts", "exit", "location", "dns", "webrtc", "ipv6", "fingerprint"]);
  const checked = (report?.checks ?? []).filter(item => standard.has(item.key));
  for (const item of checked) counts[item.verdict]++;
  counts.unknown += Math.max(0, standard.size - checked.length);
  const date = (stamp: number) => new Date(stamp).toLocaleString();
  const canLaunch = profile.origin === "local" || (profile.permissions.includes("launch") && profile.permissions.includes("export_cookies"));
  return <>{dialog}<div className="scrim" onMouseDown={event => { if (event.target === event.currentTarget) void close(); }}>
    <section ref={modal} className="modal healthDialog" role="dialog" aria-modal="true" aria-labelledby="health-title" aria-busy={loading || busy}>
      <header className="modalHead healthHead"><div><h2 id="health-title">{t("hc.title")}<span>{profile.name}</span></h2><p>{t("hc.intro")}</p></div>
        {report && <span className={`healthBadge ${report.state === "complete" ? report.verdict : "unknown"}`} role="status">{t(`hc.state.${report.state}` as never)}</span>}
      </header>
      <div className="tabs healthTabs" role="tablist" aria-label={t("hc.title")}>
        {tabs.map(key => <button key={key} id={`health-tab-${key}`} role="tab" aria-selected={tab === key} aria-controls={`health-panel-${key}`} tabIndex={tab === key ? 0 : -1}
          onClick={() => setTab(key)} onKeyDown={event => {
            if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
            event.preventDefault();
            const index = event.key === "Home" ? 0 : event.key === "End" ? 2 : (tabs.indexOf(key) + (event.key === "ArrowRight" ? 1 : 2)) % tabs.length;
            setTab(tabs[index]); modal.current?.querySelector<HTMLButtonElement>(`#health-tab-${tabs[index]}`)?.focus();
          }}>{t(`hc.${key}` as never)}{key === "history" && <span className="muted">{history.length}</span>}</button>)}
      </div>
      <div className="healthBody" role="tabpanel" id={`health-panel-${tab}`} aria-labelledby={`health-tab-${tab}`}>
        {loading ? <p className="empty" role="status">{t("hc.loading")}</p> : <>
          {problem && <div className="healthMessage isWarning" role="alert"><p>{problem}</p><button className="ghost" disabled={busy} onClick={() => void load()}>{t("hc.refresh")}</button></div>}
          {notice && <p className="healthNotice" role="status">{notice}</p>}
          {tab === "result" && <>
            {!status?.available && <section className="healthMessage"><p>{t(status?.running ? "hc.restartFirst" : "hc.startFirst")}</p>
              {!status?.running && canLaunch && <><label className="healthCheckLabel"><input type="checkbox" checked={acknowledged} disabled={busy} onChange={e => setAcknowledged(e.target.checked)} /><span>{t("hc.ack")}</span></label>
                <button className="primary" disabled={busy || !acknowledged || !status} onClick={() => void action(async () => {
                  await api.launch(profile.id, false, profile.origin, true); await onStarted(); await load();
                })}>{t("hc.launch")}</button></>}
            </section>}
            {running && <div className="healthMessage" role="status"><p>{t("hc.runningHint")}</p><progress aria-label={t("hc.state.running")} /></div>}
            {report ? <>
              <div className={`healthReportMeta ${historical ? "historical" : ""}`}><span>{t(historical ? "hc.historical" : "hc.current")}</span><time dateTime={new Date(report.started_at).toISOString()}>{date(report.started_at)}</time></div>
              <div className="healthSummary">
                {([["pass", "hc.passed"], ["warn", "hc.attention"], ["unknown", "hc.pending"]] as const).map(([key, label]) => <article key={key} className={`healthSummaryCard ${key}`}><span>{t(label)}</span><strong>{counts[key]}</strong></article>)}
                <article className="healthSummaryCard"><span>{t("hc.duration")}</span><strong>{report.finished_at ? t("hc.seconds", { n: Math.max(0, (report.finished_at - report.started_at) / 1000).toFixed(1) }) : "—"}</strong><small>{report.browser_version || t(`hc.state.${report.state}` as never)}</small></article>
              </div>
              <ol className="healthChecks">{report.checks.map((item, index) => <li key={`${item.key}-${index}`}>
                <div className="healthCheckHead"><h3>{t(`hc.check.${item.key}` as never)}</h3><span className={`healthBadge ${item.verdict}`}>{t(`hc.verdict.${item.verdict}` as never)}</span></div>
                <p>{t(`hc.code.${item.code}` as never)}</p>
                {item.facts.length > 0 && <ul className="healthFacts">{item.facts.map((fact, n) => <li key={n}>{fact}</li>)}</ul>}
                <small>{t(`hc.source.${item.source}` as never)}</small>
              </li>)}</ol>
            </> : <div className="healthEmpty"><h3>{t("hc.empty")}</h3><p>{t("hc.emptyDetail")}</p></div>}
          </>}
          {tab === "history" && <><div className="healthHistoryHead"><p>{t("hc.historyHint")}</p><button className="ghost" disabled={busy || running || !history.length} onClick={() => void action(async () => {
            if (await ask({ title: t("hc.clearConfirm"), confirmLabel: t("hc.clear"), danger: true }) === null) return;
            await call("clear"); setSelected(null); await load();
          })}>{t("hc.clear")}</button></div>
            {history.length ? <ol className="healthHistory">{history.map(entry => <li key={entry.id}><button onClick={() => { setSelected(entry.id); setTab("result"); }}>
              <time>{date(entry.started_at)}</time><span>{t(`hc.state.${entry.state}` as never)}</span><span className={`healthBadge ${entry.verdict}`}>{t(`hc.verdict.${entry.verdict}` as never)}</span>
            </button></li>)}</ol> : <p className="healthEmpty">{t("hc.empty")}</p>}
          </>}
          {tab === "settings" && draft && <div className="healthSettings"><p>{t("hc.settingsHint")}</p>
            <div className="healthSettingGrid">{(["dns_url", "dns_expected", "ipv6_url", "ipv6_expected"] as const).map((field, index) => <label key={field}><span>{t((["hc.dnsUrl", "hc.dnsExpected", "hc.ipv6Url", "hc.ipv6Expected"] as const)[index])}</span>
              <input type="text" value={draft[field]} maxLength={2048} disabled={busy} spellCheck={false} autoComplete="off" onChange={e => setDraft({ ...draft, [field]: e.target.value })} /></label>)}</div>
            <label><span>{t("hc.stunUrls")}</span><textarea value={draft.stun_urls} maxLength={1024} rows={3} spellCheck={false} disabled={busy} onChange={e => setDraft({ ...draft, stun_urls: e.target.value })} /></label>
            <label className="healthCheckLabel"><input type="checkbox" checked={draft.allow_http} disabled={busy} onChange={e => setDraft({ ...draft, allow_http: e.target.checked })} /><span>{t("hc.allowHttp")}</span></label>
            <details><summary>{t("hc.contract")}</summary><p>{t("hc.contractDetail")}</p></details>
            <button className="primary" disabled={busy || !dirty} onClick={() => void action(async () => {
              const value = await call<HealthSettings>("settings.save", parseDraft(draft));
              settingsGeneration.current++;
              setStatus(current => current ? { ...current, settings_revision: value.revision ?? "" } : current);
              const edited = draftOf(value); setDraft(edited); setSavedDraft(JSON.stringify(edited)); setNotice(t("hc.saved"));
            })}>{t("hc.save")}</button>
          </div>}
        </>}
      </div>
      <footer className="modalFoot healthFoot"><button className="ghost" disabled={busy || !report || report.state === "running"} onClick={() => void action(async () => {
        if (!report) return;
        await navigator.clipboard.writeText([t("hc.title"), profile.name, date(report.started_at), t(historical ? "hc.historical" : "hc.current"),
          ...report.checks.map(c => `${t(`hc.check.${c.key}` as never)} · ${t(`hc.verdict.${c.verdict}` as never)}\n${t(`hc.code.${c.code}` as never)} ${c.facts.join(" · ")}`)].join("\n\n"));
        setNotice(t("hc.copied"));
      })}>{t("hc.copy")}</button><div className="spacer" />
        {running ? <button disabled={busy} onClick={() => void action(async () => { await call("cancel", undefined, status!.report!.id); await load(); })}>{t("hc.cancel")}</button>
          : <button className="primary" disabled={busy || loading || !status?.available} onClick={() => void action(async () => {
            await call("run"); setSelected(null); setTab("result"); await load();
          })}>{t("hc.start")}</button>}
        <button disabled={busy} onClick={() => void close()}>{t("ui.close")}</button>
      </footer>
    </section>
  </div></>;
}
