// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useState } from "react";
import type { Profile, ProfileGroupEdit, ProfileGroupSnapshot, Project } from "../api";
import { profileSections } from "../profileGroups";
import type { GroupPresentation, ProfileSortKey } from "../profileWorkspace";
import { useI18n, type Key } from "../i18n";
import { useAsk } from "./Ask";
import { useProxyDialog } from "../proxyDialog";

export function ProfileGroupNavigation({ project, data, error, loading, saving, prefs, canManage, onChange, onSelect, onApply, onRefresh, onDraftChange }: {
  project: Project; data: import("../api").ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean;
  prefs: GroupPresentation; canManage: boolean; onChange: (value: GroupPresentation) => void;
  onSelect: (ref: string | null) => void; onApply: (change: ProfileGroupEdit["change"], expectedRevision?: number) => Promise<ProfileGroupSnapshot | null>; onRefresh: () => Promise<unknown>;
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
        <option value="created:asc">{t("pg.createdAsc")}</option><option value="created:desc">{t("pg.createdDesc")}</option><option value="manual:asc">{t("pg.manual")}</option><option value="manual:desc">{t("pg.manualReverse")}</option>
      </select></label>
    </>}
  </section>;
}

export function ProfileGroupToolbar({ project, data, selected, currentProfiles, sorting, canManage, disabled, refreshDisabled, complete, onSort, onApply, onChanged, onRefresh }: {
  project: Project; data: import("../api").ProfileGroupSnapshot; selected: Profile[]; currentProfiles: Profile[]; sorting: ProfileSortKey | null;
  canManage: boolean; disabled: boolean; refreshDisabled: boolean; complete: boolean; onSort: (key: ProfileSortKey | null) => void;
  onApply: (change: ProfileGroupEdit["change"], expectedRevision?: number) => Promise<ProfileGroupSnapshot | null>;
  onChanged: () => void; onRefresh: () => Promise<ProfileGroupSnapshot | null>;
}) {
  const {t} = useI18n();
  const [move, setMove] = useState<{profiles: Profile[]; target: string | null} | null>(null);
  return <div className="profileGroupToolbar" aria-label={t("pg.currentScope")}>
    {move && <ProfileGroupMove project={project} data={data} profiles={move.profiles} currentProfiles={currentProfiles} target={move.target} canManage={canManage}
      onApply={onApply} onChanged={onChanged} onRefresh={onRefresh} onClose={() => setMove(null)} />}
    <span className="small muted">{project.name}</span>
    <label className="small">{t("pg.profileSort")}<select aria-label={t("pg.profileSort")} value={sorting ?? "inherit"} onChange={e => onSort(e.target.value === "inherit" ? null : e.target.value as ProfileSortKey)}>
      <option value="inherit">{t("pg.inherit")}</option><option value="manual">{t("pg.manual")}</option><option value="name">{t("col.name")}</option><option value="lastOpened">{t("col.lastOpened")}</option><option value="proxy">{t("col.proxy")}</option><option value="status">{t("col.status")}</option>
    </select></label>
    {canManage && <select aria-label={t("pg.moveSelected")} value="" disabled={disabled || !complete || !selected.length || selected.length > 1000} onChange={e => {
      const id = e.target.value; if (!id) return;
      setMove({profiles: [...selected], target: id === "~ungrouped" ? null : id});
    }}><option value="">{t("pg.moveSelected")}</option><option value="~ungrouped">{t("pg.ungrouped")}</option>{data.groups.map(g => <option key={g.id} value={g.id}>{g.name}</option>)}</select>}
    {!complete && <span className="hint small">{t("pg.stale")}</span>}
    <button className="ghost small" disabled={refreshDisabled} onClick={() => void onRefresh()}>{t("pg.refresh")}</button>
  </div>;
}

/** A forward move is one atomic domain request. Undo returns each original
 *  group with the exact revision from our last successful write; later edits
 *  are never rebased away. Multi-group undo exposes any completed subset. */
