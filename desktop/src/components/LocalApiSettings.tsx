// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type LocalApiScope, type LocalApiSettings as Settings, type LocalApiToken } from "../api";
import { useI18n } from "../i18n";
import { useAsk } from "./Ask";

const defaultScopes: LocalApiScope[] = ["status:read", "profiles:read", "proxies:read"];
const permissionGroups = [
  { key: "environment", label: "api.scopeGroup.environment", prefixes: ["status:", "personas:", "profiles:", "profile-groups:"] },
  { key: "sites", label: "api.scopeGroup.sites", prefixes: ["cookies:", "sites:", "credentials:"] },
  { key: "proxies", label: "api.scopeGroup.proxies", prefixes: ["proxies:"] },
  { key: "operations", label: "api.scopeGroup.operations", prefixes: ["devices:", "tasks:", "health:"] },
];
const scopes: { key: LocalApiScope; label: string }[] = [
  { key: "cookies:read", label: "api.scope.cookiesRead" },
  { key: "cookies:export", label: "api.scope.cookiesExport" },
  { key: "cookies:write", label: "api.scope.cookiesWrite" },
  { key: "sites:read", label: "api.scope.sitesRead" },
  { key: "sites:clear", label: "api.scope.sitesClear" },
  { key: "profile-groups:read", label: "api.scope.groupsRead" },
  { key: "profile-groups:write", label: "api.scope.groupsWrite" },
  { key: "profiles:focus", label: "api.scope.profilesFocus" },
  { key: "devices:read", label: "api.scope.devicesRead" },
  { key: "devices:start", label: "api.scope.devicesStart" },
  { key: "devices:stop", label: "api.scope.devicesStop" },
  { key: "tasks:read", label: "api.scope.tasksRead" },
  { key: "tasks:cancel", label: "api.scope.tasksCancel" },
  { key: "health:read", label: "api.scope.healthRead" },
  { key: "status:read", label: "api.scope.status" },
  { key: "personas:read", label: "api.scope.personas" },
  { key: "profiles:read", label: "api.scope.profilesRead" },
  { key: "profiles:write", label: "api.scope.profilesWrite" },
  { key: "credentials:write", label: "api.scope.credentialsWrite" },
  { key: "profiles:automation", label: "api.scope.profilesAutomation" },
  { key: "profiles:reset", label: "api.scope.profilesReset" },
  { key: "profiles:start", label: "api.scope.profilesStart" },
  { key: "profiles:stop", label: "api.scope.profilesStop" },
  { key: "proxies:read", label: "api.scope.proxiesRead" },
  { key: "proxies:write", label: "api.scope.proxiesWrite" },
  { key: "proxies:import", label: "api.scope.proxiesImport" },
  { key: "proxies:check", label: "api.scope.proxiesCheck" },
  { key: "proxies:rotate", label: "api.scope.proxiesRotate" },
  { key: "proxies:credentials:read", label: "api.scope.proxyCredentialsRead" },
];

const dateLabel = (seconds: number) => new Date(seconds * 1000).toLocaleDateString();

