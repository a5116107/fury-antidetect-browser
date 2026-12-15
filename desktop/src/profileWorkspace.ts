// SPDX-License-Identifier: AGPL-3.0-or-later
import type { Profile, Project } from "./api";
import type { SortState } from "./sort";

export const sameKeys = (a: readonly string[], b: readonly string[]) => a === b || (a.length === b.length && a.every((key, index) => key === b[index]));

export const PROFILE_COLUMNS = ["project", "proxy", "status", "lastOpened", "notes"] as const;
const PROFILE_SORT_KEYS = ["name", "project", "proxy", "status", "lastOpened", "manual"] as const;
export type ProfileColumn = typeof PROFILE_COLUMNS[number];
export type ProfileSortKey = typeof PROFILE_SORT_KEYS[number];
export interface ProfileFilters { query: string; tag: string; stage: string; openOnly: boolean; favoritesOnly: boolean }
export const EMPTY_PROFILE_FILTERS: ProfileFilters = { query: "", tag: "", stage: "", openOnly: false, favoritesOnly: false };
/** IDs and display choices only; shared groups and ranks remain in the store. */
export interface GroupPresentation {
  version: 1; sort: { key: "name" | "created" | "manual"; dir: "asc" | "desc" };
  selected: string | null; collapsed: string[]; treeCollapsed?: string[];
  profileSorts: Record<string, SortState<ProfileSortKey>>;
  recentProfiles: string[];
  recentUsedAt: Record<string, number>;
}
const newGroupPresentation = (): GroupPresentation => ({ version: 1, sort: { key: "name", dir: "asc" }, selected: null, collapsed: [], profileSorts: {}, recentProfiles: [], recentUsedAt: {} });
export type GroupViewPresentation = Omit<GroupPresentation, "recentProfiles" | "recentUsedAt">;
/** A saved layout is not a snapshot of personal activity. */
export const groupViewPreferences = (p: GroupViewPresentation): GroupViewPresentation => ({
  version: p.version, sort: {...p.sort}, selected: p.selected, collapsed: [...p.collapsed],
  treeCollapsed: [...(p.treeCollapsed ?? [])],
  profileSorts: Object.fromEntries(Object.entries(p.profileSorts).map(([key, value]) => [key, {...value}])),
});
export interface ProfileView extends ProfileFilters {
  id: string; name: string; project: Pick<Project, "id" | "origin"> | null;
  columns: ProfileColumn[]; sort: SortState<ProfileSortKey>; grouping?: GroupViewPresentation;
}
export const viewProject = (project: ProfileView["project"]) =>
  project ? { id: project.id, origin: project.origin } : null;
export interface WorkspacePrefs {
  version: 1; favorites: string[]; views: ProfileView[]; columns: ProfileColumn[]; sort: SortState<ProfileSortKey>;
  grouping: GroupPresentation;
}
export const newWorkspacePrefs = (): WorkspacePrefs => ({ version: 1, favorites: [], views: [], columns: ["project", "proxy", "status", "lastOpened"], sort: { key: null, dir: "asc" }, grouping: newGroupPresentation() });
export const profileKey = (p: Pick<Profile, "id" | "origin">) => `${p.origin}:${p.id}`;
export const profileListScope = (operator: string, project: Pick<Project, "id" | "origin"> | null) => JSON.stringify([operator, project?.origin ?? null, project?.id ?? null]);
const bounded = (value: unknown, max: number): value is string => typeof value === "string" && new TextEncoder().encode(value).length <= max;
const profileReferenceValid = (key: unknown): key is string => bounded(key, 160) && /^(local|team|shared):[^\u0000-\u001f\u007f]+$/.test(key);
/** Only a confirmed successful use reaches this operation. No URLs or names. */
export function recordProfileUse(prefs: WorkspacePrefs, profile: Pick<Profile, "id" | "origin">, usedAt: number): WorkspacePrefs {
  const key = profileKey(profile);
  if (!profileReferenceValid(key) || !Number.isSafeInteger(usedAt) || usedAt <= 0) throw new Error("pw.storageInvalid");
  const recentProfiles = [key, ...prefs.grouping.recentProfiles.filter(ref => ref !== key)].slice(0, 50);
  const times = {...prefs.grouping.recentUsedAt, [key]: usedAt};
  return {...prefs, grouping: {...prefs.grouping, recentProfiles,
    recentUsedAt: Object.fromEntries(recentProfiles.filter(ref => times[ref] !== undefined).map(ref => [ref, times[ref]]))}};
}
export const MAX_SAVED_VIEWS = 30;
export const viewNameValid = (name: string) => typeof name === "string" && !!name.trim() && bounded(name.trim(), 80) && !/[\u0000-\u001f\u007f]/.test(name);
export const viewFiltersFit = (filters: ProfileFilters) =>
  bounded(filters.query, 500) && bounded(filters.tag, 160) && bounded(filters.stage, 160);
