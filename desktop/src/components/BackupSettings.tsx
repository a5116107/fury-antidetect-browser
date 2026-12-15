// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type BackupOperation, type BackupStatus, type BackupSummary } from "../api";
import { backupDirectory, backupPreferences, backupRunning, backupTarget } from "../backup";
import { useI18n } from "../i18n";
import { backupEnglish } from "../locales/backup";
import { useAsk } from "./Ask";

const passphraseEncoder = new TextEncoder();
const maxPassphraseBytes = 4096;

function backupLabel(key: string, fallback: keyof typeof backupEnglish): keyof typeof backupEnglish {
  return Object.hasOwn(backupEnglish, key) ? key as keyof typeof backupEnglish : fallback;
}

export function BackupSettings({onBusy, onDirty}: {onBusy: (value: boolean) => void; onDirty: (value: boolean) => void}) {
  const {t, say, resolved} = useI18n();
  const {ask, dialog} = useAsk();
  const [operation, setOperation] = useState<"create"|"verify"|"restore">("create");
  const [directory, setDirectory] = useState("");
  const [archive, setArchive] = useState("");
  const [copyName, setCopyName] = useState(() => "Fury-Restore-" + new Date().toISOString().slice(0,19).replace(/[:T]/g,"-"));
  const [password, setPassword] = useState("");
  const [confirmation, setConfirmation] = useState("");
  const [status, setStatus] = useState<BackupStatus|null>(null);
  const [history, setHistory] = useState<BackupSummary[] | null>(null);
  const [restored, setRestored] = useState(false);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string|null>(null);
  const [historyError, setHistoryError] = useState(false);
  const historyReady = history !== null && !historyError;
  const [notice, setNotice] = useState<string|null>(null);
  const sending = useRef(false);
  const historyRequest = useRef(0);
  const statusRequest = useRef(0);
  const active = backupRunning(status);
  const { target, invalidName } = backupTarget(directory, copyName);
  const tooLong = password.length > maxPassphraseBytes || passphraseEncoder.encode(password).length > maxPassphraseBytes;
  const mismatch = operation === "create" && !!confirmation && confirmation !== password;
  const short = operation === "create" && !tooLong && Array.from(password).length < 8;
  const disabled = loading || busy || active;
  const invalid = !password || tooLong || (operation === "create" ? !directory || short || password !== confirmation : !archive || operation === "restore" && !target);
  const message = (problem: unknown) => {
    const code = (problem as {code?: unknown})?.code || (problem as Error)?.message;
    return typeof code === "string" && code.startsWith("backup.") ? t(backupLabel(code, "backup.failed")) : say(problem);
  };
  useLayoutEffect(() => {onBusy(busy); return () => onBusy(false);}, [busy,onBusy]);
  useLayoutEffect(() => {onDirty(!!password || !!confirmation); return () => onDirty(false);}, [password,confirmation,onDirty]);

  const readHistory = async () => {
    const request = ++historyRequest.current;
    const value = await api.backupHistory().catch(() => {
      if (request === historyRequest.current) setHistoryError(true);
      return null;
    });
    if (!value || request !== historyRequest.current) return;
    setHistoryError(false); setHistory(value.items); setRestored(value.restored);
    if (value.items.length) setDirectory(previous => previous || backupDirectory(value.items[0].path));
  };
  const showStatus = (value: BackupStatus) => {
    setStatus(value);
    // A terminal status ends polling. History failures still need a refresh action.
    if (value.state === "complete") void readHistory();
  };
  const refresh = async () => {
    const request = ++statusRequest.current;
    historyRequest.current++;
    setLoading(true); setError(null); setHistoryError(false);
    try {
      const value = await api.backupStatus();
      if (request === statusRequest.current) setStatus(value);
    } catch (problem) {
      if (request === statusRequest.current) setError(message(problem));
    } finally {
      if (request === statusRequest.current) {
        setLoading(false);
        // A create job publishes its history entry before reporting completion.
        void readHistory();
      }
    }
  };
  useEffect(() => {
    void refresh();
    return () => { statusRequest.current++; historyRequest.current++; };
  }, []);
  // Refresh can return the same job and state after a failed poll.
  const polling = active && !loading && !busy && !error;
  useEffect(() => {
    if (!polling) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const value = await api.backupStatus();
        if (!live) return;
        showStatus(value);
        if (backupRunning(value)) timer = setTimeout(poll, 700);
      } catch (problem) { if (live) setError(message(problem)); }
    };
    timer = setTimeout(poll, 250);
    return () => {live = false; clearTimeout(timer);};
  }, [status?.id, status?.state, polling]);

  const run = async (action: () => Promise<void>) => {
    if (sending.current) return;
    sending.current = true; setBusy(true); setError(null); setNotice(null);
    try {await action();}
    catch (problem) {setError(message(problem));}
    finally {sending.current = false; setBusy(false);}
  };
  const choose = (kind: "archive"|"directory") => run(async () => {
    const path = await api.backupChoose(kind,directory || null);
    if (path) kind === "archive" ? setArchive(path) : setDirectory(path);
  });
  const start = () => run(async () => {
    if (invalid || active) return;
    if (operation === "restore" && await ask({title:t("backup.restoreConfirm"),confirmLabel:t("backup.startRestore")}) !== "") return;
    let request: BackupOperation;
    if (operation === "create") {
      try { request = {operation, directory, password, ui:backupPreferences()}; }
      catch { setError(t("backup.preferencesReadFailed")); return; }
    } else {
      request = operation === "verify" ? {operation,path:archive,password} : {operation,path:archive,password,target:target!};
    }
    const value = await api.backupStart(request,crypto.randomUUID());
    setPassword(""); setConfirmation(""); showStatus(value);
  });
  const size = (bytes: number) => new Intl.NumberFormat(resolved,{maximumFractionDigits:1}).format(bytes/1024/1024) + " MiB";
  const filename = (path: string) => path.split(/[\\/]/).at(-1) || path;
  const result = status?.state === "complete" ? status.result : null;
  const feedback = [error, status?.status_saved === false && t("backup.statusNotSaved"),
    historyError && t("backup.historyUnavailable")].filter(Boolean).join(" ");
  const completeTitle = status?.operation === "restore" ? "backup.restoreComplete" : status?.operation === "verify" ? "backup.verifyComplete" : "backup.createComplete";
  const stageLabel = status?.id && status.state !== "idle"
    ? t(backupLabel(`backup.stage.${status.stage}`, `backup.stage.${status.state}`)) : "";
  return <section className="backupSettings" aria-labelledby="backup-title">
    {dialog}
    <div className="networkHeading"><div><h2 id="backup-title">{t("backup.title")}</h2><p>{t("backup.intro")}</p></div><span className="networkBadge">{t("backup.scope")}</span></div>
    {restored && <p className="backupReview" role="status">{t("backup.restoredReview")}</p>}
    {loading && <p role="status">{t("backup.loading")}</p>}
    {status?.id && <section className={"backupStatus " + status.state} aria-live="polite" aria-atomic="true" aria-labelledby="backup-stage">
      <div className="backupStatusHead"><h3 id="backup-stage">{result ? t(completeTitle) : stageLabel}</h3>
        {active && <button disabled={loading || busy || status.state === "cancelling"} onClick={() => void run(async () => {
          await api.backupCancel(status.id!); showStatus(await api.backupStatus());
        })}>{t(status.state === "cancelling" ? "backup.stage.cancelling" : "backup.cancelAction")}</button>}
      </div>
      {active && <><progress aria-label={stageLabel}/><p className="hint">{t("backup.background")}</p></>}
      {status.error && <p className={status.state === "failed" ? "error" : "hint"}>{t(backupLabel(status.error, "backup.failed"))}</p>}
      {result && <><p>{t("backup.counts", {profiles:result.profiles,proxies:result.proxies,cookies:result.cookie_profiles,files:result.files})}{"bytes" in result && typeof result.bytes === "number" ? " · " + size(result.bytes) : ""}</p>
        <p className="backupPath" title={result.path}>{result.path}</p>
        {"history_saved" in result && result.history_saved === false && <p className="hint">{t("backup.historyNotSaved")}</p>}
        {status.operation === "restore" && <><p className="hint">{t("backup.restoreHint")}</p><button className="primary" disabled={busy} onClick={() => void run(async () => {await api.backupOpen();setNotice(t("backup.opened"));})}>{t("backup.openCopy")}</button></>}
      </>}
    </section>}
    {feedback && <div className="backupFeedback" role="alert">
      <p className="error">{feedback}</p>
      <button disabled={busy || loading} onClick={() => void refresh()}>{t("backup.refresh")}</button>
    </div>}
    {notice && <p className="networkNotice" role="status">{notice}</p>}
    <form className="networkCard backupForm" onSubmit={event => {event.preventDefault(); void start();}}>
      <div className="segmented" role="group" aria-label={t("backup.title")}>{(["create","verify","restore"] as const).map(value =>
        <button type="button" key={value} aria-pressed={operation === value} disabled={disabled} onClick={() => {setOperation(value);setPassword("");setConfirmation("");setError(null);setNotice(null);}}>{t(`backup.${value}`)}</button>)}</div>
      <p className="hint">{t(operation === "create" ? "backup.createHint" : operation === "verify" ? "backup.verifyHint" : "backup.restoreHint")}</p>
      <fieldset disabled={disabled}>
        {operation !== "create" && <label htmlFor="backup-archive">{t("backup.archive")}<div className="backupLocation"><input id="backup-archive" value={archive} readOnly placeholder={t("backup.notSelected")} title={archive}/><button type="button" onClick={() => void choose("archive")}>{t("backup.chooseArchive")}</button></div></label>}
        {operation !== "verify" && <label htmlFor="backup-directory">{t(operation === "restore" ? "backup.parent" : "backup.directory")}<div className="backupLocation"><input id="backup-directory" value={directory} readOnly placeholder={t("backup.notSelected")} title={directory}/><button type="button" onClick={() => void choose("directory")}>{t("backup.chooseFolder")}</button></div></label>}
        {operation === "restore" && <label htmlFor="backup-copy-name">{t("backup.copyName")}<input id="backup-copy-name" value={copyName} onChange={e => setCopyName(e.target.value)} aria-invalid={invalidName} aria-describedby="backup-name-hint"/>
          {invalidName ? <span className="error" id="backup-name-hint">{t("backup.invalidName")}</span> : <span className="hint backupPath" id="backup-name-hint">{target}</span>}</label>}
        <div className="backupPasswords">
          <label htmlFor="backup-password">{t("backup.password")}<input id="backup-password" type="password" value={password} autoComplete="new-password" onChange={e => setPassword(e.target.value)} aria-invalid={tooLong} aria-describedby={tooLong ? "backup-passphrase-limit" : operation === "create" ? "backup-passphrase-hint" : undefined}/></label>
          {operation === "create" && <label htmlFor="backup-confirm">{t("backup.confirmPassword")}<input id="backup-confirm" type="password" autoComplete="new-password" value={confirmation} onChange={e => setConfirmation(e.target.value)} aria-invalid={mismatch} aria-describedby={mismatch ? "backup-mismatch" : undefined}/></label>}
        </div>
        {operation === "create" && <p className="hint" id="backup-passphrase-hint">{t("backup.passwordHint")}</p>}
        {tooLong && <p className="error" id="backup-passphrase-limit" role="alert">{t("backup.passphraseLong")}</p>}
        {mismatch && <p className="error" id="backup-mismatch" role="alert">{t("backup.mismatch")}</p>}
      </fieldset>
      <div className="backupActions"><p className="hint">{t("backup.autoOff")}</p><button type="submit" className="primary" disabled={disabled || invalid}>{t(busy ? "backup.starting" : operation === "create" ? "backup.startCreate" : operation === "verify" ? "backup.startVerify" : "backup.startRestore")}</button></div>
    </form>
    <details className="backupHistory"><summary>{t("backup.historyTitle")} {historyReady && <span>{history.length}</span>}</summary><p className="hint">{t("backup.historyHint")}</p>
      {historyReady && history.length === 0 && <p>{t("backup.historyEmpty")}</p>}
      {!!history?.length && <ul>{history.slice(0,20).map(item => <li key={item.id}>
        <div><strong title={item.path}>{filename(item.path)}</strong><span>{new Date(item.created_at).toLocaleString(resolved)} · {size(item.bytes)}</span></div>
        <button disabled={disabled} onClick={() => {
          setOperation("verify"); setArchive(item.path); setPassword(""); setConfirmation("");
          document.getElementById("backup-password")?.focus();
        }}>{t("backup.verify")}</button>
      </li>)}</ul>}
    </details>
  </section>;
}
