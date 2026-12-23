// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors
//
// The logins that belong to a profile, and the two-factor codes for them.
//
// Why this exists at all: a shared account with two-factor authentication has a
// seed, and in practice that seed lives in a group chat or in one person's
// phone. The chat is forever and searchable; the phone is a colleague who has
// to be awake. Here it lives with the profile, sealed with the machine key, and
// the code is generated on the operator's own machine when they ask.
//
// What it deliberately does not do is type the code into the page. A browser
// that fills a one-time code by itself does it at a speed no person does, and
// that timing is measurable from the page. It is shown; a person pastes it.

import { useEffect, useRef, useState } from "react";

import { api, type Credential, type Origin, type TotpCode } from "../api";
import { useI18n } from "../i18n";

function blank(profileId: string): Credential {
  return {
    id: "",
    profile_id: profileId,
    label: "",
    site: "",
    username: null,
    password: null,
    totp: null,
    notes: "",
  };
}

type TeamCredential = { id: string; revision: string; site: string };
type FillContext = { id: string; tab_id: string; expected_run_id: string; team_credential?: TeamCredential };
type FillPreview = { grant_id: string; origin: string; field: string; expires_at_ms: number };
type FillTabs = { run_id: string; tabs: { id: string; title: string; url: string }[] };
type FillStatus = "filled" | "unverified" | "result_unknown" | "rejected";
type FillSession = { credential: string; account: string; team_credential?: TeamCredential; targets: FillTabs | null; tab: string;
  preview: FillPreview | null; confirmed: boolean; result: FillStatus | null };

