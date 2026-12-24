// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent } from "react";
import { flag } from "../flag";
import { useI18n, type Key } from "../i18n";
import { Icon, IconButton } from "./Icon";
import { api, type HealthSummary, type Me, type Profile } from "../api";
import { platformOf } from "../platform";
import { assess } from "../consistency";
import { isSuggested, statusHue } from "../status";
import { sortRows, nextSort, type Dir, type SortState } from "../sort";
import { profileKey, sameKeys, type ProfileColumn, type ProfileSortKey } from "../profileWorkspace";
import { useRowWindow } from "../useRowWindow";
import { useWhenStyle, when } from "../when";
import { SortTh } from "./SortTh";
import { proxyActionKey, proxyExit, type ProxyAction } from "../proxyAction";
import type { GroupOrderIntent, ProfileSection, ReorderPosition } from "../profileGroups";
import { ProfileOrderControl } from "./ProfileOrderControl";

type SortKey = ProfileSortKey;
type Item = {kind: "profile"; key: string; profile: Profile; section?: ProfileSection} | {kind: "group"; key: string; section: ProfileSection};
const profileItem = (profile: Profile, section?: ProfileSection): Item => ({kind: "profile", key: profileKey(profile), profile, section});
let healthPending = Promise.resolve();
const healthLabels: Record<string, Key> = {
  fingerprintFirst: "hc.last.first", fingerprintMatches: "hc.last.matches", fingerprintChanged: "hc.last.changed",
  fingerprintIncomplete: "hc.last.incomplete", fingerprintVersionChanged: "hc.last.version", fingerprintConfigChanged: "hc.last.config",
  fingerprintReset: "hc.last.reset", fingerprintEngineChanged: "hc.last.engine", fingerprintUnavailable: "hc.last.unknown",
};

/** Every row's controls follow the permissions the SERVER resolved. Hiding a
 *  button is presentation, not protection — the server refuses regardless — but
 *  showing a control that will always fail is its own kind of lie.
 *
 *  In local mode there are no permissions to resolve, and the state that
 *  matters is different: not "who holds this" but "is it open right now". */
/** Is this profile open on THIS machine, right now?
 *
 *  Two different questions behind one answer, and which one applies depends on
 *  where the profile lives. A local profile is open when its browser process is
 *  running here, which the agent reports. A team profile is open when the
 *  server's lock is held by this user ON THIS MACHINE — matching on the user
 *  alone was wrong, because the same person signed in on a laptop and a desktop
 *  would see the laptop's live lock labelled "open here", with a Close button
 *  that worked and released a lock whose browser was still running elsewhere.
 *
 *  Exported because the window outside this table needs the same answer — a
 *  notice about a launch has to stop being shown when that launch has ended —
 *  and two spellings of "is it open" would drift the first time one changed. */
export function isOpenHere(
  p: Profile,
  where: { local: boolean; userId?: string; machine: string },
): boolean {
  // By where the profile lives, as the comment says, and not by the shell's
  // mode: connected to a server, a profile of this machine's was asked about
  // its (absent) lock, so one that was running showed Free and Open
  // (14.10.2026).
  if (where.local || p.origin === "local") return p.running;
  return (
    p.lock !== null &&
    p.lock.user_id === where.userId &&
    p.lock.machine_name === where.machine
  );
}

/** 5.4 MB, 820 KB: one decimal under ten, none above. */
function formatSize(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  const mb = bytes / (1024 * 1024);
  return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
}

