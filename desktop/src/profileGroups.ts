// SPDX-License-Identifier: AGPL-3.0-or-later
import type { Profile, ProfileGroupEdit, ProfileGroupSnapshot, Project } from "./api";
import type { GroupPresentation, GroupViewPresentation, ProfileSortKey, WorkspacePrefs } from "./profileWorkspace";
import type { SortState } from "./sort";

export type GroupScope = Pick<Project, "origin" | "name"> & {id: string | null};
export const groupRef = (project: GroupScope, id: string | null) => `${project.origin}:${project.id ?? "~root"}:${id ?? "~ungrouped"}`;
/** Only call after a successful exact-scope group read. Missing profile rows
 *  are not deletion evidence, so favorites and activity references stay put. */
export function reconcileWorkspaceGroups(prefs: WorkspacePrefs, project: GroupScope, data: ProfileGroupSnapshot): WorkspacePrefs {
  const prefix = `${project.origin}:${project.id ?? "~root"}:`;
  const valid = new Set([groupRef(project, null), groupRef(project, "~project"), ...data.groups.map(g => groupRef(project, g.id))]);
  const keep = (ref: string) => !ref.startsWith(prefix) || valid.has(ref);
  const repair = <T extends GroupViewPresentation>(p: T): T => {
    const selected = p.selected && !keep(p.selected) ? null : p.selected;
    const collapsed = p.collapsed.filter(keep), treeCollapsed = p.treeCollapsed?.filter(keep), sorts = Object.entries(p.profileSorts).filter(([ref]) => keep(ref));
    return selected === p.selected && collapsed.length === p.collapsed.length && treeCollapsed?.length === p.treeCollapsed?.length && sorts.length === Object.keys(p.profileSorts).length ? p
      : {...p, selected, collapsed, treeCollapsed, profileSorts: Object.fromEntries(sorts)};
  };
  const grouping = repair(prefs.grouping);
  const views = prefs.views.map(v => {
    if (!v.grouping) return v;
    const grouping = repair(v.grouping);
    return grouping === v.grouping ? v : {...v, grouping};
  });
  return grouping === prefs.grouping && views.every((v, i) => v === prefs.views[i]) ? prefs : {...prefs, grouping, views};
}
export interface ProfileSection {
  id: string | null;
  ref: string;
  name: string;
  total: number;
  profiles: Profile[];
  collapsed: boolean;
  sort?: SortState<ProfileSortKey>;
  projectHeader?: boolean;
  origin?: Project["origin"];
  unavailable?: boolean;
  parentId?: string | null;
  path?: string;
  ancestors?: string[];
}

/** A response is tied to a specific project/source. A partial or raced list
 *  never supplies safe neighbours for a shared reorder operation. */
export function completeGroupScope(project: GroupScope, data: ProfileGroupSnapshot, rows: readonly Profile[]): boolean {
  const actual = new Set(rows.filter(p => p.origin === project.origin && p.project_id === project.id).map(p => p.id));
  const members = new Set(data.members.map(m => m.profile_id));
  const groups = new Set(data.groups.map(g => g.id));
  return actual.size === rows.length && actual.size === data.members.length
    && members.size === data.members.length && groups.size === data.groups.length
    && data.members.every(m => actual.has(m.profile_id) && (m.group_id === null || groups.has(m.group_id)))
    && orderedGroupNodes(data).length === data.groups.length;
}

export type GroupNode = ProfileGroupSnapshot["groups"][number] & {
  depth: number; path: string; ancestors: string[]; children: GroupNode[]; subtreeCount: number;
};
/** One sibling sort and one depth-first projection for navigation, selectors,
 *  table sections and ordering. A malformed tree is not guessed as flat. */
export function orderedGroupNodes(data: ProfileGroupSnapshot, prefs?: Pick<GroupPresentation, "sort">): GroupNode[] {
  const groups = [...data.groups];
  const order = prefs?.sort ?? {key: "manual", dir: "asc"};
  const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
  groups.sort((a, b) => {
    let compared = 0;
    if (order.key === "name") compared = collator.compare(a.name, b.name);
    if (order.key === "created") {
      const x = Date.parse(a.created_at), y = Date.parse(b.created_at);
      if (!Number.isFinite(x) && Number.isFinite(y)) return 1;
      if (Number.isFinite(x) && !Number.isFinite(y)) return -1;
      if (Number.isFinite(x) && Number.isFinite(y)) compared = x - y;
    }
    if (order.key === "manual") compared = a.rank - b.rank;
    return compared * (order.dir === "asc" ? 1 : -1) || a.rank - b.rank || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  });
  const children = new Map<string | null, typeof groups>();
  for (const group of groups) {
    const parent = group.parent_id ?? null, siblings = children.get(parent);
    if (siblings) siblings.push(group);
    else children.set(parent, [group]);
  }
  const nodes: GroupNode[] = [], seen = new Set<string>();
  const visit = (parent: GroupNode | null, ancestors: string[]) => {
    if (ancestors.length >= 5) return;
    for (const group of children.get(parent?.id ?? null) ?? []) {
      if (seen.has(group.id)) return;
      seen.add(group.id);
      const node: GroupNode = {...group, depth: ancestors.length, ancestors,
        path: parent ? `${parent.path} / ${group.name}` : group.name, children: [], subtreeCount: group.profile_count};
      nodes.push(node);
      visit(node, [...ancestors, group.id]);
      if (parent) {
        parent.children.push(node);
        parent.subtreeCount += node.subtreeCount;
      }
    }
  };
  visit(null, []);
  return nodes.length === groups.length ? nodes : [];
}