export function LocalApiSettings({ onBusy, onDirty }: {
  onBusy: (busy: boolean) => void; onDirty: (dirty: boolean) => void;
}) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const [settings, setSettings] = useState<Settings | null>(null);
  const [tokens, setTokens] = useState<LocalApiToken[]>([]);
  const [enabled, setEnabled] = useState(false);
  const [port, setPort] = useState(35000);
  const [compatibilityEnabled, setCompatibilityEnabled] = useState(false);
  const [compatibilityPort, setCompatibilityPort] = useState(50325);
  const [connectionToken, setConnectionToken] = useState("");
  const [connectionKind, setConnectionKind] = useState("native");
  const [connectionResult, setConnectionResult] = useState<{ message: string; ok: boolean } | null>(null);
  const [name, setName] = useState("");
  const [selectedScopes, setSelectedScopes] = useState<LocalApiScope[]>(defaultScopes);
  const [expiry, setExpiry] = useState("90");
  const [secret, setSecret] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const secretPanel = useRef<HTMLElement | null>(null);

  useLayoutEffect(() => {
    onBusy(loading || busy);
    return () => onBusy(false);
  }, [loading, busy, onBusy]);

  const dirty = !!settings && (enabled !== settings.enabled || port !== settings.port || compatibilityEnabled !== settings.compatibility_enabled || compatibilityPort !== settings.compatibility_port)
    || !!name.trim() || (!!secret && !copied);
  useLayoutEffect(() => { onDirty(dirty); return () => onDirty(false); }, [dirty, onDirty]);
  useEffect(() => { if (secret) secretPanel.current?.focus(); }, [secret]);

  const reload = async (initial = false, replaceDraft = false): Promise<Settings | null> => {
    if (initial) setLoading(true);
    setError(null);
    try {
      const [nextSettings, nextTokens] = await Promise.all([
        api.localApiSettings(), api.localApiTokens(),
      ]);
      setSettings(nextSettings);
      if (initial || replaceDraft) {
        setEnabled(nextSettings.enabled);
        setPort(nextSettings.port);
        setCompatibilityEnabled(nextSettings.compatibility_enabled);
        setCompatibilityPort(nextSettings.compatibility_port);
      }
      setTokens(nextTokens);
      return nextSettings;
    } catch (problem) {
      setError(say(problem));
      return null;
    } finally {
      if (initial) setLoading(false);
    }
  };

  useEffect(() => { void reload(true); }, []);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    onBusy(true);
    setError(null);
    setNotice(null);
    try { await action(); }
    catch (problem) { setError(say(problem)); }
    finally { setBusy(false); onBusy(false); }
  };

  const saveSettings = () => run(async () => {
    await api.saveLocalApiSettings(enabled, port, compatibilityEnabled, compatibilityPort);
    setConnectionResult(null);
    const expected = enabled ? "listening" : "disabled";
    let current: Settings | null = null;
    for (let attempt = 0; attempt < 10; attempt++) {
      await new Promise(resolve => setTimeout(resolve, 100));
      current = await reload(false, true);
      if (current && [expected, "error"].includes(current.listener.state)
        && [compatibilityEnabled ? "listening" : "disabled", "error"].includes(current.compatibility_listener.state)) break;
    }
    if (current?.listener.state === "error" || current?.compatibility_listener.state === "error") setError(t("api.listener.error"));
    else if (current?.listener.state === expected && current.compatibility_listener.state === (compatibilityEnabled ? "listening" : "disabled")) setNotice(t("api.saved"));
    else setNotice(t("api.starting"));
  });

  const testConnection = () => run(async () => {
    setConnectionResult(null);
    try {
      const result = await api.testLocalApiConnection(connectionToken.trim(), connectionKind === "compatibility");
      setConnectionResult({ ok: result.connected, message: result.connected ? t("api.connection.ok", { ms: result.elapsed_ms })
        : t(result.status === 401 ? "api.connection.auth" : result.status === 403 ? "api.connection.scope" : "api.connection.failed") });
    } finally { setConnectionToken(""); }
  });

  const createToken = () => run(async () => {
    if (!name.trim()) { setError(t("api.token.nameRequired")); return; }
    if (!selectedScopes.length) { setError(t("api.token.scopeRequired")); return; }
    const result = await api.createLocalApiToken(
      name.trim(), selectedScopes,
      expiry === "never" ? null : Number(expiry), expiry === "never",
    );
    setSecret(result.token);
    setCopied(false);
    setName("");
    setSelectedScopes(defaultScopes);
    await reload();
  });

  const revokeToken = (token: LocalApiToken) => run(async () => {
    const confirmed = await ask({
      title: t("api.token.revokeConfirm"), confirmLabel: t("api.token.revoke"), danger: true,
    });
    if (confirmed === null) return;
    await api.revokeLocalApiToken(token.id);
    await reload();
  });

  const rotateLegacy = () => run(async () => {
    const confirmed = await ask({
      title: t("api.legacy.rotateConfirm"), confirmLabel: t("api.legacy.rotate"), danger: true,
    });
    if (confirmed === null) return;
    const result = await api.rotateLegacyApiToken();
    setSecret(result.token);
    setCopied(false);
    await reload();
  });

  const revokeLegacy = () => run(async () => {
    const confirmed = await ask({
      title: t("api.legacy.revokeConfirm"), confirmLabel: t("api.legacy.revoke"), danger: true,
    });
    if (confirmed === null) return;
    await api.revokeLegacyApiToken();
    await reload();
  });

  const copySecret = async () => {
    if (!secret) return;
    try {
      await navigator.clipboard.writeText(secret);
      setCopied(true);
      setError(null);
    } catch {
      setError(t("api.oneTime.copyFailed"));
    }
  };

  if (loading) return <div className="localApiSettings" role="status">{t("api.loading")}</div>;
  if (!settings) return <div className="localApiSettings">
    {error && <p className="error" role="alert">{error}</p>}
    <button className="ghost" disabled={busy} onClick={() => void reload(true)}>{t("api.retry")}</button>
  </div>;

  const portValid = Number.isInteger(port) && port >= 1024 && port <= 65535;
  const compatibilityPortValid = Number.isInteger(compatibilityPort) && compatibilityPort >= 1024 && compatibilityPort <= 65535;
  const portsConflict = enabled && compatibilityEnabled && port === compatibilityPort;
  const listenerDirty = enabled !== settings.enabled || port !== settings.port || compatibilityEnabled !== settings.compatibility_enabled || compatibilityPort !== settings.compatibility_port;
  const now = Math.floor(Date.now() / 1000);
  const statusLabel = settings.listener.state === "listening"
    ? t("api.listener.listening", { port: settings.port })
    : settings.listener.state === "error" ? t("api.listener.error") : t("api.listener.disabled");

  return <div className="localApiSettings" aria-busy={busy}>
    {dialog}
    <div className="localApiHeading">
      <div><h2>{t("api.title")}</h2><p>{t("api.description")}</p></div>
      <span className={`networkBadge ${settings.listener.state === "listening" ? "ok" : ""}`} role="status">{statusLabel}</span>
    </div>

    {secret && <section ref={secretPanel} tabIndex={-1} className="localApiSecret" aria-labelledby="local-api-secret-title">
      <h3 id="local-api-secret-title">{t("api.oneTime.title")}</h3>
      <code tabIndex={0}>{secret}</code>
      <div className="localApiActions">
        <button className="primary" onClick={() => void copySecret()}>{t(copied ? "api.oneTime.copied" : "api.oneTime.copy")}</button>
        <button className="ghost" onClick={async () => {
          if (!copied && await ask({ title: t("api.oneTime.discardConfirm"), confirmLabel: t("api.oneTime.close"), danger: true }) === null) return;
          setSecret(null);
        }}>{t("api.oneTime.close")}</button>
      </div>
    </section>}

    <section className="settingsGroup localApiGroup" aria-labelledby="local-api-listener-title">
      <h2 id="local-api-listener-title">{t("api.listener.title")}</h2>
      <div className="localApiListener">
        <label className="row"><input type="checkbox" checked={enabled} disabled={busy}
          onChange={event => setEnabled(event.target.checked)} /><span>{t("api.enabled")}</span></label>
        <label className="localApiPort"><span>{t("api.port")}</span>
          <input type="number" min={1024} max={65535} step={1} value={port} disabled={busy}
            onChange={event => setPort(Number(event.target.value))} />
        </label>
        <p className="localApiBase">{t("api.baseUrl", { port })}</p>
      </div>
      <div className="localApiListener localApiCompatibility">
        <label className="row"><input type="checkbox" checked={compatibilityEnabled} disabled={busy}
          onChange={event => setCompatibilityEnabled(event.target.checked)} /><span>{t("api.compatibility.enabled")}</span></label>
        <label className="localApiPort"><span>{t("api.compatibility.port")}</span>
          <input type="number" min={1024} max={65535} step={1} value={compatibilityPort} aria-label={t("api.compatibility.port")} disabled={busy}
            onChange={event => setCompatibilityPort(Number(event.target.value))} />
        </label>
        <p className="localApiBase">{t("api.compatibility.baseUrl", { port: compatibilityPort })}</p>
        <p className="localApiBase" role="status">{t(settings.compatibility_listener.state === "listening" ? "api.listener.listening" : settings.compatibility_listener.state === "error" ? "api.listener.error" : "api.listener.disabled", { port: settings.compatibility_port })}</p>
      </div>
      <p>{t("api.compatibility.description")}</p>
      {portsConflict && <p className="error" role="alert">{t("api.compatibility.conflict")}</p>}
      {settings.listener.state === "error" && <p className="error" role="alert">{t("api.listener.error")}</p>}
      <div className="localApiActions">
        <button className="primary" disabled={busy || !portValid || !compatibilityPortValid || portsConflict} onClick={() => void saveSettings()}>{t("api.saveSettings")}</button>
        <button className="ghost" disabled={busy} onClick={() => void reload()}>{t("api.refresh")}</button>
      </div>
    </section>

    <section className="settingsGroup localApiGroup" aria-labelledby="local-api-connection-title">
      <h2 id="local-api-connection-title">{t("api.connection.title")}</h2>
      <p>{t("api.connection.description")}</p>
      <div className="localApiTokenForm">
        <label className="localApiName"><span>{t("api.connection.token")}</span>
          <input type="password" aria-label={t("api.connection.token")} autoComplete="off" maxLength={256} value={connectionToken} disabled={busy}
            onChange={event => { setConnectionToken(event.target.value); setConnectionResult(null); }} />
        </label>
        <label className="localApiExpiry"><span>{t("api.connection.kind")}</span>
          <select value={connectionKind} aria-label={t("api.connection.kind")} disabled={busy} onChange={event => { setConnectionKind(event.target.value); setConnectionResult(null); }}>
            <option value="native">{t("api.connection.native")}</option>
            <option value="compatibility">{t("api.connection.compatibility")}</option>
          </select>
        </label>
      </div>
      {listenerDirty && <p className="hint">{t("api.connection.saveFirst")}</p>}
      <button className="ghost" disabled={busy || listenerDirty || !connectionToken.trim()
        || (connectionKind === "compatibility" ? settings.compatibility_listener.state : settings.listener.state) !== "listening"}
        onClick={() => void testConnection()}>{t("api.connection.test")}</button>
      {connectionResult && <p className={connectionResult.ok ? "localApiNotice" : "error"}
        role={connectionResult.ok ? "status" : "alert"}>{connectionResult.message}</p>}
    </section>

    <section className="settingsGroup localApiGroup" aria-labelledby="local-api-token-title">
      <h2 id="local-api-token-title">{t("api.tokens.title")}</h2>
      <p>{t("api.tokens.description")}</p>
      <p>{t("api.token.usageHint")}</p>
      <div className="localApiTokenForm">
        <label className="localApiName"><span>{t("api.token.name")}</span>
          <input aria-label={t("api.token.name")} value={name} maxLength={80} disabled={busy} placeholder={t("api.token.namePlaceholder")}
            onChange={event => setName(event.target.value)} />
        </label>
        <label className="localApiExpiry"><span>{t("api.token.expiry")}</span>
          <select value={expiry} disabled={busy} onChange={event => setExpiry(event.target.value)}>
            {[["7", "api.expiry.7"], ["30", "api.expiry.30"], ["90", "api.expiry.90"], ["365", "api.expiry.365"], ["never", "api.expiry.never"]].map(([value, label]) =>
              <option key={value} value={value}>{t(label as never)}</option>)}
          </select>
        </label>
      </div>
      <fieldset className="localApiPermissionGroups" disabled={busy}>
        <legend>{t("api.tokens.permissions")}</legend>
        <p className="hint">{t("api.scopes.selected", { n: selectedScopes.length })}</p>
        {permissionGroups.map(group => <fieldset key={group.key} className="localApiScopes">
          <legend>{t(group.label as never)}</legend>
          {scopes.filter(scope => group.prefixes.some(prefix => scope.key.startsWith(prefix))).map(({ key, label }) => <label key={key} className="row">
            <input type="checkbox" checked={selectedScopes.includes(key)} aria-label={t(label as never)}
              onChange={event => setSelectedScopes(current => event.target.checked
                ? [...current, key] : current.filter(scope => scope !== key))} />
            <span>{t(label as never)}</span>
          </label>)}
        </fieldset>)}
      </fieldset>
      <button className="primary" disabled={busy || !!secret || !name.trim() || !selectedScopes.length} onClick={() => void createToken()}>{t("api.token.create")}</button>
      {tokens.length === 0 ? <p className="localApiEmpty">{t("api.tokens.empty")}</p> : <div className="localApiTokenList">
        {tokens.map(token => {
          const tokenState = token.revoked_at ? "revoked" : token.expires_at !== null && token.expires_at <= now ? "expired" : "active";
          const statusKey = tokenState === "active" ? "api.token.active" : tokenState === "expired" ? "api.token.expired" : "api.token.revoked";
          return <div className="localApiTokenRow" key={token.id}>
            <div className="localApiTokenInfo">
              <strong>{token.name}</strong>
              <span className={`networkBadge ${tokenState === "active" ? "ok" : ""}`}>{t(statusKey)}</span>
              <small>{token.scopes.map(scope => t((scopes.find(item => item.key === scope)?.label ?? "api.scope.status") as never)).join(" · ")}</small>
              <small>{t("api.token.created", { date: dateLabel(token.created_at) })} · {token.expires_at === null
                ? t("api.token.neverExpires") : t("api.token.expires", { date: dateLabel(token.expires_at) })}</small>
              <small>{token.last_used_at == null ? t("api.token.unused")
                : t("api.token.lastUsed", { date: new Date(token.last_used_at * 1000).toLocaleString() })}</small>
            </div>
            <button className="ghost" disabled={busy || tokenState === "revoked"} onClick={() => void revokeToken(token)}>{t("api.token.revoke")}</button>
          </div>;
        })}
      </div>}
    </section>

    <section className="settingsGroup localApiGroup" aria-labelledby="local-api-legacy-title">
      <h2 id="local-api-legacy-title">{t("api.legacy.title")}</h2>
      {settings.legacy_token_active ? <>
        <p className="warnText">{t("api.legacy.warning")}</p>
        <div className="localApiLegacyState"><span className="networkBadge">{t("api.legacy.active")}</span>
          <div className="localApiActions">
            <button className="ghost" disabled={busy || !!secret} onClick={() => void rotateLegacy()}>{t("api.legacy.rotate")}</button>
            <button className="danger" disabled={busy} onClick={() => void revokeLegacy()}>{t("api.legacy.revoke")}</button>
          </div>
        </div>
      </> : <p>{t("api.legacy.inactive")}</p>}
    </section>

    {error && <p className="error" role="alert">{error}</p>}
    {notice && <p className="localApiNotice" role="status">{notice}</p>}
  </div>;
}
