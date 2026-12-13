// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api } from "../api";
import { useI18n } from "../i18n";

type Target = { id: string; name: string };
type Tab = { id: string; title: string; url: string };
type Fields = { tab_id: string; run_id: string; snapshot_id: string; fields: { element: number; label: string }[] };
type Grant = { grant_id: string; file_name: string; size: number; expires_at_ms: number; state: string };
type ConsoleGrant = { grant_id: string; tab_id: string; expires_at_ms: number; state: string };
type HarFields = { request_headers: boolean; response_headers: boolean; request_body: boolean; response_body: boolean };
type HarGrant = { grant_id: string; tab_id: string; expires_at_ms: number; state: string; fields: HarFields; sample_ms: number };

/** File choice stays in the native command, never a path typed by an assistant. */
export function AssistantsUploads() {
  const { t, say } = useI18n();
  const [profiles, setProfiles] = useState<Target[]>([]);
  const [profile, setProfile] = useState("");
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [tab, setTab] = useState("");
  const [fields, setFields] = useState<Fields | null>(null);
  const [field, setField] = useState("");
  const [grants, setGrants] = useState<Grant[]>([]);
  const [consoleGrants, setConsoleGrants] = useState<ConsoleGrant[]>([]);
  const [harGrants, setHarGrants] = useState<HarGrant[]>([]);
  const [harFields, setHarFields] = useState<HarFields>({ request_headers:false, response_headers:false, request_body:false, response_body:false });
  const [harDuration, setHarDuration] = useState(2000);
  const [harConfirmed, setHarConfirmed] = useState(false);
  const [consoleConfirmed, setConsoleConfirmed] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(Date.now());
  const revision = useRef(0);
  const run = async (action: () => Promise<void>) => {
    setBusy(true); setError(null); setCopied(false);
    try { await action(); } catch (e) { setError(say(e)); } finally { setBusy(false); }
  };
  const refreshProfiles = async () => {
    const result = await api.assistantsUpload<{ profiles: Target[] }>({ action: "profiles" });
    setProfiles(result.profiles);
  };
  useEffect(() => {
    let active = true;
    api.assistantsUpload<{ profiles: Target[] }>({ action: "profiles" }).then(v => { if (active) setProfiles(v.profiles); }, e => { if (active) setError(say(e)); });
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => { active = false; revision.current++; clearInterval(timer); };
  }, []);
  const chooseProfile = (id: string) => {
    const current = ++revision.current;
    setProfile(id); setTabs([]); setTab(""); setFields(null); setGrants([]); setConsoleGrants([]); setHarGrants([]); setField(""); setConfirmed(false); setConsoleConfirmed(false); setHarFields({ request_headers:false, response_headers:false, request_body:false, response_body:false }); setHarConfirmed(false);
    if (id) void run(async () => {
      const value = await api.assistantsUpload<{ tabs: Tab[] }>({ action: "tabs", id });
      if (revision.current === current) setTabs(value.tabs);
    });
  };
  const chooseTab = (id: string) => {
    const current = ++revision.current;
    setTab(id); setFields(null); setField(""); setGrants([]); setConsoleGrants([]); setHarGrants([]); setConfirmed(false); setConsoleConfirmed(false); setHarFields({ request_headers:false, response_headers:false, request_body:false, response_body:false }); setHarConfirmed(false);
    if (id) void run(async () => {
      const list = await api.assistantsUpload<{ run_id: string; tabs: Tab[] }>({ action: "tabs", id: profile });
      if (!list.tabs.some(v => v.id === id)) throw new Error(t("ai.uploadChanged"));
      const value = await api.assistantsUpload<Fields>({ action: "fields", id: profile, tab_id: id, expected_run_id: list.run_id });
      if (revision.current !== current) return;
      setFields(value);
      const state = await api.assistantsUpload<{ grants: Grant[] }>({ action: "list", id: profile, tab_id: id, expected_run_id: value.run_id });
      if (revision.current === current) setGrants(state.grants);
      const consoleState = await api.assistantsConsole<{ grants: ConsoleGrant[] }>({ action: "list", id: profile, tab_id: id, expected_run_id: value.run_id });
      if (revision.current === current) setConsoleGrants(consoleState.grants);
      const harState = await api.assistantsHar<{ grants: HarGrant[] }>({ action: "list", id: profile, tab_id: id, expected_run_id: value.run_id });
      if (revision.current === current) setHarGrants(harState.grants);
    });
  };
  const context = () => ({ id: profile, tab_id: tab, expected_run_id: fields!.run_id });
  const refreshGrants = async () => {
    const state = await api.assistantsUpload<{ grants: Grant[] }>({ action: "list", ...context() });
    setGrants(state.grants);
  };
  const grant = () => void run(async () => {
    setConfirmed(false);
    const result = await api.assistantsUpload<Grant & { cancelled?: boolean }>({ action: "grant", ...context(), snapshot_id: fields!.snapshot_id, element: Number(field), confirmed: true });
    if (!result.cancelled) await refreshGrants();
  });
  const selected = tabs.find(v => v.id === tab);
  const refreshConsoleGrants = async () => {
    const state = await api.assistantsConsole<{ grants: ConsoleGrant[] }>({ action: "list", ...context() });
    setConsoleGrants(state.grants);
  };
  const grantConsole = () => void run(async () => {
    setConsoleConfirmed(false);
    await api.assistantsConsole({ action: "grant", ...context(), confirmed: true });
    await refreshConsoleGrants();
  });
  const refreshHarGrants = async () => {
    const state = await api.assistantsHar<{ grants: HarGrant[] }>({ action: "list", ...context() });
    setHarGrants(state.grants);
  };
  const grantHar = () => void run(async () => {
    setHarConfirmed(false);
    await api.assistantsHar({ action:"grant", ...context(), fields:harFields, sample_ms:harDuration, confirmed:true });
    setHarFields({ request_headers:false, response_headers:false, request_body:false, response_body:false });
    await refreshHarGrants();
  });
  return <section className="settingsGroup assistantUploads" aria-label={t("ai.uploadTitle")}>
    <h2>{t("ai.uploadTitle")}</h2>
    <p className="hint">{t("ai.uploadHint")}</p>
    {error && <p className="notice warnBar" role="alert">{error}</p>}
    <div className="row" style={{ flexWrap: "wrap", alignItems: "end", gap: "var(--s-3)" }}>
      <label className="uploadSelect" style={{ minWidth: 200, flex: 1 }}>{t("ai.uploadProfile")}
        <select aria-label={t("ai.uploadProfile")} value={profile} disabled={busy} onChange={e => chooseProfile(e.target.value)} style={{ width: "100%" }}>
          <option value="">{t("ai.uploadChoose")}</option>{profiles.map(p => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </label>
      <button className="ghost" disabled={busy} onClick={() => void run(refreshProfiles)}>{t("ai.uploadRefresh")}</button>
    </div>
    {profiles.length === 0 && <p className="hint">{t("ai.uploadNoProfiles")}</p>}
    {profile && <label className="uploadSelect" style={{ display: "block", marginTop: "var(--s-3)" }}>{t("ai.uploadTab")}
      <select aria-label={t("ai.uploadTab")} value={tab} disabled={busy} onChange={e => chooseTab(e.target.value)} style={{ width: "100%" }}>
        <option value="">{t("ai.uploadChoose")}</option>{tabs.map(p => <option key={p.id} value={p.id}>{p.title && p.title !== p.url ? `${p.title} · ${p.url}` : p.url}</option>)}
      </select>
    </label>}
    {fields && <>
      <p className="hint" style={{ overflowWrap: "anywhere" }}>{selected?.url}</p>
      <div className="row" style={{ flexWrap: "wrap", alignItems: "end", gap: "var(--s-3)" }}>
        <label className="uploadSelect" style={{ minWidth: 200, flex: 1 }}>{t("ai.uploadField")}
          <select aria-label={t("ai.uploadField")} value={field} disabled={busy} onChange={e => { setField(e.target.value); setConfirmed(false); }} style={{ width: "100%" }}>
            <option value="">{t("ai.uploadChoose")}</option>{fields.fields.map((f, index) => <option key={f.element} value={String(f.element)}>{f.label || t("ai.uploadUnnamed")} ({index + 1})</option>)}
          </select>
        </label>
        <button className="ghost" disabled={busy} onClick={() => chooseTab(tab)}>{t("ai.uploadReadAgain")}</button>
      </div>
      {fields.fields.length === 0 && <p className="hint">{t("ai.uploadNoFields")}</p>}
      {field !== "" && <>
        <p className="notice warnBar">{t("ai.uploadWarning")}</p>
        <label className="uploadConsent"><input type="checkbox" checked={confirmed} disabled={busy} onChange={e => setConfirmed(e.target.checked)} /><span>{t("ai.uploadConfirm")}</span></label>
        <button className="primary" disabled={busy || !confirmed} onClick={grant}>{busy ? t("ai.uploadWorking") : t("ai.uploadGrant")}</button>
      </>}
      <div className="row" style={{ justifyContent: "space-between", marginTop: "var(--s-4)" }}>
        <h3>{t("ai.uploadGrants")}</h3><button className="ghost" disabled={busy} onClick={() => void run(refreshGrants)}>{t("ai.uploadRefresh")}</button>
      </div>
      {grants.length === 0 && <p className="hint">{t("ai.uploadEmpty")}</p>}
      {grants.map(g => {
        const state = g.state === "pending" && g.expires_at_ms <= now ? "expired" : g.state;
        const ready = state === "pending";
        const label = ready ? t("ai.uploadPending") : state === "expired" ? t("ai.uploadExpired") : state === "revoked" ? t("ai.uploadRevoked") : state === "selected" ? t("ai.uploadSelected") : t("ai.uploadUnknown");
        return <div className="uploadReceipt" key={g.grant_id}>
          <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap" }}><strong>{g.file_name}</strong><span className="muted small">{(g.size / 1024).toFixed(1)} KB</span></div><p className="hint">{label}{ready && ` · ${Math.max(0, Math.ceil((g.expires_at_ms - now) / 1000))}s`}</p>
          {ready && <><code className="mono">{g.grant_id}</code><div className="row" style={{ marginTop: "var(--s-2)" }}>
            <button className="ghost" disabled={busy} onClick={() => void run(async () => { await navigator.clipboard.writeText(g.grant_id); setCopied(true); })}>{t("ai.uploadCopy")}</button>
            <button className="ghost" disabled={busy} onClick={() => void run(async () => { await api.assistantsUpload({ action: "revoke", ...context(), grant_id: g.grant_id }); await refreshGrants(); })}>{t("ai.uploadRevoke")}</button>
          </div></>}
        </div>;
      })}
      {copied && <p role="status">{t("ai.uploadCopied")}</p>}
    </>}
      <section className="settingsGroup" aria-label={t("ai.consoleTitle")}>
        <h3>{t("ai.consoleTitle")}</h3>
        <p className="hint">{t("ai.consoleHint")}</p>
        <p className="notice warnBar">{t("ai.consoleWarning")}</p>
        <label className="uploadConsent"><input type="checkbox" checked={consoleConfirmed} disabled={busy} onChange={e => setConsoleConfirmed(e.target.checked)} /><span>{t("ai.consoleConfirm")}</span></label>
        <button className="primary" disabled={busy || !consoleConfirmed || !fields || !tab} onClick={grantConsole}>{t("ai.consoleGrant")}</button>
        <div className="row" style={{ justifyContent: "space-between", marginTop: "var(--s-3)" }}>
          <strong>{t("ai.consoleGrants")}</strong><button className="ghost" disabled={busy || !fields || !tab} onClick={() => void run(refreshConsoleGrants)}>{t("ai.uploadRefresh")}</button>
        </div>
        {consoleGrants.length === 0 && <p className="hint">{t("ai.consoleEmpty")}</p>}
        {consoleGrants.map(g => {
          const expired = g.expires_at_ms <= now || g.state === "expired";
          const pending = !expired && g.state === "pending";
          return <div className="uploadReceipt" key={g.grant_id}>
            <code className="mono">{g.grant_id}</code>
            <p className="hint">{expired ? t("ai.consoleExpired") : pending ? t("ai.consolePending", { seconds: Math.max(0, Math.ceil((g.expires_at_ms - now) / 1000)) }) : t("ai.consoleSpent")}</p>
            {pending && <div className="row">
              <button className="ghost" disabled={busy} onClick={() => void run(async () => { await navigator.clipboard.writeText(g.grant_id); setCopied(true); })}>{t("ai.uploadCopy")}</button>
              <button className="ghost" disabled={busy} onClick={() => void run(async () => { await api.assistantsConsole({ action: "revoke", ...context(), grant_id: g.grant_id }); await refreshConsoleGrants(); })}>{t("ai.uploadRevoke")}</button>
            </div>}
          </div>;
        })}
      </section>
      <section className="settingsGroup" aria-label={t("ai.harTitle")}>
        <h3>{t("ai.harTitle")}</h3>
        <p className="hint">{t("ai.harHint")}</p>
        <p className="notice warnBar">{t("ai.harWarning")}</p>
        <div className="row" style={{ flexWrap:"wrap", gap:"var(--s-3)" }}>
          {(["request_headers","response_headers","request_body","response_body"] as const).map(key => <label className="uploadConsent" key={key}>
            <input type="checkbox" checked={harFields[key]} disabled={busy} onChange={e => { setHarFields(v => ({ ...v, [key]: e.target.checked })); setHarConfirmed(false); }} />
            <span>{t(`ai.har${key.split("_").map(part => part[0].toUpperCase()+part.slice(1)).join("")}` as never)}</span>
          </label>)}
        </div>
        <label className="uploadSelect" style={{ display:"block", marginTop:"var(--s-2)", maxWidth:240 }}>{t("ai.harDuration")}
          <select value={harDuration} disabled={busy} onChange={e => { setHarDuration(Number(e.target.value)); setHarConfirmed(false); }} style={{ width:"100%" }}>
            {[500,1000,2000,3000,5000].map(ms => <option key={ms} value={ms}>{ms} ms</option>)}
          </select>
        </label>
        <label className="uploadConsent"><input type="checkbox" checked={harConfirmed} disabled={busy} onChange={e => setHarConfirmed(e.target.checked)} /><span>{t("ai.harConfirm")}</span></label>
        <button className="primary" disabled={busy || !harConfirmed || !fields || !tab || !Object.values(harFields).some(Boolean)} onClick={grantHar}>{busy ? t("ai.harWorking") : t("ai.harGrant")}</button>
        <div className="row" style={{ justifyContent:"space-between", marginTop:"var(--s-3)" }}><strong>{t("ai.harGrants")}</strong><button className="ghost" disabled={busy || !fields || !tab} onClick={() => void run(refreshHarGrants)}>{t("ai.uploadRefresh")}</button></div>
        {harGrants.length === 0 && <p className="hint">{t("ai.harEmpty")}</p>}
        {harGrants.map(g => { const expired=g.expires_at_ms<=now || g.state==="expired"; const pending=!expired && g.state==="pending"; return <div className="uploadReceipt" key={g.grant_id}>
          <code className="mono">{g.grant_id}</code><p className="hint">{expired?t("ai.harExpired"):pending?t("ai.harPending"):g.state==="revoked"?t("ai.harRevoked"):t("ai.harSpent")}</p>
          <p className="muted small">{Object.entries(g.fields).filter(([,enabled])=>enabled).map(([name])=>name).join(", ")} · {g.sample_ms} ms</p>
          {pending && <div className="row"><button className="ghost" disabled={busy} onClick={() => void run(async () => { await navigator.clipboard.writeText(g.grant_id); setCopied(true); })}>{t("ai.harCopy")}</button><button className="ghost" disabled={busy} onClick={() => void run(async () => { await api.assistantsHar({ action:"revoke", ...context(), grant_id:g.grant_id }); await refreshHarGrants(); })}>{t("ai.uploadRevoke")}</button></div>}
        </div>; })}
      </section>
  </section>;
}
