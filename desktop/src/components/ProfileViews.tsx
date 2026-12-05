// SPDX-License-Identifier: AGPL-3.0-or-later
import { useState } from "react";
import type { Project } from "../api";
import { useI18n } from "../i18n";
import { groupViewPreferences, PROFILE_COLUMNS, viewNameValid, type ProfileFilters, type ProfileView, type WorkspacePrefs } from "../profileWorkspace";
import { useAsk } from "./Ask";

export function ProfileViews({ prefs, filters, active, projects, onApply, onChange, error, onReset, onRetry, disabled }: {
  prefs: WorkspacePrefs; filters: ProfileFilters; active: Project | null; projects: Project[];
  onApply: (view: ProfileView) => boolean | Promise<boolean>; onChange: (change: (prefs: WorkspacePrefs) => WorkspacePrefs) => boolean;
  error: string; onReset: () => void; onRetry: () => void; disabled: boolean;
}) {
  const { t } = useI18n(); const { ask, dialog } = useAsk();
  const [chosen, setChosen] = useState(""), [message, setMessage] = useState("");
  const current = prefs.views.find(v => v.id === chosen);
  const named = async (rename: boolean) => {
    const name = await ask({ title: t(rename ? "pw.renameView" : "pw.saveView"), placeholder: t("pw.viewName"), initial: rename ? current?.name : "", confirmLabel: t("ui.save") });
    if (name === null) return;
    const id = rename ? chosen : crypto.randomUUID();
    let changed = false;
    const saved = onChange(p => {
      if (!viewNameValid(name) || (!rename && p.views.length >= 30) || p.views.some(v => v.id !== (rename ? chosen : "") && v.name.toLowerCase() === name.trim().toLowerCase())) { setMessage(t("pw.nameInvalid")); return p; }
      const previous = p.views.find(v => v.id === chosen);
      if (rename && !previous) { setMessage(t("pw.viewChanged")); return p; }
      const view: ProfileView = rename && previous ? {...previous, name: name.trim()}
        : {...filters, id, name: name.trim(), project: active ? {id: active.id, origin: active.origin} : null, columns: [...p.columns], sort: {...p.sort}, grouping: groupViewPreferences(p.grouping)};
      changed = true;
      return {...p, views: rename ? p.views.map(v => v.id === id ? view : v) : [...p.views, view]};
    });
    if (saved && changed) { setChosen(id); setMessage(""); }
  };
  return <>{dialog}<div className="profileViews" aria-label={t("pw.views")}>
    <select aria-label={t("pw.views")} disabled={disabled} value={current ? chosen : ""} onChange={async e => {
      const id = e.target.value, v = prefs.views.find(v => v.id === id); setMessage("");
      if (!v) {setChosen(""); return;}
      if (v.project && !projects.some(p => p.id === v.project!.id && p.origin === v.project!.origin)) { setChosen(id); setMessage(t("pw.missingProject")); return; }
      if (await onApply(v)) setChosen(id);
    }}><option value="">{t("pw.unsavedView")}</option>{prefs.views.map(v => <option key={v.id} value={v.id}>{v.name}</option>)}</select>
    <button disabled={disabled} onClick={() => void named(false)}>{t("pw.saveView")}</button>
    {current && <><button disabled={disabled} onClick={() => onChange(p => ({ ...p, views: p.views.map(v => v.id === chosen ? { ...v, ...filters, project: active ? { id: active.id, origin: active.origin } : null, columns: [...p.columns], sort: {...p.sort}, grouping: groupViewPreferences(p.grouping) } : v) }))}>{t("pw.updateView")}</button>
      <button className="ghost" disabled={disabled} onClick={() => void named(true)}>{t("pw.renameView")}</button>
      <button className="ghost" disabled={disabled} onClick={async () => { if (await ask({ title: t("pw.deleteView"), detail: t("pw.viewDeleted"), confirmLabel: t("ui.delete"), danger: true }) !== null) { onChange(p => ({ ...p, views: p.views.filter(v => v.id !== chosen) })); setChosen(""); } }}>{t("pw.deleteView")}</button></>}
    <details className="profileColumnMenu"><summary>{t("pw.columns")}</summary><div>{PROFILE_COLUMNS.map(column => <label key={column}><input type="checkbox" disabled={disabled} checked={prefs.columns.includes(column)} onChange={e => {const checked=e.target.checked; onChange(p => ({ ...p, columns: checked ? [...p.columns, column] : p.columns.filter(c => c !== column) }));}} />{t(`pw.column.${column}`)}</label>)}</div></details>
    {message && <p className="warn" role="alert">{message}</p>}
    {error && <p className="warn" role="alert">{t(error as "pw.storageInvalid")} <button onClick={error === "pw.storageFailed" ? onRetry : onReset}>{t(error === "pw.storageFailed" ? "pw.retryStorage" : error === "pw.groupingInvalid" ? "pw.recoverGrouping" : "pw.resetStorage")}</button></p>}
  </div></>;
}