export function ProfileTable({
  profiles: given,
  me,
  thisMachine,
  frontProxyEnabled,
  local,
  native,
  busy,
  switching,
  onSwitch,
  onStop,
  onEdit,
  onEditProxy,
  onCheckProxy,
  onRotateProxy,
  proxyActions,
  onDelete,
  onExtensions,
  onShare,
  onNetwork,
  onHealth,
  onCookies,
  healthScope, healthRevision = 0,
  onClone,
  personas,
  sharing,
  selected, selectedCount,
  onToggle,
  onToggleAll,
  showProject, columns: columnPreference, favorites, onFavorite, sorting, manualRanks,
  sections, onCollapseSection, onReorder, orderRevision, interactionKey = "", canReorderGroups, canReorderProfiles,
}: {
  profiles: Profile[];
  me: Me | null;
  thisMachine: string;
  frontProxyEnabled?: boolean;
  local: boolean;
  native: boolean;
  busy: boolean;
  /** Profiles whose start/switch is in flight: only their own buttons wait. */
  switching?: Set<string>;
  onSwitch: (p: Profile, force?: boolean) => void;
  onStop: (p: Profile) => void;
  /** Opens the origin-aware profile editor; editable fields are permission-gated there. */
  onEdit?: (p: Profile) => void;
  /** Opens the profile editor on its saved-proxy tab. */
  onEditProxy?: (p: Profile) => void;
  /** Checks the proxy assigned to a visible profile. */
  onCheckProxy?: (p: Profile) => void;
  onRotateProxy?: (p: Profile) => void;
  proxyActions?: Map<string, ProxyAction>;
  onDelete?: (p: Profile) => void;
  /** Extensions and disk usage — the two things beside the browser data. */
  onExtensions?: (p: Profile) => void;
  /** Give someone access to this one profile. On the row, in words, because
   *  as an unlabelled icon that appeared only once a row was ticked nobody
   *  found it -- the owner asked where it was (08.10.2026). Absent when there
   *  is no server to share through. */
  onShare?: (p: Profile) => void;
  /** What network this profile is on, step by step. Opens from the proxy cell. */
  onNetwork?: (p: Profile) => void;
  onHealth?: (p: Profile) => void;
  /** Direct entry to the existing single-environment Websites & data panel. */
  onCookies?: (p: Profile) => void;
  healthScope: string;
  healthRevision?: number;
  /** Copies of this one — the same dialog the selection bar opens (5.24). */
  onClone?: (p: Profile) => void;
  /** The catalogue's persona ids, so a row on a persona that no longer exists
   *  says so before Open is pressed. Null while unknown. */
  personas?: Set<string> | null;
  /** Profile id → how many profiles come out of the same exit (consistency.ts). */
  sharing?: Map<string, number>;
  selected: Set<string>;
  /** Selection after filtering and folding, before windowing. */
  selectedCount: number;
  onToggle: (id: string) => void;
  onToggleAll: () => void;
  /** Shown when the list spans projects — inside one, the column would repeat
   *  the same value on every row. */
  showProject: boolean;
  columns?: readonly ProfileColumn[];
  favorites?: ReadonlySet<string>;
  onFavorite?: (profile: Profile) => void;
  sorting?: SortState<SortKey> & { click: (key: SortKey, first?: Dir) => void };
  /** Domain metadata, keyed by origin:id, never copied into a Profile write. */
  manualRanks?: ReadonlyMap<string, number>;
  sections?: ProfileSection[];
  onCollapseSection?: (ref: string) => void;
  onReorder?: (intent: GroupOrderIntent, expectedRevision: number) => Promise<"saved" | "noop" | "failed">;
  orderRevision?: number;
  interactionKey?: string;
  canReorderGroups?: boolean;
  canReorderProfiles?: boolean;
}) {
  const { t, resolved } = useI18n();
  const [whenStyle] = useWhenStyle();
  // Marked whenever there IS a server and the row is not on it.
  //
  // The first rule was "only when the list holds both kinds", and it was wrong
  // the moment somebody signed up: a brand new organisation has no profiles, so
  // the list was entirely local, nothing was marked, and the one row on screen
  // gave no hint that it was invisible to the team. The question the badge
  // answers is "is this on the server", and that question exists as soon as
  // there is a server.
  const hasServer = !local;

  // Sorted here, before windowing, so the window is a slice of the sorted
  // list. Selection is by id, so a re-sort keeps what was ticked.
  const [fallbackSort, setFallbackSort] = useState<SortState<SortKey>>({ key: null, dir: "asc" });
  const sort = sorting ?? { ...fallbackSort, click: (key: SortKey, first?: Dir) => setFallbackSort(s => nextSort(s, key, first)) };
  const show = (column: ProfileColumn) => columnPreference ? columnPreference.includes(column) : column !== "notes";
  const projectShown = showProject && show("project");
  const ordered = (rows: Profile[], order = sort) => sortRows(rows, order.key === null ? {...order, key: "name" as SortKey} : order, (p, key) => {
    switch (key) {
      case "name":
        return p.name;
      case "project":
        return [p.project_name, p.name];
      case "proxy": {
        // Exit country first, then the saved label that identifies it.
        const action = p.proxy && (p.origin === "local" || p.origin === "team")
          ? proxyActions?.get(proxyActionKey(p.origin, p.proxy.id))
          : undefined;
        const exit = proxyExit(action, { country: p.proxy?.country, ip: p.proxy?.last_ip });
        return [exit?.country, p.proxy?.name || p.proxy?.display || p.proxy_pool_name, p.name];
      }
      case "status": {
        // The account's stage first: that is what a farm sorts by. Then
        // open here, in use elsewhere, idle.
        const open = isOpenHere(p, { local, userId: me?.user_id, machine: thisMachine });
        return [(p.status ?? "").trim().toLowerCase(), open ? 0 : p.lock ? 1 : 2, p.name];
      }
      case "lastOpened":
        return p.last_opened_at ? Date.parse(p.last_opened_at) : null;
      case "manual":
        return manualRanks?.get(profileKey(p));
    }
  }, p => [p.origin, p.project_id, manualRanks?.get(profileKey(p)), profileKey(p)]);

  const ungrouped = sections ? null : given;
  // Unchanged group projections retain their sorted rows across other folds.
  const sectionItems = useMemo(() => new WeakMap<ProfileSection, Item[]>(), [sort.key, sort.dir, manualRanks, proxyActions, local, me?.user_id, thisMachine]);
  const {rows: latestItems, keys} = useMemo(() => {
    const rows: Item[] = [], keys: string[] = [];
    if (!sections) {
      for (const profile of ordered(given)) {
        const item = profileItem(profile);
        rows.push(item);
        keys.push(item.key);
      }
    } else for (const section of sections) {
      let items = sectionItems.get(section);
      if (!items) {
        items = [{kind: "group", key: `group:${section.ref}`, section}];
        if (!section.collapsed && !section.projectHeader) {
          const profiles = ordered(section.profiles, section.sort ? {...sort, ...section.sort} : sort);
          for (const profile of profiles) items.push(profileItem(profile, section));
        }
        sectionItems.set(section, items);
      }
      for (const item of items) {
        rows.push(item);
        keys.push(item.key);
      }
    }
    return {rows, keys};
  }, [sections, ungrouped, sectionItems]);
  const latestOrder = useMemo(() => ({
    scope: JSON.stringify([interactionKey, sort.key, sort.dir]), keys,
  }), [interactionKey, sort.key, sort.dir, keys]);
  const [held, setHeld] = useState<typeof latestOrder | null>(null);
  const [drag, setDrag] = useState<{order: typeof latestOrder; item: Item; revision: number} | null>(null);
  const [drop, setDrop] = useState<{key: string; edge: "before" | "after"} | null>(null);
  const {items, order} = useMemo(() => {
    const current = {items: latestItems, order: latestOrder};
    if (!held || held.scope !== latestOrder.scope || held.keys.length !== latestOrder.keys.length) return current;
    if (sameKeys(held.keys, latestOrder.keys)) return {items: latestItems, order: held};

    // Only a pending reorder needs an index. Walk the held headers to ensure
    // every fresh row still belongs there, even when the row count is unchanged.
    const live = new Map<string, Item>();
    latestOrder.keys.forEach((key, index) => live.set(key, latestItems[index]));
    const rows: Item[] = [];
    let section: ProfileSection | undefined;
    for (const key of held.keys) {
      const item = live.get(key);
      if (!item) return current;
      if (item.kind === "group") section = item.section;
      else if (item.section !== section) return current;
      rows.push(item);
    }
    return {items: rows, order: held};
  }, [held, latestItems, latestOrder]);
  const updatesWaiting = items !== latestItems;
  const holdOrder = () => {if (held !== order) setHeld(order);};
  const groupBounds = useMemo(() => {
    const bounds = new Map<string | null, {first: string; last: string}>();
    if (!canReorderGroups || showProject) return bounds;
    const groups = updatesWaiting ? items.flatMap(item => item.kind === "group" ? [item.section] : []) : sections;
    for (const section of groups ?? []) {
      if (section.id === null) continue;
      const parent = section.parentId ?? null, siblings = bounds.get(parent);
      if (siblings) siblings.last = section.id;
      else bounds.set(parent, {first: section.id, last: section.id});
    }
    return bounds;
  }, [sections, canReorderGroups, showProject, items, updatesWaiting]);

  // Windowing (docs/16 5.8). Measured before it was written: a full render
  // of 2 000 rows cost ~120 ms and 4 MB of DOM, and the list re-renders on
  // every 5-second poll. Up to 150 rows nothing changes — a short
  // list is rendered whole, so it cannot jitter. Above it, only the rows in
  // view plus a buffer are rendered, with two spacer rows holding the scroll
  // height. Row height is an estimate corrected from what is on screen;
  // rows differ by a tags line or a stage pill, so the estimate is an
  // average, and the buffer absorbs the difference.
  const {tableRef, windowed, range, rowHeight, reveal} = useRowWindow(items.length, {
    from: 150, buffer: 12, estimate: 58, selector: "tbody tr[data-row]",
  });
  const visible = windowed ? items.slice(range.start, range.end) : items;
  const healthReadKey = JSON.stringify([healthScope, interactionKey, healthRevision,
    visible.flatMap(item => item.kind === "profile" ? [{id: item.profile.id, origin: item.profile.origin}] : [])]);
  const healthEnabled = !!onHealth;
  const [healthResults, setHealthResults] = useState<{key: string; values: Map<string, HealthSummary | null | "error">}>({key: "", values: new Map()});
  useEffect(() => {
    if (!healthEnabled) return;
    const [, , , rows] = JSON.parse(healthReadKey) as [string, string, number, Pick<Profile, "id" | "origin">[]];
    if (!rows.length) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const refresh = async () => {
      if (!active) return;
      const values = new Map<string, HealthSummary | null | "error">();
      let index = 0;
      const worker = async () => {
        while (active && index < rows.length) {
          const profile = rows[index++];
          try {values.set(profileKey(profile), await api.health<HealthSummary | null>("summary", profile.id, profile.origin));}
          catch {values.set(profileKey(profile), "error");}
        }
      };
      await Promise.all(Array.from({length: Math.min(rows.length, 4)}, worker));
      if (!active) return;
      setHealthResults({key: healthReadKey, values});
      timer = setTimeout(queue, 30_000);
    };
    const queue = () => {healthPending = healthPending.then(refresh);};
    queue();
    return () => {active = false; clearTimeout(timer);};
  }, [healthReadKey, healthEnabled]);
  const lastLayout = useRef<{keys: string[]; sortKey: SortKey | null; dir: Dir; generation: number} | null>(null);
  const folded = useRef<{key: string; index: number} | null>(null);
  const focusOrder = useRef<string | null>(null);
  const [focusGeneration, setFocusGeneration] = useState(0);
  useLayoutEffect(() => {
    // Polls replace the row objects. Keep the scroll position when their
    // order is identical without serializing the entire list on every fold.
    const last = lastLayout.current, anchor = folded.current;
    folded.current = null;
    if (last && last.sortKey === sort.key && last.dir === sort.dir && last.generation === focusGeneration && sameKeys(last.keys, order.keys)) return;
    lastLayout.current = {keys: order.keys, sortKey: sort.key, dir: sort.dir, generation: focusGeneration};
    // Folding changes only the rows below the button. Resetting to the top
    // here would unmount a focused heading outside the first virtual slice.
    if (anchor && order.keys[anchor.index] === anchor.key && !focusOrder.current) return;
    reveal(focusOrder.current ? order.keys.indexOf(focusOrder.current) : 0);
  }, [order.keys, sort.key, sort.dir, focusGeneration]);
  useLayoutEffect(() => {
    if (!focusOrder.current) return;
    const row = [...(tableRef.current?.querySelectorAll<HTMLElement>("[data-order-key]") ?? [])].find(row => row.dataset.orderKey === focusOrder.current);
    const handle = row?.querySelector<HTMLElement>("[data-order-handle]");
    if (handle) {handle.focus({preventScroll: true}); handle.scrollIntoView({block: "nearest"}); focusOrder.current = null;}
  }, [order.keys, range.start, range.end, focusGeneration]);
  const enabled = (item: Item) => item.kind === "group" ? !!canReorderGroups && item.section.id !== null && !item.section.projectHeader
    : !!canReorderProfiles && !!item.section && !item.section.unavailable && !item.section.collapsed && (item.section.sort ?? sort).key === "manual" && (item.section.sort ?? sort).dir === "asc";
  const intentFor = (item: Item, position: ReorderPosition): GroupOrderIntent | null => item.kind === "group"
    ? item.section.id ? {kind: "group", id: item.section.id, position} : null
    : item.section ? {kind: "profile", id: item.profile.id, group_id: item.section.id, position} : null;
  const move = async (item: Item, position: ReorderPosition, revision = orderRevision) => {
    const intent = intentFor(item, position);
    if (!enabled(item) || !intent || !onReorder || revision === undefined) return;
    setHeld(null); setDrag(null); setDrop(null);
    // Only restore focus after the successful write. A virtual-range update
    // during the request must not consume this target from the old ordering.
    if (await onReorder(intent, revision) === "saved") {
      setHeld(null); focusOrder.current = item.key; setFocusGeneration(value => value + 1);
    }
  };
  const startDrag = (item: Item, event: DragEvent<HTMLElement>) => {
    if (!enabled(item) || orderRevision === undefined) {event.preventDefault(); return;}
    holdOrder(); setDrag({order, item, revision: orderRevision});
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", "fury-environment-order");
  };
  const endDrag = () => {setDrag(null); setDrop(null); setHeld(null);};
  const compatibleDrop = (item: Item) => !!drag && drag.order === order && enabled(drag.item) && enabled(item) && drag.item.kind === item.kind
    && drag.item.key !== item.key && (item.kind === "group" && drag.item.kind === "group" && (item.section.parentId ?? null) === (drag.item.section.parentId ?? null) || (drag.item.kind === "profile" && item.kind === "profile" && item.section?.ref === drag.item.section?.ref));
  const rowDrag = (item: Item) => ({
    onDragOver: (event: DragEvent<HTMLTableRowElement>) => {
      if (!compatibleDrop(item)) return;
      event.preventDefault(); event.dataTransfer.dropEffect = "move";
      const bounds = event.currentTarget.getBoundingClientRect(), edge = event.clientY < bounds.top + bounds.height / 2 ? "before" : "after";
      setDrop(previous => previous?.key === item.key && previous.edge === edge ? previous : {key: item.key, edge});
      const scroller = tableRef.current?.parentElement;
      if (scroller) {const box = scroller.getBoundingClientRect(); if (event.clientY < box.top + 48) scroller.scrollTop -= 24; else if (event.clientY > box.bottom - 48) scroller.scrollTop += 24;}
    },
    onDrop: (event: DragEvent<HTMLTableRowElement>) => {
      if (!compatibleDrop(item) || !drag || !drop || drop.key !== item.key) {endDrag(); return;}
      event.preventDefault(); event.stopPropagation();
      const targetId = item.kind === "group" ? item.section.id! : item.profile.id;
      void move(drag.item, {id: targetId, edge: drop.edge}, drag.revision);
    },
  });

  if (items.length === 0) {
    return <p className="empty pad">{t("row.emptyProject")}</p>;
  }

  // Every section contributes exactly one heading, even when collapsed.
  const selectableCount = items.length - (sections?.length ?? 0);
  const columns = 3 + Number(projectShown) + Number(show("proxy")) + Number(show("status")) + Number(show("lastOpened")) + Number(show("notes"));

  return (<>
    {updatesWaiting && <p className="hint small profileGroupHint" role="status">{t("pg.orderUpdates")}</p>}
    <table className="grid" ref={tableRef} onFocusCapture={holdOrder} onBlurCapture={event => {
      if (!event.currentTarget.contains(event.relatedTarget as Node | null) && !drag) setHeld(null);
    }} onKeyDown={event => {if (event.key === "Escape" && drag) {event.preventDefault(); endDrag();}}}>
      <thead>
        <tr>
          <th className="checkCol">
            <input
              type="checkbox"
              aria-label={t("bi.selectAll")}
              checked={selectedCount > 0 && selectedCount === selectableCount}
              // Neither on nor off: some rows are picked. Without this the box
              // reads as "nothing selected" while a bulk action is armed.
              ref={(el) => {
                if (el) el.indeterminate = selectedCount > 0 && selectedCount < selectableCount;
              }}
              onChange={onToggleAll}
            />
          </th>
          <SortTh k="name" sort={sort}>{t("col.name")}</SortTh>
          {/* Only when the list spans projects. Inside one project the column
              would repeat the same value on every row. */}
          {projectShown && <SortTh k="project" sort={sort}>{t("col.project")}</SortTh>}
          {show("proxy") && <SortTh k="proxy" sort={sort}>{t("col.proxy")}</SortTh>}
          {show("status") && <SortTh k="status" sort={sort}>{t("col.status")}</SortTh>}
          {show("lastOpened") && <SortTh k="lastOpened" sort={sort} first="desc">{t("col.lastOpened")}</SortTh>}
          {show("notes") && <th>{t("pw.notes")}</th>}
          <th />
        </tr>
      </thead>
      <tbody>
        {windowed && range.start > 0 && (
          <tr aria-hidden="true" style={{ height: range.start * rowHeight }}>
            <td colSpan={columns} style={{ padding: 0, border: 0 }} />
          </tr>
        )}
        {visible.map((item, offset) => {
          const {key} = item;
          const index = windowed ? range.start + offset : offset;
          if (item.kind === "group") {
            const section = item.section, name = section.projectHeader ? section.name : section.unavailable ? t("pg.groupUnknown") : section.id ? section.name : t("pg.ungrouped");
            const siblings = groupBounds.get(section.parentId ?? null);
            return <tr key={key} data-group={section.projectHeader ? undefined : section.ref} data-project-section={section.projectHeader ? section.ref : undefined} data-order-key={key} data-drop={drag?.order === order && drop?.key === key ? drop.edge : undefined} {...rowDrag(item)} className={section.projectHeader ? "profileProjectHeader" : "profileGroupHeader"} style={{height: rowHeight}}><td colSpan={columns}>
              <div className="profileGroupHeading">{!section.unavailable && <button className="ghost small" aria-expanded={!section.collapsed} aria-label={t(section.collapsed ? "pg.expand" : "pg.collapse", {name})} onClick={() => {
                folded.current = {key, index};
                onCollapseSection?.(section.ref);
              }}>{section.collapsed ? "+" : "−"}</button>}
                <strong title={section.path}>{section.path || name}</strong><span className="muted small">{t("pg.count", {shown: section.profiles.length, total: section.total})}</span><div className="spacer" />
                {section.projectHeader && <span className="muted small">{t(section.origin === "team" ? "pg.teamSource" : "pg.localSource")}</span>}
                {section.id && !showProject && onReorder && <ProfileOrderControl name={name} enabled={enabled(item)} first={section.id === siblings?.first} last={section.id === siblings?.last}
                  onMove={position => void move(item, position)} onDragStart={event => startDrag(item, event)} onDragEnd={endDrag} />}
              </div>
            </td></tr>;
          }
          const p = item.profile;
          const picked = selected.has(key), favorite = favorites?.has(key) ?? false;
          const canLaunch = p.permissions.includes("launch");
          const canForce = p.permissions.includes("manage_access");
          const canReveal = p.permissions.includes("reveal_secrets");
          const canDelete = p.permissions.includes("delete_profile");
          const canEdit = p.permissions.includes("edit_profile");
          const proxyAction = p.proxy && (p.origin === "local" || p.origin === "team")
            ? proxyActions?.get(proxyActionKey(p.origin, p.proxy.id))
            : undefined;
          const check = proxyAction?.action === "check" ? proxyAction : undefined;
          const rotation = proxyAction?.action === "rotate" ? proxyAction : undefined;
          const canCheckProxy = (p.origin === "local" || p.origin === "team")
            && (p.origin === "local" || me?.role === "owner" || me?.role === "admin");
          const canRotateProxy = p.origin === "local" && !!p.proxy?.has_rotation && canEdit;
          const checkLabel = check?.status === "pending" ? t("px.checking") : t("px.check");
          const checkTitle = check?.status === "ok"
            ? t("px.checkOk", { ms: check.ms ?? 0 })
            : check?.status === "error"
              ? check.error ?? t("px.checkBad")
              : checkLabel;
          const rotationLabel = rotation?.status === "pending" ? t("px.rotating") : t("px.rotateNow");
          const rotationTitle = rotation?.status === "error"
              ? rotation.error ?? t("px.rotateFailed")
              : rotationLabel;
          const exit = proxyExit(proxyAction, { country: p.proxy?.country, ip: p.proxy?.last_ip });
          const locked = p.lock !== null;
          const open = isOpenHere(p, { local, userId: me?.user_id, machine: thisMachine });
          const starting = switching?.has(key) ?? false;
          // What the row says about itself (docs/12 B). A red verdict disables
          // Open with the reason: the contradiction is the ban, not the
          // fingerprint, and a warning that scrolls past is not a guard.
          const shared = sharing?.get(p.id) ?? 0;
          const verdict = assess(p, personas ?? null);
          const verdictText = verdict.notes.map((n) => t(n.key, n.vars)).join(" · ");
          const lastHealth = healthResults.key === healthReadKey ? healthResults.values.get(key) : undefined;
          const summary = lastHealth && lastHealth !== "error" ? lastHealth : null;
          const summaryCheck = summary?.check;
          const healthLabel = lastHealth === undefined ? t("hc.last.loading") : lastHealth === "error" ? t("hc.last.error")
            : !summary ? t("hc.last.empty") : summary.state !== "complete" ? t(`hc.state.${summary.state}` as Key)
            : t(summaryCheck ? healthLabels[summaryCheck.code] ?? "hc.last.unknown" : "hc.last.legacy");
          const healthDetail = summary ? [t("hc.last.local", {time: new Date(summary.started_at).toLocaleString(resolved), state: t(`hc.state.${summary.state}` as Key)}),
            summaryCheck ? t(`hc.code.${summaryCheck.code}` as Key) : t("hc.last.noEvidence"), ...(summaryCheck?.facts ?? [])].join("\n")
            : t(lastHealth === "error" ? "hc.last.readFailed" : "hc.last.noEvidence");
          const healthTone = summary?.state === "complete" && summaryCheck?.verdict === "pass" ? "pass"
            : summary?.state === "complete" && summaryCheck?.verdict === "warn" ? "warn" : "unknown";

          return (
            <tr key={key} data-row data-profile-key={key} data-order-key={key} data-drop={drag?.order === order && drop?.key === key ? drop.edge : undefined} {...rowDrag(item)} className={picked ? "picked" : undefined}>
              <td className="checkCol">
                <input
                  type="checkbox"
                  aria-label={p.name}
                  checked={picked}
                  onChange={() => onToggle(key)}
                />
              </td>
              <td>
                <div className="name">
                  {onFavorite && <button type="button" className="profileFavorite" aria-pressed={favorite} aria-label={t(favorite ? "pw.unfavorite" : "pw.favorite", {name:p.name})} onClick={() => onFavorite(p)}>♥</button>}
                  {/* Where the profile opens, as a two-letter badge in the
                      platform's colour, so a list of forty scans by platform.
                      Derived from the start URLs, never fetched: see
                      platform.ts for why a favicon request would be a leak. */}
                  {(() => {
                    const pl = platformOf(p.start_urls);
                    return pl ? (
                      <span
                        className="platform"
                        title={pl.name}
                        style={{ background: `hsl(${pl.hue} 45% 30%)`, color: `hsl(${pl.hue} 80% 88%)` }}
                      >
                        {pl.mark}
                      </span>
                    ) : null;
                  })()}
                  {p.name}
                  {/* Only the local ones are marked, and only when the list is
                      mixed. Connected to a server, every row without this badge
                      is the team's; on a machine with no server every row would
                      carry it, which is noise rather than information. */}
                  {/* Marks rather than words. A row is read at a glance and a
                      list of them is read as a column, so two glyphs in a fixed
                      place carry more than two labels of different lengths
                      pushing the name around. Both keep their sentence on
                      hover. */}
                  {hasServer && p.origin === "local" && (
                    <span className="mark" title={t("col.onlyHereWhy")}>
                      <Icon name="laptop" size={13} />
                    </span>
                  )}
                  {p.shared_with > 0 && (
                    <span
                      className="mark"
                      title={t("col.sharedWith", { n: String(p.shared_with) })}
                    >
                      <Icon name="people" size={13} />
                      <span className="markN">{p.shared_with}</span>
                    </span>
                  )}
                  {/* The consistency verdict, only when there is one to give.
                      A tick on every consistent row would be a column of
                      ticks; silence is the tick. */}
                  {verdict.level !== "ok" && (
                    <span className={`mark verdict ${verdict.level}`} title={verdictText}>
                      <Icon name="alert" size={13} />
                    </span>
                  )}
                </div>
                {p.tags.length > 0 && (
                  <div className="tags">{p.tags.map((t) => <span key={t}>{t}</span>)}</div>
                )}
              </td>
              {projectShown && (
                <td className="muted nowrap">
                  {p.project_name ?? <span className="dim">{t("col.noProject")}</span>}
                </td>
              )}
              {show("proxy") && <td
                className={p.proxy && onNetwork ? "clickable" : undefined}
                title={p.proxy && onNetwork ? t("net.current") : undefined}
                onClick={() => p.proxy && onNetwork?.(p)}
              >
                {p.proxy ? (
                  <div className="proxyCell">
                    <div className="proxyLabelRow">
                      {onCheckProxy && canCheckProxy && (
                        <span className={`proxyCheck proxyCheck-${check?.status ?? "idle"}`} onClick={(e) => e.stopPropagation()}>
                          <IconButton
                            icon="probe"
                            label={checkLabel}
                            title={checkTitle}
                            disabled={busy || proxyAction?.status === "pending"}
                            onClick={() => onCheckProxy(p)}
                          />
                        </span>
                      )}
                      {onRotateProxy && canRotateProxy && (
                        <span className={`proxyRotate proxyRotate-${rotation?.status ?? "idle"}`} onClick={(e) => e.stopPropagation()}>
                          <IconButton
                            icon="refresh"
                            label={rotationLabel}
                            title={rotationTitle}
                            disabled={busy || proxyAction?.status === "pending"}
                            onClick={() => onRotateProxy(p)}
                          />
                        </span>
                      )}
                      <div className="proxyLabel" title={p.proxy.name}>
                        {p.proxy.name || p.proxy.display}
                      </div>
                      {onEditProxy && canEdit && (
                        <span className="proxyEdit" onClick={(e) => e.stopPropagation()}>
                          <IconButton icon="pencil" label={t("px.edit")} disabled={busy} onClick={() => onEditProxy(p)} />
                        </span>
                      )}
                    </div>
                    {/* Until the proxy has been checked the line says so: a
                        label alone reads as a broken value rather than a fact
                        not yet known. */}
                    {!exit?.country && !exit?.ip && canReveal && shared < 2 && !check && !rotation && (
                      <div className="muted small">{t("row.proxyUnchecked")}</div>
                    )}
                    {(exit?.country || exit?.ip || !canReveal || shared >= 2) && (
                      <div className="muted small">
                        {exit?.country && <><span className="flag">{flag(exit.country)}</span> {exit.country}</>}
                        {exit?.country && exit?.ip && " · "}
                        {exit?.ip && <span className="mono">{exit.ip}</span>}
                        {!canReveal && <>{(exit?.country || exit?.ip) && " · "}{t("row.masked")}</>}
                        {shared >= 2 && <span>{(exit?.country || exit?.ip || !canReveal) && " · "}{t("row.sharedExit", { n: shared })}</span>}
                      </div>
                    )}
                    {check?.status === "pending" && check.afterRotation && <div className="muted small">{t("px.checking")}</div>}
                    {check?.status === "error" && (
                      <div className="warn small" title={check.error}>
                        {t(check.errorCode === "noIp" ? "px.checkNoIp" : "px.checkBad")}
                      </div>
                    )}
                    {rotation?.status === "error" && (
                      <div className="warn small" title={rotation.error}>{rotation.error ?? t("px.rotateFailed")}</div>
                    )}
                  </div>
                ) : p.proxy_pool_id ? (
                  <div className="proxyCell">
                    <div className="proxyLabelRow"><span className="proxyPoolTag">{t("pool.assigned")}</span><div className="proxyLabel" title={p.proxy_pool_name ?? p.proxy_pool_id}>{p.proxy_pool_name ?? p.proxy_pool_id}</div></div>
                    <div className="muted small">{t("pool.profileAssignedHint")}</div>
                  </div>
                ) : (
                  // Not cosmetic: the agent refuses to launch without one,
                  // unless this profile has been given permission — and then
                  // the row says so, because a profile that goes out from this
                  // machine is the one thing in the list somebody must not
                  // discover by accident.
                  <span className="warn">
                    {frontProxyEnabled && p.origin === "local" ? t("fp.frontOnly") : p.allow_no_proxy ? t("row.noProxyAllowed") : t("row.noProxy")}
                  </span>
                )}
              </td>}
              {show("status") && <td>
                {/* A state, not an instruction.
                    This cell rendered `row.open` — the label on the button two
                    columns to the right — so a profile that was open said
                    "Open" in the column headed Status, next to a Close button.
                    Read as an offer to do something, which is what an
                    imperative is, and it was reported as exactly that: "if it
                    means it is open somewhere, then it is not Open". */}
                {open && <span className="state mineLock">{t("row.openHere")}</span>}
                {!open && locked && (
                  <span className="state lock">
                    {t("row.inUse", { who: p.lock!.user_email, machine: p.lock!.machine_name })}
                  </span>
                )}
                {!open && !locked && <span className="state free">{t("row.idle")}</span>}
                {/* The account's own stage beside the lock's state (5.5).
                    Known stages are translated and coloured; anything else is
                    shown as typed. */}
                {p.status && (() => {
                  const hue = statusHue(p.status);
                  return (
                    <div
                      className="stage"
                      style={hue === null ? undefined : { background: `hsl(${hue} 45% 22%)`, color: `hsl(${hue} 70% 80%)` }}
                    >
                      {isSuggested(p.status) ? t(`status.${p.status.trim().toLowerCase()}` as never) : p.status}
                    </div>
                  );
                })()}
              </td>}
              {show("lastOpened") && <td className="muted small">
                {/* docs/12: the metric that matters to someone running accounts
                    is which profiles have gone stale. A profile untouched for
                    two months behaves differently from a live one. */}
                {p.last_opened_at
                  ? (() => {
                      const w = when(p.last_opened_at, whenStyle, resolved);
                      return <span title={w.title}>{w.text}</span>;
                    })()
                  : t("row.never")}
                {/* What it weighs where the team keeps it, and on hover what
                    that is. "How big will a profile be, and what goes to the
                    server -- cookies, history?" was a tester's question
                    (08.10.2026); the answer belongs where the profile is. */}
                {p.origin === "team" && p.bundle_bytes != null && (
                  <div title={t("row.onServerWhat")}>
                    {t("row.onServer", { size: formatSize(p.bundle_bytes) })}
                  </div>
                )}
              </td>}
              {show("notes") && <td className="profileNotes" title={p.notes}>{p.notes || "—"}</td>}
              <td className="actions">
                <div className="rowActions">
                {item.section && !showProject && onReorder && <ProfileOrderControl name={p.name} enabled={enabled(item)} first={items[index - 1]?.kind !== "profile"} last={items[index + 1]?.kind !== "profile"}
                  onMove={position => void move(item, position)} onDragStart={event => startDrag(item, event)} onDragEnd={endDrag} />}
                {!open && !locked && canLaunch && (
                  <button
                    disabled={busy || starting || verdict.level === "block"}
                    title={verdict.level === "block" ? `${t("row.fixFirst")}: ${verdictText}` : undefined}
                    onClick={() => onSwitch(p)}
                  >
                    {starting ? t("focus.working") : t(native ? "focus.startSwitch" : "row.open")}
                  </button>
                )}
                {open && <>
                  {native && canLaunch && <button disabled={busy || starting} onClick={() => onSwitch(p)}>{t(starting ? "focus.working" : "focus.switch")}</button>}
                  <button className="ghost" disabled={busy || starting} onClick={() => onStop(p)}>{t("focus.stop")}</button>
                </>}
                {!open && locked && canForce && (
                  <button className="danger" disabled={busy || starting} onClick={() => onSwitch(p, true)}>
                    {t("row.takeOver")}
                  </button>
                )}
                {!open && locked && !canForce && (
                  <span className="muted small">{t("row.askThem")}</span>
                )}
                {/* Edit and delete are icons; open keeps its word.
                    Three text buttons on every row read as three equal
                    choices, and they are not: opening a profile is what
                    somebody came to do, editing is occasional and deleting is
                    rare and irreversible. The icons carry title and aria-label,
                    so the name is a hover away and a screen reader still gets
                    a word rather than a glyph. */}
                {onShare && (p.origin === "local" || p.permissions.includes("manage_access")) && (
                  <IconButton
                    icon="lock"
                    label={t("row.shareShort")}
                    title={t("row.shareHint")}
                    disabled={busy}
                    onClick={() => onShare(p)}
                  />
                )}
                {onHealth && <button className={`ghost healthBadge ${healthTone}`} aria-label={`${t("hc.title")} · ${t("hc.last.label", {result: healthLabel})}`} aria-description={healthDetail} title={healthDetail}
                  disabled={busy} onClick={() => onHealth(p)}><Icon name="probe" size={14} />{t("hc.last.label", {result: healthLabel})}</button>}
                {onCookies && <button className="ghost" title={t("activity.cookieEntryHint", {name:p.name})}
                  disabled={busy} onClick={() => onCookies(p)}>{t("ck.cookies")}</button>}
                {onExtensions && canEdit && (
                  <IconButton icon="puzzle" label={t("ext.extensions")} disabled={busy} onClick={() => onExtensions(p)} />
                )}
                {onEdit && (canEdit || p.permissions.includes("edit_fingerprint") || p.permissions.includes("reset_profile") || (p.origin === "team" && (canLaunch || canReveal))) && (
                  <IconButton icon="pencil" label={t(canEdit ? "row.edit" : (p.permissions.includes("edit_fingerprint") || p.permissions.includes("reset_profile")) ? "identity.title" : "pd.tabLogins")} disabled={busy} onClick={() => onEdit(p)} />
                )}
                {onClone && canEdit && (
                  <IconButton icon="copy" label={t("bp.clone")} disabled={busy} onClick={() => onClone(p)} />
                )}
                {onDelete && canDelete && (
                  <IconButton
                    icon="trash"
                    danger
                    label={t("row.delete")}
                    title={open ? t("row.closeFirst") : t("row.delete")}
                    disabled={busy || open}
                    onClick={() => onDelete(p)}
                  />
                )}
                </div>
              </td>
            </tr>
          );
        })}
        {windowed && range.end < items.length && (
          <tr aria-hidden="true" style={{ height: (items.length - range.end) * rowHeight }}>
            <td colSpan={columns} style={{ padding: 0, border: 0 }} />
          </tr>
        )}
      </tbody>
    </table></>
  );
}