function ProfileGroupMove({project, data, profiles, currentProfiles, target, canManage, onApply, onRefresh, onChanged, onClose}: {
  project: Project; data: ProfileGroupSnapshot; profiles: Profile[]; currentProfiles: Profile[]; target: string | null; canManage: boolean;
  onApply: (change: ProfileGroupEdit["change"], expectedRevision?: number) => Promise<ProfileGroupSnapshot | null>;
  onRefresh: () => Promise<ProfileGroupSnapshot | null>; onChanged: () => void; onClose: () => void;
}) {
  const {t} = useI18n(); const {ask, dialog} = useAsk();
  const [before, setBefore] = useState(data), [busy, setBusy] = useState(false), [message, setMessage] = useState("");
  const [receipt, setReceipt] = useState<{revision: number; restored: string[]} | null>(null);
  const members = new Map(before.members.map(m => [m.profile_id, m]));
  const currentById = new Map(currentProfiles.map(p => [p.id, p]));
  const blocked = profiles.filter(p => {
    const now = currentById.get(p.id);
    return !canManage || !now || now.origin !== project.origin || now.project_id !== project.id || !members.has(p.id) || (now.origin !== "local" && !now.permissions.includes("edit_profile"));
  });
  const changed = profiles.filter(p => members.get(p.id)?.group_id !== target);
  const groupName = (id: string | null) => id === null ? t("pg.ungrouped") : data.groups.find(g => g.id === id)?.name ?? t("groups.missing");
  const stale = !!receipt && changed.some(p => !receipt.restored.includes(p.id)) && data.revision !== receipt.revision;
  const close = async () => {
    if (busy) return;
    if (receipt && profiles.some(p => !receipt.restored.includes(p.id) && members.get(p.id)?.group_id !== target)
      && await ask({title: t("pg.closeMove"), detail: t("pg.closeMoveDetail"), confirmLabel: t("ui.close")}) === null) return;
    onClose();
  };
  const modal = useProxyDialog(() => void close());
  const run = async (undo: boolean) => {
    if (busy || blocked.length || !changed.length || (undo && (!receipt || stale))) return;
    if (undo && await ask({title: t("pg.undoMove"), detail: t("pg.undoMoveDetail"), confirmLabel: t("pg.undoMove")}) === null) return;
    setBusy(true); setMessage("");
    try {
      if (!undo) {
        const saved = await onApply({action: "assign", profile_ids: profiles.map(p => p.id), group_id: target}, before.revision);
        if (saved && profiles.every(p => saved.members.some(m => m.profile_id === p.id && m.group_id === target))) {setReceipt({revision: saved.revision, restored: []}); setMessage(t("pg.moveSaved")); onChanged();}
        else setMessage(t("pg.moveFailed"));
        return;
      }
      let revision = receipt!.revision, restored = [...receipt!.restored];
      const originals = new Map<string | null, string[]>();
      for (const profile of changed) if (!restored.includes(profile.id)) {
        const original = members.get(profile.id)!.group_id;
        originals.set(original, [...(originals.get(original) ?? []), profile.id]);
      }
      for (const [group_id, profile_ids] of originals) {
        const saved = await onApply({action: "assign", group_id, profile_ids}, revision);
        if (!saved || !profile_ids.every(id => saved.members.some(m => m.profile_id === id && m.group_id === group_id))) {setMessage(t("pg.undoPartial")); return;}
        revision = saved.revision; restored = [...restored, ...profile_ids]; setReceipt({revision, restored});
      }
      setMessage(t("pg.moveRestored")); onChanged();
    } finally {setBusy(false);}
  };
  return <>{dialog}<div className="scrim" onMouseDown={e => {if (e.target === e.currentTarget) void close();}}><section className="modal profileGroupMove" ref={modal} role="dialog" aria-modal="true" aria-labelledby="group-move-title">
    <header className="modalHead"><h2 id="group-move-title">{t("pg.moveSelected")}</h2><p className="hint">{t("pg.moveDetail", {n: profiles.length, name: groupName(target)})}</p></header>
    <div className="profileGroupMoveBody"><p>{t("pg.moveReview", {n: profiles.length, changes: changed.length, blocked: blocked.length})}</p>
      <div className="profileGroupMoveRows"><table className="grid"><thead><tr><th>{t("col.name")}</th><th>{t("pg.originalGroup")}</th><th>{t("pg.destination")}</th><th>{t("col.status")}</th></tr></thead><tbody>{profiles.map(profile => <tr key={profile.id}>
        <td><strong>{profile.name}</strong><div className="muted small" title={`${profile.origin}:${profile.id}`} aria-label={t("pg.environmentId", {id: `${profile.origin}:${profile.id}`})}>{t("pg.environmentId", {id: profile.id.slice(-8)})}</div></td><td>{members.has(profile.id) ? groupName(members.get(profile.id)!.group_id) : t("pg.groupUnknown")}</td><td>{groupName(target)}</td>
        <td>{t(blocked.includes(profile) ? "pg.moveDenied" : receipt?.restored.includes(profile.id) ? "pg.restored" : members.get(profile.id)?.group_id === target ? "pg.unchanged" : receipt ? "pg.moved" : "pg.ready")}</td>
      </tr>)}</tbody></table></div>
      {message && <p role="status">{message}</p>}{stale && <p className="warn" role="alert">{t("pg.undoStale")}</p>}
    </div><footer className="modalFoot"><button className="ghost" disabled={busy} onClick={() => void close()}>{t("ui.close")}</button><div className="spacer" />
      {(message || stale) && <button disabled={busy} onClick={async () => {setBusy(true); try {const fresh = await onRefresh(); if (fresh) {if (!receipt) setBefore(fresh); setMessage("");}} finally {setBusy(false);}}}>{t("pg.retry")}</button>}
      {receipt && <button disabled={busy || stale || !!blocked.length || changed.every(p => receipt.restored.includes(p.id))} onClick={() => void run(true)}>{t("pg.undoMove")}</button>}
      {!receipt && <button className="primary" disabled={busy || !!blocked.length || !changed.length} onClick={() => void run(false)}>{t(busy ? "pg.moving" : "pg.confirmMove")}</button>}
    </footer>
  </section></div></>;
}