export function sanitizeWorkspace(raw: unknown, onGroupingRecovery?: () => void): WorkspacePrefs {
  if (!raw || typeof raw !== "object" || (raw as WorkspacePrefs).version !== 1) throw new Error("pw.storageInvalid");
  const x = raw as WorkspacePrefs;
  if (!Array.isArray(x.favorites) || x.favorites.length > 10000 || x.favorites.some(k => !profileReferenceValid(k))) throw new Error("pw.storageInvalid");
  const columns = (v: unknown): ProfileColumn[] => {
    if (!Array.isArray(v) || v.length > PROFILE_COLUMNS.length || v.some(k => !PROFILE_COLUMNS.includes(k))) throw new Error("pw.storageInvalid");
    return [...new Set(v)];
  };
  const sort = (v: WorkspacePrefs["sort"]) => {
    if (!v || (v.key !== null && !PROFILE_SORT_KEYS.includes(v.key)) || !["asc", "desc"].includes(v.dir)) throw new Error("pw.storageInvalid");
    return { key: v.key, dir: v.dir };
  };
  const grouping = (value: unknown, history = true): GroupPresentation | undefined => {
    if (value === undefined) return;
    try {
      if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error();
      const v = value as GroupPresentation;
      const groupKey = (key: unknown): key is string => bounded(key, 300) && /^(local|team):[^\u0000-\u001f\u007f]+$/.test(key);
      if (v.version !== 1 || !v.sort || !["name", "created", "manual"].includes(v.sort.key) || !["asc", "desc"].includes(v.sort.dir)
        || (v.selected !== null && !groupKey(v.selected)) || !Array.isArray(v.collapsed) || v.collapsed.length > 1000 || v.collapsed.some(k => !groupKey(k))
        || (v.treeCollapsed !== undefined && (!Array.isArray(v.treeCollapsed) || v.treeCollapsed.length > 1000 || v.treeCollapsed.some(k => !groupKey(k))))
        || !v.profileSorts || typeof v.profileSorts !== "object" || Array.isArray(v.profileSorts)
        || Object.getPrototypeOf(v.profileSorts) !== Object.prototype
        || Object.keys(v.profileSorts).length > 1000 || Object.keys(v.profileSorts).some(k => !groupKey(k))) throw new Error();
      const recentProfiles = history ? v.recentProfiles ?? [] : [];
      const times = history ? v.recentUsedAt ?? {} : {};
      if (!Array.isArray(recentProfiles) || recentProfiles.length > 50 || recentProfiles.some(k => !profileReferenceValid(k))
        || !times || typeof times !== "object" || Array.isArray(times) || Object.getPrototypeOf(times) !== Object.prototype
        || Object.keys(times).length > 50 || Object.entries(times).some(([key, time]) => !recentProfiles.includes(key) || !Number.isSafeInteger(time) || time <= 0)) throw new Error();
      return { version: 1, sort: { key: v.sort.key, dir: v.sort.dir }, selected: v.selected, collapsed: [...new Set(v.collapsed)],
        treeCollapsed: [...new Set(v.treeCollapsed ?? [])],
        profileSorts: Object.fromEntries(Object.entries(v.profileSorts).map(([k, value]) => [k, sort(value)])), recentProfiles: [...new Set(recentProfiles)], recentUsedAt: {...times} };
    } catch {
      onGroupingRecovery?.();
      return;
    }
  };
  if (!Array.isArray(x.views) || x.views.length > MAX_SAVED_VIEWS) throw new Error("pw.storageInvalid");
  const ids = new Set<string>(), names = new Set<string>();
  const views = x.views.map(v => {
    if (!v || !bounded(v.id, 80) || !v.id || ids.has(v.id) || !viewNameValid(v.name) || names.has(v.name.trim().toLowerCase())
      || !viewFiltersFit(v) || typeof v.openOnly !== "boolean" || typeof v.favoritesOnly !== "boolean"
      || (v.project !== null && (!v.project || !bounded(v.project.id, 128) || !["local", "team"].includes(v.project.origin)))) throw new Error("pw.storageInvalid");
    ids.add(v.id); names.add(v.name.trim().toLowerCase());
    // A damaged layout, like a legacy view, leaves the current groups alone.
    const layout = grouping(v.grouping, false);
    return { id: v.id, name: v.name.trim(), query: v.query, tag: v.tag, stage: v.stage, openOnly: v.openOnly, favoritesOnly: v.favoritesOnly,
      project: viewProject(v.project), columns: columns(v.columns), sort: sort(v.sort), ...(layout && { grouping: groupViewPreferences(layout) }) };
  });
  return { version: 1, favorites: [...new Set(x.favorites)], views, columns: columns(x.columns), sort: sort(x.sort), grouping: grouping(x.grouping) ?? newGroupPresentation() };
}
export function matchingProfiles(profiles: readonly Profile[], filters: ProfileFilters, favorites: ReadonlySet<string>): Profile[] {
  const q = filters.query.trim().toLocaleLowerCase();
  return profiles.filter(p => (!q || [p.name, p.persona_id, p.proxy?.display ?? "", p.proxy_pool_name ?? "", p.notes ?? "", ...p.tags].join(" ").toLocaleLowerCase().includes(q))
    && (!filters.tag || (filters.tag === "\u0000none" ? !p.tags.length : p.tags.includes(filters.tag)))
    && (!filters.stage || (filters.stage === "\u0000none" ? !p.status?.trim() : p.status?.trim().toLocaleLowerCase() === filters.stage))
    && (!filters.openOnly || p.running || !!p.lock)
    && (!filters.favoritesOnly || favorites.has(profileKey(p))));
}

