// SPDX-License-Identifier: AGPL-3.0-or-later
import type { Origin, Profile } from "./api";
import type { SortState } from "./sort";

export const PROFILE_COLUMNS = ["project", "proxy", "status", "lastOpened", "notes"] as const;
export const PROFILE_SORT_KEYS = ["name", "project", "proxy", "status", "lastOpened"] as const;
export type ProfileColumn = typeof PROFILE_COLUMNS[number];
export type ProfileSortKey = typeof PROFILE_SORT_KEYS[number];
export interface ProfileFilters { query: string; tag: string; stage: string; openOnly: boolean; favoritesOnly: boolean }
export const EMPTY_PROFILE_FILTERS: ProfileFilters = { query: "", tag: "", stage: "", openOnly: false, favoritesOnly: false };
export interface ProfileView extends ProfileFilters {
  id: string; name: string; project: { id: string; origin: Origin } | null;
  columns: ProfileColumn[]; sort: SortState<ProfileSortKey>;
}
export interface WorkspacePrefs {
  version: 1; favorites: string[]; views: ProfileView[]; columns: ProfileColumn[]; sort: SortState<ProfileSortKey>;
}
export const newWorkspacePrefs = (): WorkspacePrefs => ({ version: 1, favorites: [], views: [], columns: ["project", "proxy", "status", "lastOpened"], sort: { key: null, dir: "asc" } });
export const profileKey = (p: Pick<Profile, "id" | "origin">) => `${p.origin}:${p.id}`;
const bounded = (value: unknown, max: number): value is string => typeof value === "string" && new TextEncoder().encode(value).length <= max;
export const viewNameValid = (name: string) => typeof name === "string" && !!name.trim() && bounded(name.trim(), 80) && !/[\u0000-\u001f\u007f]/.test(name);
export function sanitizeWorkspace(raw: unknown): WorkspacePrefs {
  const base = newWorkspacePrefs();
  if (!raw || typeof raw !== "object" || (raw as WorkspacePrefs).version !== 1) throw new Error("pw.storageInvalid");
  const x = raw as WorkspacePrefs;
  if (!Array.isArray(x.favorites) || x.favorites.length > 10000 || x.favorites.some(k => !bounded(k, 160) || !/^(local|team|shared):[^\u0000-\u001f]+$/.test(k))) throw new Error("pw.storageInvalid");
  const columns = (v: unknown): ProfileColumn[] => {
    if (!Array.isArray(v) || v.length > PROFILE_COLUMNS.length || v.some(k => !PROFILE_COLUMNS.includes(k))) throw new Error("pw.storageInvalid");
    return [...new Set(v)];
  };
  const sort = (v: WorkspacePrefs["sort"]) => {
    if (!v || (v.key !== null && !PROFILE_SORT_KEYS.includes(v.key)) || !["asc", "desc"].includes(v.dir)) throw new Error("pw.storageInvalid");
    return { key: v.key, dir: v.dir };
  };
  if (!Array.isArray(x.views) || x.views.length > 30) throw new Error("pw.storageInvalid");
  const ids = new Set<string>(), names = new Set<string>();
  const views = x.views.map(v => {
    if (!v || !bounded(v.id, 80) || !v.id || ids.has(v.id) || !viewNameValid(v.name) || names.has(v.name.trim().toLowerCase())
      || !bounded(v.query, 500) || !bounded(v.tag, 160) || !bounded(v.stage, 160) || typeof v.openOnly !== "boolean" || typeof v.favoritesOnly !== "boolean"
      || (v.project !== null && (!v.project || !bounded(v.project.id, 128) || !["local", "team"].includes(v.project.origin)))) throw new Error("pw.storageInvalid");
    ids.add(v.id); names.add(v.name.trim().toLowerCase());
    return { id: v.id, name: v.name.trim(), query: v.query, tag: v.tag, stage: v.stage, openOnly: v.openOnly, favoritesOnly: v.favoritesOnly,
      project: v.project, columns: columns(v.columns), sort: sort(v.sort) };
  });
  return { ...base, favorites: [...new Set(x.favorites)], views, columns: columns(x.columns), sort: sort(x.sort) };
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
