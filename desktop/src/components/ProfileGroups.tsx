// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { Profile, ProfileGroupEdit, ProfileGroupSnapshot, Project } from "../api";
import { groupRef, orderedGroupNodes, type GroupNode } from "../profileGroups";
import type { GroupPresentation, ProfileSortKey } from "../profileWorkspace";
import { useI18n, type Key } from "../i18n";
import { useAsk } from "./Ask";
import { useRowWindow } from "../useRowWindow";
import { useProxyDialog } from "../proxyDialog";

export function ProfileGroupNavigation({ project, data, error, loading, saving, prefs, canManage, onChange, onSelect, onApply, onRefresh, onDraftChange }: {
  project: Project; data: ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean;
  prefs: Pick<GroupPresentation, "sort" | "selected" | "treeCollapsed">; canManage: boolean;
  onChange: (change: (current: GroupPresentation) => GroupPresentation) => void;
  onSelect: (ref: string | null) => void; onApply: (change: ProfileGroupEdit["change"], expectedRevision?: number) => Promise<ProfileGroupSnapshot | null>; onRefresh: () => Promise<ProfileGroupSnapshot | null>;
  onDraftChange: (dirty: boolean) => void;
}) {
  const { t, say } = useI18n(); const { ask, dialog } = useAsk();
  type Draft = {kind: "create" | "rename" | "move"; id: string | null; name: string; parent_id: string | null; revision: number};
  const [draft, setDraft] = useState<Draft | null>(null), [menu, setMenu] = useState<string | null>(null);
  useEffect(() => {onDraftChange(draft !== null); return () => onDraftChange(false);}, [draft]);
  const nodes = useMemo(() => data ? orderedGroupNodes(data, prefs) : [], [data, prefs.sort.key, prefs.sort.dir]);
  const roots = useMemo(() => nodes.filter(node => node.depth === 0), [nodes]);
  const ungrouped = useMemo(() => data?.members.reduce((count, member) => member.group_id === null ? count + 1 : count, 0), [data]);
  const rawCode = error as {code?: string; body?: {detail?: string; message?: string}} | null;
  const code = rawCode?.code ?? rawCode?.body?.detail ?? rawCode?.body?.message;
  const message = typeof code === "string" && code.startsWith("groups.") ? t(code as Key) : error ? say(error) : "";
  const stale = !!draft && data?.revision !== draft.revision;
  const actionsDisabled = saving || loading || !!draft || !!error;
  const navId = useId();
  const actionId = (id?: string) => id ? `${navId}-actions-${id}` : `${navId}-new`;
  const allGroups = useRef<HTMLButtonElement>(null);
  const draftOpener = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (draft || !draftOpener.current) return;
    // Moving a group can replace its button or hide it in a collapsed branch.
    const button = document.getElementById(draftOpener.current);
    draftOpener.current = null;
    if (document.activeElement === document.body) {
      (button?.matches(":enabled") ? button : allGroups.current)?.focus();
    }
  }, [draft]);
  const dismissMenu = (event: KeyboardEvent<HTMLElement>) => {
    if (!menu || event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    document.getElementById(actionId(menu))?.focus();
    setMenu(null);
  };
  const openDraft = (kind: Draft["kind"], node?: GroupNode) => {
    if (!data) return;
    draftOpener.current = actionId(node?.id);
    setMenu(null);
    setDraft({kind, id: kind === "create" ? null : node?.id ?? null, name: kind === "create" ? "" : node?.name ?? "",
      parent_id: kind === "create" ? node?.id ?? null : node?.parent_id ?? null, revision: data.revision});
  };
  const origin = draft?.kind === "move" ? nodes.find(n => n.id === draft.id) : null;
  const height = origin ? nodes.reduce((max, n) => n.ancestors.includes(origin.id) ? Math.max(max, n.depth - origin.depth) : max, 0) : 0;
  const targets = !draft || draft.kind === "rename" ? [] : nodes.filter(node => {
    if (node.id === draft.id || draft.id && node.ancestors.includes(draft.id)) return false;
    return node.depth + 1 + height < 5;
  });
  const tree = (siblings: GroupNode[]): ReactNode => <ul className="profileGroupTree">
    {siblings.map(node => {
      const ref = groupRef(project, node.id), hasChildren = node.children.length > 0;
      const expanded = !(prefs.treeCollapsed ?? []).includes(ref);
      const active = prefs.selected === ref;
      const open = canManage && menu === node.id;
      return <li key={node.id}>
        <div className="profileGroupNavRow">
          {hasChildren ? <button className="ghost small profileGroupBranch" aria-expanded={expanded} aria-label={t(expanded ? "pg.collapseTree" : "pg.expandTree", {name: node.name})} onClick={() => onChange(current => ({...current, treeCollapsed: expanded ? [...(current.treeCollapsed ?? []), ref] : (current.treeCollapsed ?? []).filter(key => key !== ref)}))}>{expanded ? "−" : "+"}</button> : <span className="profileGroupBranch" aria-hidden="true" />}
          <button className={`nav profileGroupLink${active ? " active" : ""}`} aria-current={active ? "page" : undefined} title={node.path} onClick={() => onSelect(ref)}>
            <span className="ellipsis">{node.name}</span><span className="count" title={t("pg.subtreeCount", {n: node.subtreeCount})}>{node.subtreeCount}</span>
          </button>
          {canManage && <button id={actionId(node.id)} className="ghost small" aria-label={t("pg.actions", {name: node.name})}
            aria-expanded={open} aria-controls={open ? navId : undefined} onKeyDown={open ? dismissMenu : undefined}
            onClick={() => setMenu(open ? null : node.id)}>···</button>}
        </div>
        {open && <div id={navId} className="profileGroupMenu" onKeyDown={dismissMenu}>
          <button className="ghost small" disabled={actionsDisabled || node.depth >= 4} onClick={() => openDraft("create", node)}>{t("pg.createChild")}</button>
          <button className="ghost small" disabled={actionsDisabled} onClick={() => openDraft("rename", node)}>{t("pg.rename")}</button>
          <button className="ghost small" disabled={actionsDisabled} onClick={() => openDraft("move", node)}>{t("pg.moveGroup")}</button>
          <button className="ghost small danger" disabled={actionsDisabled} onClick={async () => {
            if (await ask({title: t("pg.delete"), detail: t("pg.deleteTreeDetail", {name: node.path, n: node.profile_count, children: node.children.length}), confirmLabel: t("ui.delete"), danger: true}) === null) return;
            if (await onApply({action: "delete", id: node.id}, data!.revision)) {
              setMenu(null);
              if (active) onSelect(null);
              if (document.activeElement === document.body) allGroups.current?.focus();
            }
          }}>{t("pg.delete")}</button>
        </div>}
        {hasChildren && expanded && tree(node.children)}
      </li>;
    })}
  </ul>;
  return <section className="profileGroupNav" aria-label={t("pg.title")} aria-busy={loading || saving}>
    {dialog}
    <div className="profileGroupNavTitle"><span>{t("pg.title")}</span>
      {canManage && <button id={actionId()} className="ghost small" disabled={actionsDisabled || !data} aria-label={t("pg.create")} onClick={() => openDraft("create")}>+</button>}
    </div>
    {draft && <form className="profileGroupDraft" aria-label={t(draft.kind === "move" ? "pg.moveGroup" : draft.kind === "rename" ? "pg.rename" : "pg.create")} onSubmit={async e => {
      e.preventDefault(); if (!canManage || !draft.name.trim() || stale) return;
      if (draft.kind === "move" && await ask({title: t("pg.moveGroup"), detail: t("pg.moveGroupDetail", {name: origin?.path ?? draft.name, parent: nodes.find(n => n.id === draft.parent_id)?.path ?? t("pg.topLevel")}), confirmLabel: t("pg.confirmGroupMove")}) === null) return;
      const change: ProfileGroupEdit["change"] = draft.kind === "rename" ? {action: "rename", id: draft.id!, name: draft.name} : draft.kind === "move" ? {action: "move_group", id: draft.id!, parent_id: draft.parent_id} : {action: "create", name: draft.name, parent_id: draft.parent_id};
      const saved = await onApply(change, draft.revision);
      if (saved) {if (draft.parent_id) onChange(current => ({...current, treeCollapsed: (current.treeCollapsed ?? []).filter(key => key !== groupRef(project, draft.parent_id))})); setDraft(null);}
    }}>
      <label className="small">{t("pg.name")}<input autoFocus aria-label={t("pg.name")} value={draft.name} readOnly={draft.kind === "move"} disabled={saving || !canManage} onChange={e => setDraft({...draft, name: e.target.value})} /></label>
      {draft.kind !== "rename" && <label className="small">{t("pg.parentGroup")}<select aria-label={t("pg.parentGroup")} value={draft.parent_id ?? ""} disabled={saving || !canManage} onChange={e => setDraft({...draft, parent_id: e.target.value || null})}>
        <option value="">{t("pg.topLevel")}</option>{targets.map(node => <option key={node.id} value={node.id}>{node.path}</option>)}
      </select></label>}
      <p className="hint small">{t("pg.treeHint")}</p>
      {stale && <div className="profileGroupError" role="alert" aria-label={t("groups.changed")}><span>{t("groups.changed")}</span><button type="button" className="ghost small" disabled={saving || loading} onClick={async () => {const fresh = await onRefresh(); if (fresh && draft) setDraft({...draft, revision: fresh.revision});}}>{t("pg.reviewTree")}</button></div>}
      <div className="row"><button className="primary small" disabled={!canManage || saving || loading || !draft.name.trim() || !!error || stale}>{t(draft.kind === "move" ? "pg.reviewGroupMove" : "ui.save")}</button><button type="button" className="ghost small" disabled={saving} onClick={() => setDraft(null)}>{t("ui.cancel")}</button></div>
    </form>}
    {message && <div className="profileGroupError" role="alert" aria-label={message}><span>{message}</span><button className="ghost small" disabled={saving || loading} onClick={() => void onRefresh()}>{t("pg.retry")}</button></div>}
    {!data ? <p className="muted small">{t(loading ? "pg.loading" : "pg.noData")}</p> : <>
      <button ref={allGroups} className={`nav profileGroupLink${prefs.selected === null ? " active" : ""}`} onClick={() => onSelect(null)}><span>{t("pg.all")}</span><span className="count">{data.members.length}</span></button>
      {tree(roots)}
      <button className={`nav profileGroupLink${prefs.selected === groupRef(project, null) ? " active" : ""}`} onClick={() => onSelect(groupRef(project, null))}><span>{t("pg.ungrouped")}</span><span className="count">{ungrouped}</span></button>
      <label className="profileGroupSort small">{t("pg.groupSort")}<select aria-label={t("pg.groupSort")} value={`${prefs.sort.key}:${prefs.sort.dir}`} onChange={e => {
        const [key, dir] = e.target.value.split(":"); onChange(current => ({...current, sort: {key: key as GroupPresentation["sort"]["key"], dir: dir as "asc" | "desc"}}));
      }}>
        <option value="name:asc">{t("pg.nameAsc")}</option><option value="name:desc">{t("pg.nameDesc")}</option>
        <option value="created:asc">{t("pg.createdAsc")}</option><option value="created:desc">{t("pg.createdDesc")}</option><option value="manual:asc">{t("pg.manual")}</option><option value="manual:desc">{t("pg.manualReverse")}</option>
      </select></label>
    </>}
  </section>;
}

