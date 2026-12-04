// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useEffect, useState } from "react";
import { api, type Profile } from "../api";
import { useI18n, type Key } from "../i18n";
import { parseCookieCell } from "../csv";

/** Reuse a running environment; disclose temporary local startup and explicit
 *  team startup. Session persistence is verified, never invented by the UI. */
export function Cookies({
  profile,
  onClose,
  onStart,
}: {
  profile: Profile;
  onClose: () => void;
  onStart: () => Promise<void>;
}) {
  const { t, say } = useI18n();
  const [text, setText] = useState("");
  const [site, setSite] = useState("https://www.facebook.com");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [request, setRequest] = useState<string | null>(null);
  const [progress, setProgress] = useState<{ stage: string; can_cancel: boolean; cancel_requested: boolean } | null>(null);
  useEffect(() => {
    if (!request) return;
    let alive = true, timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const result = await api.cookieOperation(profile.id, request, false, profile.origin);
        if (alive && result.active && result.operation) setProgress(result.operation);
      } catch (error) { if (alive) setError(say(error)); }
      if (alive) timer = setTimeout(() => void poll(), 500);
    };
    void poll();
    return () => { alive = false; clearTimeout(timer); };
  }, [request, profile.id, profile.origin, say]);

  // A bare array is the native shape, but DevTools and a few exporters wrap it
  // as `{"cookies":[…]}` — which is also exactly what our own export looks like
  // before `JSON.stringify(cookies)` unwraps it. Accept both so a file someone
  // pasted whole imports as-is instead of failing with "not a JSON array".
  //
  // `a=1;b=2`, as a seller's line holds them, is taken too, for the site below:
  // the import of such a line keeps them in the login when it has no proxy yet.
  const isString = text.trim() !== "" && !/^[[{]/.test(text.trim());
  const parsed = (): unknown[] | null => parseCookieCell(text, site, Math.floor(Date.now() / 1000));
  const ready = text.trim() !== "" && parsed() !== null;
  const canRead = profile.origin === "local" || (["view", "launch", "export_cookies"] as const).every(permission => profile.permissions.includes(permission));
  const canImport = canRead && (profile.origin === "local" || profile.permissions.includes("manage_site_data"));
  const needsStart = profile.origin !== "local" && !profile.running;

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal" style={{ height: "auto", maxHeight: "88vh" }} role="dialog" aria-modal="true" aria-labelledby="ck-title">
        <div className="modalHead">
          <h2 id="ck-title">{t("ck.title", { name: profile.name })}</h2>
        </div>

        <div className="form" style={{ paddingTop: "var(--s-5)", overflowY: "auto" }}>
          <p className="hint">{t("ck.opens")}</p>
          {needsStart && <div>
            <p className="hint">{t("ck.teamStart")}</p>
            <button disabled={busy || !canRead} onClick={async () => {
              setBusy(true); setError(null);
              try { await onStart(); } catch (e) { setError(say(e)); } finally { setBusy(false); }
            }}>{busy ? t("ck.working") : t("row.open")}</button>
          </div>}
          {!canImport && <p className="hint">{t("err.denied", { perm: t("perm.manage_site_data") })}</p>}
          {request && <div role="status" aria-live="polite">
            <p>{t((`ck.phase.${progress?.stage ?? "preparing"}`) as Key)}</p>
            {progress?.cancel_requested && <p className="hint">{t("ck.cancelling")}</p>}
            {progress?.can_cancel && <button disabled={progress.cancel_requested} onClick={async () => {
              try {
                const result = await api.cookieOperation(profile.id, request, true, profile.origin);
                if (result.operation) setProgress(result.operation);
              } catch (error) { setError(say(error)); }
            }}>{t("ck.cancel")}</button>}
          </div>}

          <div className="field">
            <label htmlFor="ck-text">{t("ck.json")}</label>
            <div>
              <textarea
                id="ck-text"
                value={text}
                spellCheck={false}
                rows={12}
                style={{ width: "100%", fontFamily: "var(--mono)", fontSize: 12 }}
                placeholder={'[{"name":"sid","value":"…","domain":".example.com","path":"/"}]'}
                onChange={(e) => {
                  setText(e.target.value);
                  setNote(null);
                }}
              />
              {isString && (
                <input aria-label={t("csv.site")} value={site} spellCheck={false} style={{ marginTop: "var(--s-2)" }} onChange={(e) => setSite(e.target.value)} />
              )}
              <p className="hint">{t("ck.formats")}</p>
              {text.trim() !== "" && parsed() === null && (
                <p className="error">{t("ck.notJson")}</p>
              )}
            </div>
          </div>

          {note && <p>{note}</p>}
          {error && <p className="error">{error}</p>}
        </div>

        <div className="modalFoot">
          <button
            disabled={busy || needsStart || !canRead}
            onClick={async () => {
              setBusy(true);
              setError(null);
              setNote(null);
              try {
                const requestId = crypto.randomUUID(); setRequest(requestId); setProgress(null);
                const { cookies, complete } = await api.exportCookies(profile.id, profile.origin, requestId);
                setText(JSON.stringify(cookies, null, 2));
                setNote([t("ck.exported", { n: cookies.length }), complete === false ? t("ck.defaultScope") : ""].filter(Boolean).join(" "));
              } catch (e) {
                setError(say(e));
              } finally {
                setRequest(null); setProgress(null);
                setBusy(false);
              }
            }}
          >
            {busy ? t("ck.working") : t("ck.export")}
          </button>
          <div className="spacer" />
          <button onClick={onClose}>{t("ui.close")}</button>
          <button
            className="primary"
            disabled={busy || needsStart || !ready || !canImport}
            onClick={async () => {
              setBusy(true);
              setError(null);
              setNote(null);
              try {
                const requestId = crypto.randomUUID(); setRequest(requestId); setProgress(null);
                const r = await api.importCookies(profile.id, parsed() ?? [], profile.origin, requestId);
                setNote(
                  [
                    t("ck.imported", { n: r.imported }),
                    r.session_only > 0 ? t("ck.sessionOnly", { n: r.session_only }) : "",
                    r.skipped > 0 ? t("ck.skipped", { n: r.skipped }) : "",
                  ]
                    .filter(Boolean)
                    .join(" "),
                );
              } catch (e) {
                setError(say(e));
              } finally {
                setRequest(null); setProgress(null);
                setBusy(false);
              }
            }}
          >
            {busy ? t("ck.working") : t("ck.import")}
          </button>
        </div>
      </div>
    </div>
  );
}
