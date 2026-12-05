// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useState } from "react";
import type { Profile, ProfileGroupEdit, Project } from "../api";
import { profileSections } from "../profileGroups";
import type { GroupPresentation, ProfileSortKey } from "../profileWorkspace";
import { useI18n, type Key } from "../i18n";
import { useAsk } from "./Ask";

export function ProfileGroupNavigation({ project, data, error, loading, saving, prefs, canManage, onChange, onSelect, onApply, onRefresh, onDraftChange }: {
  project: Project; data: import("../api").ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean;
  prefs: GroupPresentation; canManage: boolean; onChange: (value: GroupPresentation) => void;
  onSelect: (ref: string | null) => void; onApply: (change: ProfileGroupEdit["change"]) => Promise<boolean>; onRefresh: () => Promise<void>;
  onDraftChange: (dirty: boolean) => void;
}) {
  const { t, say } = useI18n(); const { ask, dialog } = useAsk();
  const [draft, setDraft] = useState<{ id: string | null; name: string } | null>(null);
  useEffect(() => {onDraftChange(draft !== null); return () => onDraftChange(false);}, [draft]);
  const [menu, setMenu] = useState<string | null>(null);
  const sections = data ? profileSections(project, data, [], prefs) : [];
  const rawCode = (error as {code?: string; body?: {detail?: string; message?: string}} | null);
  const code = rawCode?.code ?? rawCode?.body?.detail ?? rawCode?.body?.message;
  const message = typeof code === "string" && code.startsWith("groups.") ? t(code as Key) : error ? say(error) : "";
  return <section className="profileGroupNav" aria-label={t("pg.title")} aria-busy={loading || saving}>
    {dialog}
    <div className="profileGroupNavTitle"><span>{t("pg.title")}</span>
      {canManage && <button className="ghost small" disabled={saving || loading || !!draft || !data || !!error} aria-label={t("pg.create")} onClick={() => setDraft({id: null, name: ""})}>+</button>}
    </div>
    {draft && <form className="profileGroupDraft" onSubmit={async e => {
      e.preventDefault(); if (!canManage || !draft.name.trim()) return;
      if (await onApply(draft.id ? {action: "rename", id: draft.id, name: draft.name} : {action: "create", name: draft.name})) setDraft(null);
    }}>
      <label className="small">{t(draft.id ? "pg.rename" : "pg.create")}<input autoFocus aria-label={t("pg.name")} value={draft.name} disabled={saving || !canManage} onChange={e => setDraft({...draft, name: e.target.value})} /></label>
      <div className="row"><button className="primary small" disabled={!canManage || saving || loading || !draft.name.trim() || !!error}>{t("ui.save")}</button><button type="button" className="ghost small" disabled={saving} onClick={() => setDraft(null)}>{t("ui.cancel")}</button></div>
    </form>}
    {message && <div className="profileGroupError" role="alert"><span>{message}</span><button className="ghost small" disabled={saving || loading} onClick={() => void onRefresh()}>{t("pg.retry")}</button></div>}
    {!data ? <p className="muted small">{t(loading ? "pg.loading" : "pg.noData")}</p> : <>
      <button className={`nav profileGroupLink${prefs.selected === null ? " active" : ""}`} onClick={() => onSelect(null)}><span>{t("pg.all")}</span><span className="count">{data.members.length}</span></button>
      {sections.map(section => <div key={section.ref}>
        <div className="profileGroupNavRow"><button className={`nav profileGroupLink${prefs.selected === section.ref ? " active" : ""}`} onClick={() => onSelect(section.ref)}>
          <span className="ellipsis">{section.id ? section.name : t("pg.ungrouped")}</span><span className="count">{section.total}</span>
        </button>{canManage && section.id && <button className="ghost small" aria-label={t("pg.actions", {name: section.name})} aria-expanded={menu === section.id} onClick={() => setMenu(menu === section.id ? null : section.id)}>···</button>}</div>
        {menu === section.id && section.id && <div className="profileGroupMenu">
          <button className="ghost small" disabled={saving || loading || !!draft || !!error} onClick={() => {setDraft({id: section.id, name: section.name}); setMenu(null);}}>{t("pg.rename")}</button>
          <button className="ghost small danger" disabled={saving || loading || !!draft || !!error} onClick={async () => {
            if (await ask({title: t("pg.delete"), detail: t("pg.deleteDetail", {name: section.name, n: section.total}), confirmLabel: t("ui.delete"), danger: true}) === null) return;
            if (await onApply({action: "delete", id: section.id!})) {setMenu(null); if (prefs.selected === section.ref) onSelect(null);}
          }}>{t("pg.delete")}</button>
        </div>}
      </div>)}
      <label className="profileGroupSort small">{t("pg.groupSort")}<select aria-label={t("pg.groupSort")} value={`${prefs.sort.key}:${prefs.sort.dir}`} onChange={e => {
        const [key, dir] = e.target.value.split(":"); onChange({...prefs, sort: {key: key as GroupPresentation["sort"]["key"], dir: dir as "asc" | "desc"}});
      }}>
        <option value="name:asc">{t("pg.nameAsc")}</option><option value="name:desc">{t("pg.nameDesc")}</option>
        <option value="created:asc">{t("pg.createdAsc")}</option><option value="created:desc">{t("pg.createdDesc")}</option><option value="manual:asc">{t("pg.manual")}</option>
      </select></label>
    </>}
  </section>;
}