export function ProfileGroupToolbar({ project, data, selected, currentProfiles, sorting, canManage, disabled, refreshDisabled, complete, onSort, onApply, onChanged, onRefresh }: {
  project: Project; data: ProfileGroupSnapshot; selected: Profile[]; currentProfiles: Profile[]; sorting: ProfileSortKey | null;
  canManage: boolean; disabled: boolean; refreshDisabled: boolean; complete: boolean; onSort: (key: ProfileSortKey | null) => void;
  onApply: (change: ProfileGroupEdit["change"], expectedRevision?: number) => Promise<ProfileGroupSnapshot | null>;
  onChanged: () => void; onRefresh: () => Promise<ProfileGroupSnapshot | null>;
}) {
  const {t} = useI18n();
  const [move, setMove] = useState<{profiles: Profile[]; target: string | null} | null>(null);
  const destinations = useMemo(() => canManage && orderedGroupNodes(data).map(g => <option key={g.id} value={g.id}>{g.path}</option>), [data, canManage]);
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
    }}><option value="">{t("pg.moveSelected")}</option><option value="~ungrouped">{t("pg.ungrouped")}</option>{destinations}</select>}
    {!complete && <span className="hint small">{t("pg.stale")}</span>}
    <button className="ghost small" disabled={refreshDisabled} onClick={() => void onRefresh()}>{t("pg.refresh")}</button>
  </div>;
}

