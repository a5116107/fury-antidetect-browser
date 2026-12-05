// SPDX-License-Identifier: AGPL-3.0-or-later
import type { Profile, ProfileGroupSnapshot, Project } from "./api";
import type { GroupPresentation, ProfileSortKey } from "./profileWorkspace";
import type { SortState } from "./sort";

export const groupRef = (project: Project, id: string | null) => `${project.origin}:${project.id}:${id ?? "~ungrouped"}`;
export interface ProfileSection {
  id: string | null;
  ref: string;
  name: string;
  total: number;
  profiles: Profile[];
  collapsed: boolean;
  sort?: SortState<ProfileSortKey>;
}

/** A response is tied to a specific project/source. A partial or raced list
 *  never supplies safe neighbours for a shared reorder operation. */
export function completeGroupScope(project: Project, data: ProfileGroupSnapshot, rows: readonly Profile[]): boolean {
  const actual = new Set(rows.filter(p => p.origin === project.origin && p.project_id === project.id).map(p => p.id));
  const members = new Set(data.members.map(m => m.profile_id));
  const groups = new Set(data.groups.map(g => g.id));
  return actual.size === rows.length && actual.size === data.members.length
    && members.size === data.members.length && groups.size === data.groups.length
    && data.members.every(m => actual.has(m.profile_id) && (m.group_id === null || groups.has(m.group_id)));
}

export function profileSections(project: Project, data: ProfileGroupSnapshot, rows: readonly Profile[], prefs: GroupPresentation): ProfileSection[] {
  const groups = [...data.groups];
  const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  groups.sort((a, b) => {
    let compared = 0;
    if (prefs.sort.key === "name") compared = collator.compare(a.name, b.name);
    if (prefs.sort.key === "created") {
      const x = Date.parse(a.created_at), y = Date.parse(b.created_at);
      if (!Number.isFinite(x) && Number.isFinite(y)) return 1;
      if (Number.isFinite(x) && !Number.isFinite(y)) return -1;
      if (Number.isFinite(x) && Number.isFinite(y)) compared = x - y;
    }
    if (prefs.sort.key === "manual") compared = a.rank - b.rank;
    return compared * (prefs.sort.dir === "asc" ? 1 : -1) || a.rank - b.rank || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  });
  const sections: ProfileSection[] = [...groups.map(g => ({
    id: g.id, ref: groupRef(project, g.id), name: g.name, total: g.profile_count,
    profiles: [] as Profile[], collapsed: prefs.collapsed.includes(groupRef(project, g.id)), sort: prefs.profileSorts[groupRef(project, g.id)],
  })), { id: null, ref: groupRef(project, null), name: "", total: data.members.filter(m => m.group_id === null).length,
    profiles: [], collapsed: prefs.collapsed.includes(groupRef(project, null)), sort: prefs.profileSorts[groupRef(project, null)] }];
  const byId = new Map(sections.map(s => [s.id, s]));
  const members = new Map(data.members.map(m => [m.profile_id, m.group_id]));
  for (const row of rows) {
    if (row.origin !== project.origin || row.project_id !== project.id || !members.has(row.id)) continue;
    const section = byId.get(members.get(row.id)!);
    if (section) section.profiles.push(row);
  }
  return sections;
}

/** Return neighbours in the full manual sequence, not the filtered DOM. */
export function adjacentMove(ids: readonly string[], id: string, direction: -1 | 1): { previous_id: string | null; next_id: string | null } | null {
  const at = ids.indexOf(id), next = at + direction;
  if (at < 0 || next < 0 || next >= ids.length) return null;
  const rest = ids.filter(key => key !== id);
  return { previous_id: rest[next - 1] ?? null, next_id: rest[next] ?? null };
}
