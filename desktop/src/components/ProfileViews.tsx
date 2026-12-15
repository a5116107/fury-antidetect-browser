// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import type { Project } from "../api";
import { useI18n } from "../i18n";
import { groupViewPreferences, MAX_SAVED_VIEWS, PROFILE_COLUMNS, viewFiltersFit, viewNameValid, viewProject, type ProfileFilters, type ProfileView, type WorkspacePrefs } from "../profileWorkspace";
import type { WorkspaceError } from "../useProfileWorkspace";
import { useAsk } from "./Ask";
import { profileMenuEvents } from "./profileMenu";

export function ProfileViews({ prefs, filters, active, projects, onApply, onChange, error, onReset, onRetry, disabled: busy }: {
  prefs: WorkspacePrefs; filters: ProfileFilters; active: Project | null; projects: Project[];
  onApply: (view: ProfileView) => boolean | Promise<boolean>; onChange: (change: (prefs: WorkspacePrefs) => WorkspacePrefs) => boolean;
  error: WorkspaceError; onReset: () => void; onRetry: () => void; disabled: boolean;
}) {
  const { t } = useI18n(); const { ask, dialog } = useAsk();
  const disabled = busy || error === "pw.readFailed" || error === "pw.storageInvalid";
  const viewSelect = useRef<HTMLSelectElement>(null);
  const [chosen, setChosen] = useState(""), [message, setMessage] = useState("");
  const [filterWarning, setFilterWarning] = useState(false);
  useEffect(() => { setFilterWarning(false); }, [filters.query, filters.tag, filters.stage]);
  const current = prefs.views.find(v => v.id === chosen);
  const unavailable = (project: ProfileView["project"]) => !!project &&
    !projects.some(p => p.id === project.id && p.origin === project.origin);
  const missingProject = !!current && unavailable(current.project);
  const [unapplied, setUnapplied] = useState("");
  const canUpdate = !!current && !disabled && !missingProject && unapplied !== chosen;
  // A project returning to the list does not apply its filters.
  useEffect(() => {
    if (missingProject) setUnapplied(chosen);
    else if (unapplied) {
      if (chosen === unapplied) setChosen("");
      setUnapplied("");
    }
  }, [chosen, missingProject, unapplied]);
  const snapshot = (p: WorkspacePrefs) => ({
    ...filters, project: viewProject(active),
    columns: [...p.columns], sort: {...p.sort}, grouping: groupViewPreferences(p.grouping),
  });
  const checkFilters = () => {
    const valid = viewFiltersFit(filters);
    setMessage(""); setFilterWarning(!valid);
    return valid;
  };
  const updateView = () => {
    if (!canUpdate || !checkFilters()) return;
    onChange(p => ({...p, views: p.views.map(v => v.id === chosen ? {...v, ...snapshot(p)} : v)}));
  };
  const named = async (rename: boolean) => {
    if (!rename && !checkFilters()) return;
    if (rename) setFilterWarning(false);
    const input = await ask({ title: t(rename ? "pw.renameView" : "pw.saveView"), placeholder: t("pw.viewName"), initial: rename ? current?.name : "", confirmLabel: t("ui.save") });
    if (input === null) return;
    const name = input.trim(), normalized = name.toLowerCase();
    const id = rename ? chosen : crypto.randomUUID();
    let changed = false;
    const saved = onChange(p => {
      if (!viewNameValid(input) || (!rename && p.views.length >= MAX_SAVED_VIEWS)
        || p.views.some(v => v.id !== id && v.name.toLowerCase() === normalized)) {
        setMessage(t("pw.nameInvalid"));
        return p;
      }
      const previous = rename && p.views.find(v => v.id === id);
      if (rename && !previous) { setMessage(t("pw.viewChanged")); return p; }
      const view: ProfileView = previous ? {...previous, name} : {...snapshot(p), id, name};
      changed = true;
      return {...p, views: rename ? p.views.map(v => v.id === id ? view : v) : [...p.views, view]};
    });
    if (saved && changed) { setChosen(id); setMessage(""); }
  };
  const deleteView = async () => {
    const confirmed = await ask({ title: t("pw.deleteView"), detail: t("pw.viewDeleted"), confirmLabel: t("ui.delete"), danger: true });
    if (confirmed === null) return;
    if (onChange(p => ({ ...p, views: p.views.filter(v => v.id !== chosen) }))) {
      setChosen("");
      setMessage("");
      // The dialog's original trigger disappears with the deleted view.
      viewSelect.current?.focus();
    }
  };
  return <>{dialog}<div className="profileViews" aria-label={t("pw.views")}>
    <select ref={viewSelect} aria-label={t("pw.views")} disabled={disabled} value={current ? chosen : ""} onChange={async e => {
      const id = e.target.value, v = prefs.views.find(v => v.id === id); setMessage(""); setFilterWarning(false);
      if (!v) {setChosen(""); return;}
      if (unavailable(v.project)) { setChosen(id); return; }
      if (await onApply(v)) setChosen(id);
    }}><option value="">{t("pw.unsavedView")}</option>{prefs.views.map(v => <option key={v.id} value={v.id}>{v.name}</option>)}</select>
    <button disabled={disabled} onClick={() => void named(false)}>{t("pw.saveView")}</button>
    {current && <><button disabled={!canUpdate} onClick={updateView}>{t("pw.updateView")}</button>
      <button className="ghost" disabled={disabled} onClick={() => void named(true)}>{t("pw.renameView")}</button>
      <button className="ghost" disabled={disabled} onClick={() => void deleteView()}>{t("pw.deleteView")}</button></>}
    <details className="profileColumnMenu" {...profileMenuEvents}>
      <summary>{t("pw.columns")}</summary>
      <div>{PROFILE_COLUMNS.map(column => <label key={column}>
        <input type="checkbox" disabled={disabled} checked={prefs.columns.includes(column)} onChange={e => {
          const checked = e.target.checked;
          onChange(p => ({ ...p, columns: checked ? [...p.columns, column] : p.columns.filter(c => c !== column) }));
        }} />{t(`pw.column.${column}`)}
      </label>)}</div>
    </details>
    {missingProject && <p className="warn" role="alert">{t("pw.missingProject")}</p>}
    {(filterWarning || message) && <p className="warn" role="alert">{filterWarning ? t("pw.filtersTooLong") : message}</p>}
    {error && <p className="warn" role="alert">{t(error)}{" "}
      {error === "pw.readFailed" && <button onClick={onRetry}>{t("pw.retryRead")}</button>}
      {error === "pw.storageFailed" && <button onClick={onRetry}>{t("pw.retryStorage")}</button>}
      {error === "pw.groupingInvalid" && <button onClick={onReset}>{t("pw.recoverGrouping")}</button>}
      {error === "pw.storageInvalid" && <button onClick={onReset}>{t("pw.resetStorage")}</button>}
    </p>}
  </div></>;
}
