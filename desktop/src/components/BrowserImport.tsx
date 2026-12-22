// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useEffect, useMemo, useState } from "react";
import { api, type BrowserImportBrowser, type BrowserImportReport, type Profile } from "../api";
import { useI18n } from "../i18n";
import { Select } from "./Select";

export function BrowserImport({
  profiles,
  onDone,
  onClose,
}: {
  profiles: Profile[];
  onDone: () => Promise<void> | void;
  onClose: () => void;
}) {
  const { t, say } = useI18n();
  const [browsers, setBrowsers] = useState<BrowserImportBrowser[] | null>(null);
  const [browserKind, setBrowserKind] = useState("");
  const [sourcePath, setSourcePath] = useState("");
  const [targetId, setTargetId] = useState("");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<BrowserImportReport | null>(null);

  const targets = useMemo(() => profiles.filter((profile) => profile.origin === "local"), [profiles]);
  const browser = browsers?.find((item) => item.kind === browserKind) ?? null;
  const sourceProfiles = browser?.profiles ?? [];
  const target = targets.find((profile) => profile.id === targetId) ?? null;

  const loadBrowsers = async () => {
    setLoading(true);
    setError(null);
    try {
      const found = await api.importBrowsers();
      setBrowsers(found);
      setBrowserKind((current) => found.some((item) => item.kind === current) ? current : found[0]?.kind ?? "");
    } catch (e) {
      setError(say(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    let alive = true;
    void api.importBrowsers().then((found) => {
      if (!alive) return;
      setBrowsers(found);
      setBrowserKind(found[0]?.kind ?? "");
    }).catch((e) => {
      if (alive) setError(say(e));
    }).finally(() => {
      if (alive) setLoading(false);
    });
    return () => { alive = false; };
  }, [say]);

  useEffect(() => {
    setSourcePath((current) => sourceProfiles.some((profile) => profile.path === current)
      ? current
      : sourceProfiles[0]?.path ?? "");
  }, [browserKind, browsers, sourceProfiles]);

  useEffect(() => {
    setTargetId((current) => targets.some((profile) => profile.id === current && !profile.running)
      ? current
      : targets.find((profile) => !profile.running)?.id ?? "");
  }, [targets]);

  const resetResult = () => {
    setReport(null);
    setError(null);
  };

  const run = async () => {
    if (!sourcePath || !target || target.running) return;
    setBusy(true);
    resetResult();
    try {
      const result = await api.importBrowserProfile(target.id, sourcePath);
      setReport(result);
      await onDone();
    } catch (e) {
      setError(say(e));
    } finally {
      setBusy(false);
    }
  };

  const noBrowsers = browsers !== null && browsers.length === 0;
  const noTargets = targets.length === 0;
  const canImport = !loading && !busy && !report && !!sourcePath && !!target && !target.running;

  return (
    <div className="scrim" onMouseDown={(event) => event.target === event.currentTarget && !busy && onClose()}>
      <div
        className="modal"
        style={{ height: "auto", maxHeight: "90vh", width: 760 }}
        role="dialog"
        aria-modal="true"
        aria-labelledby="browser-import-title"
        tabIndex={-1}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            if (!busy) onClose();
            return;
          }
          if (event.key !== "Tab") return;
          const items = [...event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), [role=\"button\"]:not([aria-disabled=\"true\"])")];
          const first = items[0];
          const last = items.at(-1);
          if (event.shiftKey && document.activeElement === first) {
            event.preventDefault();
            last?.focus();
          } else if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault();
            first?.focus();
          }
        }}
      >
        <div className="modalHead">
          <h2 id="browser-import-title">{t("browserImport.title")}</h2>
        </div>
        <div className="form" style={{ paddingTop: "var(--s-5)", overflowY: "auto" }}>
          <p className="hint">{t("browserImport.why")}</p>
          <p className="hint">{t("browserImport.chooseHint")}</p>

          {loading && <p className="hint" role="status">{t("browserImport.loading")}</p>}
          {!loading && browsers !== null && !noBrowsers && (
            <>
              <div className="field">
                <label htmlFor="browser-import-browser">{t("browserImport.sourceBrowser")}</label>
                <Select
                  id="browser-import-browser"
                  aria-label={t("browserImport.sourceBrowser")}
                  autoFocus
                  value={browserKind}
                  onChange={(event) => { resetResult(); setBrowserKind(event.target.value); }}
                >
                  {browsers.map((item) => (
                    <option key={item.kind} value={item.kind}>{item.label} ({item.profiles.length})</option>
                  ))}
                </Select>
              </div>

              <div className="field">
                <label htmlFor="browser-import-source-profile">{t("browserImport.sourceProfile")}</label>
                <Select
                  id="browser-import-source-profile"
                  aria-label={t("browserImport.sourceProfile")}
                  value={sourcePath}
                  onChange={(event) => { resetResult(); setSourcePath(event.target.value); }}
                >
                  {sourceProfiles.map((profile) => (
                    <option key={profile.path} value={profile.path}>{profile.name} ({profile.dir})</option>
                  ))}
                </Select>
              </div>
            </>
          )}

          {noBrowsers && <p className="notice" style={{ display: "block" }}>{t("browserImport.noBrowsers")}</p>}
          {!loading && browsers === null && error && (
            <button className="ghost" onClick={() => void loadBrowsers()}>{t("browserImport.retry")}</button>
          )}

          <div className="field">
            <label htmlFor="browser-import-target">{t("browserImport.targetProfile")}</label>
            {noTargets ? (
              <p className="notice" style={{ display: "block" }}>{t("browserImport.noTargets")}</p>
            ) : (
              <div>
                <Select
                  id="browser-import-target"
                  aria-label={t("browserImport.targetProfile")}
                  value={targetId}
                  onChange={(event) => { resetResult(); setTargetId(event.target.value); }}
                >
                  {targets.map((profile) => (
                    <option key={profile.id} value={profile.id} disabled={profile.running}>
                      {profile.name || profile.id}{profile.running ? ` — ${t("browserImport.closeTarget")}` : ""}
                    </option>
                  ))}
                </Select>
                {target?.running && <p className="hint small">{t("browserImport.closeTarget")}</p>}
              </div>
            )}
          </div>

          {report && (
            <div className="notice" style={{ display: "block" }} role="status">
              <p>{t("browserImport.done", { files: report.files.toLocaleString(), bytes: report.bytes.toLocaleString() })}</p>
              {report.cookies_skipped > 0 && (
                <p className="small" style={{ marginBottom: 0 }}>
                  {t("browserImport.skipped", { n: report.cookies_skipped.toLocaleString() })}
                </p>
              )}
            </div>
          )}
          {error && <p className="error" role="alert">{error}</p>}
        </div>
        <div className="modalFoot">
          <div className="spacer" />
          <button className="ghost" disabled={busy} onClick={onClose}>{report && !busy ? t("ui.close") : t("ui.cancel")}</button>
          {!report && (
            <button className="primary" disabled={!canImport} onClick={() => void run()}>
              {busy ? t("browserImport.working") : t("browserImport.import", { name: target?.name ?? "" })}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