export function ProfileGroupToolbar({ project, data, selected, sorting, canManage, disabled, complete, onSort, onMove, onRefresh }: {
  project: Project; data: import("../api").ProfileGroupSnapshot; selected: Profile[]; sorting: ProfileSortKey | null;
  canManage: boolean; disabled: boolean; complete: boolean; onSort: (key: ProfileSortKey | null) => void;
  onMove: (ids: string[], groupId: string | null) => Promise<void>; onRefresh: () => Promise<void>;
}) {
  const {t} = useI18n(); const {ask, dialog} = useAsk();
  const allowed = selected.length > 0 && selected.every(p => p.origin === project.origin && p.project_id === project.id && (p.origin === "local" || p.permissions.includes("edit_profile")));
  return <div className="profileGroupToolbar" aria-label={t("pg.currentScope")}>
    {dialog}<span className="small muted">{project.name}</span>
    <label className="small">{t("pg.profileSort")}<select aria-label={t("pg.profileSort")} value={sorting ?? "inherit"} onChange={e => onSort(e.target.value === "inherit" ? null : e.target.value as ProfileSortKey)}>
      <option value="inherit">{t("pg.inherit")}</option><option value="manual">{t("pg.manual")}</option><option value="name">{t("col.name")}</option><option value="lastOpened">{t("col.lastOpened")}</option><option value="proxy">{t("col.proxy")}</option><option value="status">{t("col.status")}</option>
    </select></label>
    {canManage && <select aria-label={t("pg.moveSelected")} value="" disabled={disabled || !complete || !allowed} onChange={async e => {
      const id = e.target.value; if (!id) return;
      if (await ask({title: t("pg.moveSelected"), detail: t("pg.moveDetail", {n: selected.length, name: id === "~ungrouped" ? t("pg.ungrouped") : data.groups.find(g => g.id === id)?.name ?? ""}), confirmLabel: t("ui.save")}) === null) return;
      await onMove(selected.map(p => p.id), id === "~ungrouped" ? null : id);
    }}><option value="">{t("pg.moveSelected")}</option><option value="~ungrouped">{t("pg.ungrouped")}</option>{data.groups.map(g => <option key={g.id} value={g.id}>{g.name}</option>)}</select>}
    {!complete && <span className="hint small">{t("pg.stale")}</span>}
    <button className="ghost small" disabled={disabled} onClick={() => void onRefresh()}>{t("pg.refresh")}</button>
  </div>;
}