export function Logins({ profileId, origin, canManage, canFill }: { profileId: string; origin: Origin; canManage: boolean; canFill: boolean }) {
  const local = origin === "local";
  const { t, say } = useI18n();
  const [rows, setRows] = useState<Credential[]>([]);
  const [editing, setEditing] = useState<Credential | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [filling, setFilling] = useState<FillSession | null>(null);
  const [fillBusy, setFillBusy] = useState(false);
  const [now, setNow] = useState(Date.now());
  const fillRevision = useRef(0);
  const fillInFlight = useRef(false);
  const fillGrant = useRef<{ context: FillContext; grant: string } | null>(null);
  const returnFocus = useRef<HTMLButtonElement | null>(null);
  const addButton = useRef<HTMLButtonElement | null>(null);
  const readFieldButton = useRef<HTMLButtonElement | null>(null);
  const fillRevocation = useRef<Promise<unknown>>(Promise.resolve());

  useEffect(() => {
    if (!editing && !filling && returnFocus.current?.isConnected) returnFocus.current.focus();
  }, [editing, filling]);

  const revokeFill = () => {
    const grant = fillGrant.current;
    fillGrant.current = null;
    if (grant) fillRevocation.current = fillRevocation.current.then(() =>
      api.credentialFill({ ...grant.context, command: { action: "revoke", grant_id: grant.grant } }, origin)).catch(() => {});
    return fillRevocation.current;
  };
  useEffect(() => {
    setFilling(null);
    return () => { fillRevision.current++; revokeFill(); };
  }, [profileId, origin]);
  useEffect(() => {
    if (!filling?.preview) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 500);
    return () => window.clearInterval(timer);
  }, [filling?.preview]);
  useEffect(() => {
    if (filling?.result && !fillBusy) readFieldButton.current?.focus();
  }, [filling?.result, fillBusy]);

  const openFill = async (c: Credential, button: HTMLButtonElement) => {
    if (!canFill || fillInFlight.current) return;
    let team_credential: TeamCredential | undefined;
    if (!local) {
      if (!c.revision || !c.site) {
        setError(say({ code: "cred.fillChanged" }));
        return;
      }
      team_credential = { id: c.id, revision: c.revision, site: c.site };
    }
    const revision = ++fillRevision.current;
    returnFocus.current = button;
    setEditing(null); setError(null);
    setFilling({ credential: c.id, account: c.label || c.site, team_credential, targets: null, tab: "", preview: null, confirmed: false, result: null });
    setFillBusy(true); fillInFlight.current = true;
    try {
      await revokeFill();
      const targets = await api.credentialFill<FillTabs>({ id: profileId, command: { action: "tabs" } }, origin);
      if (fillRevision.current === revision) setFilling(value => value && ({ ...value, targets, tab: targets.tabs.length === 1 ? targets.tabs[0].id : "" }));
    } catch (e) { if (fillRevision.current === revision) setError(say(e)); }
    finally { fillInFlight.current = false; setFillBusy(false); }
  };
  const closeFill = () => { fillRevision.current++; revokeFill(); setFilling(null); setFillBusy(false); };
  const prepareFill = async () => {
    if (!filling?.targets || !filling.tab || fillInFlight.current) return;
    const revision = fillRevision.current;
    const context: FillContext = {
      id: profileId,
      tab_id: filling.tab,
      expected_run_id: filling.targets.run_id,
      ...(filling.team_credential ? { team_credential: filling.team_credential } : {}),
    };
    setFillBusy(true); fillInFlight.current = true; setError(null);
    setFilling(value => value && ({ ...value, preview: null, confirmed: false, result: null }));
    try {
      await revokeFill();
      const preview = await api.credentialFill<FillPreview>({ ...context, command: { action: "prepare", credential_id: filling.credential } }, origin);
      if (fillRevision.current !== revision) {
        void api.credentialFill({ ...context, command: { action: "revoke", grant_id: preview.grant_id } }, origin).catch(() => {});
      } else {
        fillGrant.current = { context, grant: preview.grant_id };
        setNow(Date.now()); setFilling(value => value && ({ ...value, preview }));
      }
    } catch (e) { if (fillRevision.current === revision) setError(say(e)); }
    finally { fillInFlight.current = false; setFillBusy(false); }
  };
  const useFill = async () => {
    const grant = fillGrant.current;
    if (!grant || !filling?.confirmed || !filling.preview || filling.preview.expires_at_ms <= Date.now() || fillInFlight.current) return;
    const revision = fillRevision.current;
    // Never resubmit after a lost reply; a new attempt needs a fresh read/consent.
    fillGrant.current = null;
    setFillBusy(true); fillInFlight.current = true; setError(null);
    setFilling(value => value && ({ ...value, preview: null, confirmed: false }));
    try {
      const result = await api.credentialFill<{ status: FillStatus; code?: string }>({ ...grant.context,
        command: { action: "use", grant_id: grant.grant, request_id: crypto.randomUUID(), confirmed: true } }, origin);
      if (fillRevision.current === revision) {
        setFilling(value => value && ({ ...value, result: result.status }));
        if (result.code) setError(say({ code: result.code }));
      }
    } catch (e) {
      if (fillRevision.current === revision) {
        setError(say(e)); setFilling(value => value && ({ ...value, result: "result_unknown" }));
      }
    } finally { fillInFlight.current = false; setFillBusy(false); }
  };

  const load = async () => {
    try {
      setRows(await api.credentials(profileId, origin));
      setError(null);
    } catch (e) {
      setError(say(e));
    }
  };

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profileId, origin]);

  const save = async (c: Credential) => {
    if (!canManage) return;
    setBusy(true);
    try {
      await api.saveCredential(c, origin);
      setEditing(null);
      await load();
    } catch (e) {
      // Shown against the form rather than as a toast: the commonest failure is
      // a seed that is not a seed, and the person needs to see it beside the
      // box they pasted into.
      setError(say(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="logins">
      <header className="rowBetween">
        <h3>{t("cred.title")}</h3>
        {canManage && <button ref={addButton} className="ghost" disabled={fillBusy} onClick={event => { closeFill(); returnFocus.current = event.currentTarget; setEditing(blank(profileId)); }}>
          {t("cred.add")}
        </button>}
      </header>

      {error && (
        <div className="notice" role="status">
          {error}
          <button className="ghost" onClick={() => setError(null)}>
            {t("app.dismiss")}
          </button>
        </div>
      )}

      {/* Said always, not only while the list is empty: the section was read
          as a view of the browser's own password manager that did not work. */}
      <p className="muted">{t("cred.hint")}</p>
      {rows.length === 0 && !editing && <p className="muted">{t("cred.empty")}</p>}

      {rows.map((c) => (
        <LoginRow
          key={c.id}
          credential={c}
          origin={origin}
          busy={fillBusy}
          onFill={!canFill ? undefined : local
            ? (c.password && !c.unreadable ? button => void openFill(c, button) : undefined)
            : (c.revision && c.site && !c.unreadable ? button => void openFill(c, button) : undefined)}
          onEdit={!canManage || c.autofill_only ? undefined : button => { closeFill(); returnFocus.current = button; setEditing(c); }}
          onDelete={!canManage || c.autofill_only ? undefined : async () => {
            closeFill();
            try {
              await api.deleteCredential(c.id, profileId, origin);
              await load();
              // The deleted row no longer owns focus; keep Escape in this dialog.
              addButton.current?.focus();
            } catch (e) {
              setError(say(e));
            }
          }}
        />
      ))}

      {filling && <section className="loginForm" aria-label={t("cred.fillTitle")}>
        <h3>{t("cred.fillFor", { account: filling.account })}</h3>
        <p className="muted">{t("cred.fillHint")}</p>
        <label>{t("cred.fillTab")}
          <select value={filling.tab} disabled={fillBusy || !filling.targets} onChange={e => { revokeFill(); setFilling({ ...filling, tab: e.target.value, preview: null, confirmed: false, result: null }); }}>
            <option value="">{t("cred.fillChoose")}</option>
            {filling.targets?.tabs.map(tab => <option key={tab.id} value={tab.id}>{tab.title || tab.url} — {tab.url}</option>)}
          </select>
        </label>
        {filling.targets?.tabs.length === 0 && <p role="status">{t("cred.fillNoTabs")}</p>}
        <button ref={readFieldButton} type="button" disabled={fillBusy || !filling.tab} onClick={() => void prepareFill()}>{t("cred.fillRead")}</button>
        {filling.preview && <>
          <p>{t("cred.fillTargetLabel", { origin: filling.preview.origin, field: filling.preview.field })}</p>
          {filling.preview.origin.startsWith("http:") && <p className="notice" role="status">{t("cred.fillHttp")}</p>}
          <label className="loginFillConsent"><input type="checkbox" checked={filling.confirmed} disabled={fillBusy || now >= filling.preview.expires_at_ms}
            onChange={e => setFilling({ ...filling, confirmed: e.target.checked })} /><span>{t("cred.fillConfirm")}</span></label>
          <p className="muted" role="status">{now >= filling.preview.expires_at_ms ? t("cred.fillSpent") : t("cred.fillSeconds", { seconds: Math.ceil((filling.preview.expires_at_ms - now) / 1000) })}</p>
          <button type="button" className="primary" disabled={fillBusy || !filling.confirmed || now >= filling.preview.expires_at_ms} onClick={() => void useFill()}>{t("cred.fillOnce")}</button>
        </>}
        {fillBusy && <p role="status">{t("cred.fillWorking")}</p>}
        {filling.result && <p role="status">{t(`cred.fillResult.${filling.result}`)}</p>}
        <div className="rowEnd"><button type="button" className="ghost" disabled={fillBusy} onClick={closeFill}>{t("ui.cancel")}</button></div>
      </section>}

      {editing && (
        <LoginForm
          credential={editing}
          busy={busy}
          onCancel={() => setEditing(null)}
          onSave={save}
        />
      )}
    </section>
  );
}

function LoginRow({
  credential,
  origin,
  onEdit,
  onDelete,
  onFill,
  busy,
}: {
  credential: Credential;
  origin: Origin;
  onEdit?: (button: HTMLButtonElement) => void;
  onDelete?: () => void;
  onFill?: (button: HTMLButtonElement) => void;
  busy: boolean;
}) {
  const { t } = useI18n();
  const [shown, setShown] = useState(false);
  return (
    <div className="loginRow">
      <div>
        <strong>{credential.label || credential.site || credential.username}</strong>
        {credential.site && <div className="muted">{credential.site}</div>}
        {credential.username && <div className="mono">{credential.username}</div>}
        {credential.autofill_only && <div className="muted">{t("cred.autofillOnly")}</div>}
      </div>
      <div className="loginSecrets">
        {credential.password && (
          <button
            className="ghost mono"
            title={t("cred.copyPassword")}
            onClick={() => void navigator.clipboard.writeText(credential.password ?? "")}
          >
            {shown ? credential.password : "••••••••"}
          </button>
        )}
        {credential.password && (
          <button className="ghost" onClick={() => setShown(!shown)}>
            {shown ? t("cred.hide") : t("cred.show")}
          </button>
        )}
        {credential.unreadable ? (
          // A login this machine cannot open, shown as that rather than as an
          // empty one. The cause is almost always a rotated organisation key
          // and a stale copy, which is something the operator can fix; an
          // empty row reads as "somebody deleted the password", which is not.
          <span className="muted">{t("cred.unreadable")}</span>
        ) : (
          credential.totp && <TotpBadge profileId={credential.profile_id} id={credential.id} origin={origin} />
        )}
      </div>
      <div>
        {onFill && <button type="button" className="ghost" disabled={busy} onClick={event => onFill(event.currentTarget)}>{t("cred.fillTitle")}</button>}
        {onEdit && <button className="ghost" disabled={busy} onClick={event => onEdit(event.currentTarget)}>
          {t("row.edit")}
        </button>}
        {onDelete && <button className="ghost" disabled={busy} onClick={onDelete}>
          {t("row.delete")}
        </button>}
      </div>
    </div>
  );
}

/// Six digits, a countdown, and the next one.
function TotpBadge({ profileId, id, origin }: { profileId: string; id: string; origin: Origin }) {
  const { t, say } = useI18n();
  const [code, setCode] = useState<TotpCode | null>(null);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    let alive = true;
    const tick = async () => {
      try {
        const c = await api.totpCode(profileId, id, origin);
        if (alive) {
          setCode(c);
          setError(null);
        }
      } catch (e) {
        if (alive) setError(say(e));
      }
    };
    void tick();
    // Asked again a second after this code expires rather than on a fixed
    // interval: a one-second poll would ask the agent thirty times per code for
    // an answer that changes once, and drift would eventually show a code that
    // had already lapsed.
    const schedule = () => {
      const wait = ((code?.seconds_remaining ?? 30) + 0.2) * 1000;
      timer.current = window.setTimeout(async () => {
        await tick();
        schedule();
      }, wait);
    };
    schedule();
    return () => {
      alive = false;
      if (timer.current) window.clearTimeout(timer.current);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profileId, id, origin]);

  if (error) return <span className="muted">{error}</span>;
  if (!code) return <span className="muted">…</span>;

  return (
    <span className="totp">
      <button
        className="ghost mono totpCode"
        title={t("cred.copyCode")}
        onClick={() => void navigator.clipboard.writeText(code.code)}
      >
        {code.code}
      </button>
      <span className="muted" title={t("cred.next", { code: code.next })}>
        {code.seconds_remaining}s
      </span>
    </span>
  );
}

function LoginForm({
  credential,
  busy,
  onCancel,
  onSave,
}: {
  credential: Credential;
  busy: boolean;
  onCancel: () => void;
  onSave: (c: Credential) => void;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState<Credential>(credential);
  const set = (k: keyof Credential, v: string) =>
    setDraft({ ...draft, [k]: v === "" && k !== "label" && k !== "site" && k !== "notes" ? null : v });

  return (
    <form
      className="loginForm"
      onSubmit={(e) => {
        e.preventDefault();
        onSave(draft);
      }}
    >
      <label>
        {t("cred.label")}
        <input value={draft.label} onChange={(e) => set("label", e.target.value)} required />
      </label>
      <label>
        {t("cred.site")}
        <input value={draft.site} onChange={(e) => set("site", e.target.value)} placeholder="example.com" />
      </label>
      <label>
        {t("cred.username")}
        <input value={draft.username ?? ""} onChange={(e) => set("username", e.target.value)} />
      </label>
      <label>
        {t("cred.password")}
        <input value={draft.password ?? ""} onChange={(e) => set("password", e.target.value)} />
      </label>
      <label>
        {t("cred.totp")}
        <input
          value={draft.totp ?? ""}
          onChange={(e) => set("totp", e.target.value)}
          placeholder="JBSW Y3DP EHPK 3PXP  —  otpauth://totp/…"
        />
        {/* Says both shapes because people have both: the string beside the QR
            code, and the link behind it. */}
        <span className="muted">{t("cred.totpHint")}</span>
      </label>
      <div className="rowEnd">
        <button type="button" className="ghost" onClick={onCancel}>
          {t("ui.cancel")}
        </button>
        <button type="submit" disabled={busy}>
          {t("ui.save")}
        </button>
      </div>
    </form>
  );
}