export function profileSections(project: GroupScope, data: ProfileGroupSnapshot, rows: readonly Profile[], prefs: GroupPresentation): ProfileSection[] {
  const groups = orderedGroupNodes(data, prefs);
  const sections: ProfileSection[] = [...groups.map(g => ({
    id: g.id, ref: groupRef(project, g.id), name: g.name, total: g.profile_count,
    parentId: g.parent_id ?? null, path: g.path, ancestors: g.ancestors,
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

/** A master view is partitioned by source/project, not a second inventory.
 *  Missing metadata never relabels an unknown member as "ungrouped". */
export function overviewSections(scopes: {project: GroupScope; data: ProfileGroupSnapshot | null; error?: unknown}[], allRows: readonly Profile[], matches: readonly Profile[], prefs: GroupPresentation): ProfileSection[] {
  const collator = new Intl.Collator(undefined, {numeric: true, sensitivity: "base"});
  return [...scopes].sort((a, b) => (a.project.origin === b.project.origin ? 0 : a.project.origin === "team" ? -1 : 1)
    || (a.project.id === null ? 1 : b.project.id === null ? -1 : collator.compare(a.project.name, b.project.name))
    || (a.project.id ?? "").localeCompare(b.project.id ?? "")).flatMap(({project, data, error}) => {
    const rows = allRows.filter(p => p.origin === project.origin && p.project_id === project.id);
    if (!rows.length) return [];
    const filtered = matches.filter(p => p.origin === project.origin && p.project_id === project.id);
    const ref = groupRef(project, "~project"), collapsed = prefs.collapsed.includes(ref);
    const header: ProfileSection = {id: null, ref, name: project.name, total: rows.length, profiles: filtered, collapsed, projectHeader: true, origin: project.origin};
    if (collapsed) return [header];
    const children = data && !error && completeGroupScope(project, data, rows) ? profileSections(project, data, filtered, prefs)
      : [{id: null, ref: groupRef(project, "~unknown"), name: "", total: rows.length, profiles: filtered, collapsed: false, unavailable: true}];
    // Project headings count matches but do not duplicate the environment rows.
    return [header, ...children];
  });
}

export type ReorderPosition = "up" | "down" | "top" | "bottom" | { id: string; edge: "before" | "after" };
export type GroupOrderIntent = { kind: "group"; id: string; position: ReorderPosition }
  | { kind: "profile"; id: string; group_id: string | null; position: ReorderPosition };

/** Mouse, keyboard, menus and reviewed retry all name a gap in the complete
 *  persistent sequence. No filtered DOM index or client-assigned rank. */
export function reorderChange(data: ProfileGroupSnapshot, intent: GroupOrderIntent): ProfileGroupEdit["change"] | null {
  const parent = intent.kind === "group" ? data.groups.find(group => group.id === intent.id)?.parent_id ?? null : null;
  const items = intent.kind === "group" ? data.groups.filter(group => (group.parent_id ?? null) === parent).map(g => ({id: g.id, rank: g.rank}))
    : data.members.filter(m => m.group_id === intent.group_id).map(m => ({id: m.profile_id, rank: m.rank}));
  const ids = items.sort((a, b) => a.rank - b.rank || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0)).map(item => item.id);
  const at = ids.indexOf(intent.id);
  if (at < 0) throw new Error("groups.changed");
  const rest = ids.filter(id => id !== intent.id), position = intent.position;
  let to: number;
  if (typeof position === "string") {
    to = position === "top" ? 0 : position === "bottom" ? rest.length : at + (position === "up" ? -1 : 1);
    to = Math.max(0, Math.min(rest.length, to));
  } else {
    const target = rest.indexOf(position.id);
    if (target < 0) throw new Error("groups.changed");
    to = target + (position.edge === "after" ? 1 : 0);
  }
  if (to === at) return null;
  const gap = {previous_id: rest[to - 1] ?? null, next_id: rest[to] ?? null};
  return intent.kind === "group" ? {action: "reorder_group", id: intent.id, ...gap}
    : {action: "reorder_profiles", profile_ids: [intent.id], group_id: intent.group_id, ...gap};
}