function confirmsMove(saved: ProfileGroupSnapshot, ids: string[], target: string | null) {
  const assigned = new Set(saved.members.filter(m => m.group_id === target).map(m => m.profile_id));
  return ids.every(id => assigned.has(id));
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
  const [receipt, setReceipt] = useState<{revision: number; restored: Set<string>} | null>(null);
  const members = useMemo(() => new Map(before.members.map(m => [m.profile_id, m])), [before]);
  const currentById = useMemo(() => new Map(currentProfiles.map(p => [p.id, p])), [currentProfiles]);
  const blocked = useMemo(() => new Set(profiles.filter(p => {
    const now = currentById.get(p.id);
    return !canManage || !now || now.origin !== project.origin || now.project_id !== project.id || !members.has(p.id) || (now.origin !== "local" && !now.permissions.includes("edit_profile"));
  })), [profiles, currentById, canManage, project.id, members]);
  const changed = useMemo(() => profiles.filter(p => members.get(p.id)?.group_id !== target), [profiles, members, target]);
  const paths = useMemo(() => new Map(orderedGroupNodes(data).map(g => [g.id, g.path])), [data]);
  const groupName = (id: string | null) => id === null ? t("pg.ungrouped") : paths.get(id) ?? t("groups.missing");
  const destination = groupName(target);
  const {tableRef, windowed, range, rowHeight} = useRowWindow(profiles.length, {
    from: 80, buffer: 8, estimate: 74, selector: "tr[data-move-row]",
  });
  const start = windowed ? range.start : 0;
  const end = windowed ? range.end : profiles.length;
  const pendingUndo = !!receipt && changed.some(p => !receipt.restored.has(p.id));
  const stale = pendingUndo && data.revision !== receipt.revision;
  const close = async () => {
    if (busy) return;
    if (pendingUndo
      && await ask({title: t("pg.closeMove"), detail: t("pg.closeMoveDetail"), confirmLabel: t("ui.close")}) === null) return;
    onClose();
  };
  const modal = useProxyDialog(() => void close());
  const run = async (undo: boolean) => {
    if (busy || blocked.size || !changed.length || (undo && (!receipt || stale))) return;
    if (undo && await ask({title: t("pg.undoMove"), detail: t("pg.undoMoveDetail"), confirmLabel: t("pg.undoMove")}) === null) return;
    setBusy(true); setMessage("");
    try {
      if (!undo) {
        const profile_ids = profiles.map(p => p.id);
        const saved = await onApply({action: "assign", profile_ids, group_id: target}, before.revision);
        if (saved && confirmsMove(saved, profile_ids, target)) {setReceipt({revision: saved.revision, restored: new Set()}); setMessage(t("pg.moveSaved")); onChanged();}
        else setMessage(t("pg.moveFailed"));
        return;
      }
      let revision = receipt!.revision, restored = receipt!.restored;
      const originals = new Map<string | null, string[]>();
      for (const profile of changed) if (!restored.has(profile.id)) {
        const original = members.get(profile.id)!.group_id;
        const ids = originals.get(original);
        if (ids) ids.push(profile.id); else originals.set(original, [profile.id]);
      }
      for (const [group_id, profile_ids] of originals) {
        const saved = await onApply({action: "assign", group_id, profile_ids}, revision);
        if (!saved || !confirmsMove(saved, profile_ids, group_id)) {setMessage(t("pg.undoPartial")); return;}
        revision = saved.revision; restored = new Set([...restored, ...profile_ids]); setReceipt({revision, restored});
      }
      setMessage(t("pg.moveRestored")); onChanged();
    } finally {setBusy(false);}
  };
  return <>{dialog}<div className="scrim" onMouseDown={e => {if (e.target === e.currentTarget) void close();}}><section className="modal profileGroupMove" ref={modal} role="dialog" aria-modal="true" aria-labelledby="group-move-title">
    <header className="modalHead"><h2 id="group-move-title">{t("pg.moveSelected")}</h2><p className="hint">{t("pg.moveDetail", {n: profiles.length, name: destination})}</p></header>
    <div className="profileGroupMoveBody"><p>{t("pg.moveReview", {n: profiles.length, changes: changed.length, blocked: blocked.size})}</p>
      <div className="profileGroupMoveRows" tabIndex={windowed ? 0 : undefined} role="region" aria-label={t("pg.moveSelected")}><table ref={tableRef} className="grid" aria-rowcount={profiles.length + 1}><thead><tr><th>{t("col.name")}</th><th>{t("pg.originalGroup")}</th><th>{t("pg.destination")}</th><th>{t("col.status")}</th></tr></thead><tbody>
        {start > 0 && <tr aria-hidden="true"><td colSpan={4} style={{height: start * rowHeight, padding: 0, border: 0}} /></tr>}
        {profiles.slice(start, end).map((profile, index) => <tr key={profile.id} data-move-row aria-rowindex={start + index + 2}>
        <td><strong>{profile.name}</strong><div className="muted small" title={`${profile.origin}:${profile.id}`} aria-label={t("pg.environmentId", {id: `${profile.origin}:${profile.id}`})}>{t("pg.environmentId", {id: profile.id.slice(-8)})}</div></td><td>{members.has(profile.id) ? groupName(members.get(profile.id)!.group_id) : t("pg.groupUnknown")}</td><td>{destination}</td>
        <td>{t(blocked.has(profile) ? "pg.moveDenied" : receipt?.restored.has(profile.id) ? "pg.restored" : members.get(profile.id)?.group_id === target ? "pg.unchanged" : receipt ? "pg.moved" : "pg.ready")}</td>
      </tr>)}
        {end < profiles.length && <tr aria-hidden="true"><td colSpan={4} style={{height: (profiles.length - end) * rowHeight, padding: 0, border: 0}} /></tr>}
      </tbody></table></div>
      {message && <p role="status">{message}</p>}{stale && <p className="warn" role="alert">{t("pg.undoStale")}</p>}
    </div><footer className="modalFoot"><button className="ghost" disabled={busy} onClick={() => void close()}>{t("ui.close")}</button><div className="spacer" />
      {(message || stale) && <button disabled={busy} onClick={async () => {setBusy(true); try {const fresh = await onRefresh(); if (fresh) {if (!receipt) setBefore(fresh); setMessage("");}} finally {setBusy(false);}}}>{t("pg.retry")}</button>}
      {receipt && <button disabled={busy || stale || !!blocked.size || !pendingUndo} onClick={() => void run(true)}>{t("pg.undoMove")}</button>}
      {!receipt && <button className="primary" disabled={busy || !!blocked.size || !changed.length} onClick={() => void run(false)}>{t(busy ? "pg.moving" : "pg.confirmMove")}</button>}
    </footer>
  </section></div></>;
}