export interface MetadataSnapshot { status: string; tags: string[]; notes: string }
export type MetadataChanges = Partial<MetadataSnapshot>;
export const metadataOf = (p: Pick<Profile, "status" | "tags" | "notes">): MetadataSnapshot => ({ status: p.status ?? "", tags: [...p.tags], notes: p.notes ?? "" });
export const sameMetadata = (a: MetadataSnapshot, b: MetadataSnapshot) => a.status === b.status && a.notes === b.notes && JSON.stringify(a.tags) === JSON.stringify(b.tags);
export function applyMetadata(before: MetadataSnapshot, changes: MetadataChanges): MetadataSnapshot {
  return { status: changes.status?.trim() ?? before.status, tags: changes.tags ? [...new Set(changes.tags.map(t => t.trim()))] : [...before.tags], notes: changes.notes ?? before.notes };
}
export function metadataValid(changes: MetadataChanges): boolean {
  return Object.keys(changes).length > 0 && Object.keys(changes).every(k => ["status", "tags", "notes"].includes(k))
    && (changes.status === undefined || (bounded(changes.status.trim(), 80) && !/[\u0000-\u001f\u007f]/.test(changes.status)))
    && (changes.notes === undefined || (bounded(changes.notes, 8192) && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(changes.notes)))
    && (changes.tags === undefined || (changes.tags.length <= 50 && changes.tags.every(t => !!t.trim() && bounded(t.trim(), 80) && !/[\u0000-\u001f\u007f]/.test(t))));
}
