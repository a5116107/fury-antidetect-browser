// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useRef, useState } from "react";
import { newWorkspacePrefs, sameKeys, sanitizeWorkspace, type WorkspacePrefs } from "./profileWorkspace";

const legacySortKey = "fury.sort.profiles";

export type WorkspaceError = "" | "pw.readFailed" | "pw.storageInvalid" | "pw.storageFailed"
  | "pw.groupingInvalid" | "pw.editRejected";

/** Per-operator presentation preferences, never a second profile inventory. */
export function useProfileWorkspace(scope: string) {
  const key = `fury.workspace.profiles:${scope}`;
  const read = (): { prefs: WorkspacePrefs; error: WorkspaceError; migrate: boolean } => {
    let raw: string | null, legacy: string | null;
    try {
      raw = localStorage.getItem(key);
      legacy = raw === null && scope === "local" ? localStorage.getItem(legacySortKey) : null;
    } catch {
      // A failed read tells us nothing about the saved content. Keep it untouched.
      return { prefs: newWorkspacePrefs(), error: "pw.readFailed", migrate: false };
    }
    try {
      if (raw === null) {
        const prefs = newWorkspacePrefs();
        if (legacy === null) return { prefs, error: "", migrate: false };
        return { prefs: sanitizeWorkspace({ ...prefs, sort: JSON.parse(legacy) }), error: "", migrate: true };
      }
      let error: WorkspaceError = "";
      const prefs = sanitizeWorkspace(JSON.parse(raw), () => { error = "pw.groupingInvalid"; });
      return { prefs, error, migrate: false };
    } catch { return { prefs: newWorkspacePrefs(), error: "pw.storageInvalid", migrate: false }; }
  };
  // A new identity even after A -> B -> A: an old launch or confirmation must
  // not commit into the returned account's new session.
  const session = useRef({key, live: true});
  if (session.current.key !== key) session.current = {key, live: true};
  const owner = session.current;
  const [state, setState] = useState(() => ({...read(), owner}));
  const latest = useRef(state);
  if (latest.current.owner !== owner) latest.current = {...read(), owner};
  const visible = state.owner === owner ? state : latest.current;
  const isCurrent = () => owner === session.current && owner.live;
  const save = (prefs: WorkspacePrefs, explicitRecovery = false) => {
    const previousError = latest.current.error;
    if (!isCurrent() || previousError === "pw.readFailed" || (previousError === "pw.storageInvalid" && !explicitRecovery)) return false;
    let clean: WorkspacePrefs;
    try {
      clean = sanitizeWorkspace(prefs, () => { throw new Error("pw.editRejected"); });
    } catch {
      // Reject the proposed change without replacing a pending retry or offering a reset.
      if (!latest.current.error) {
        latest.current = {...latest.current, error: "pw.editRejected"};
        setState(latest.current);
      }
      return false;
    }
    // Keep the filter and sidebar stable across unrelated table edits.
    const {favorites, grouping} = latest.current.prefs;
    if (sameKeys(clean.favorites, favorites)) clean.favorites = favorites;
    if (sameKeys(clean.grouping.treeCollapsed ?? [], grouping.treeCollapsed ?? [])) clean.grouping.treeCollapsed = grouping.treeCollapsed;
    let error: WorkspaceError = "";
    try { localStorage.setItem(key, JSON.stringify(clean)); }
    catch { error = "pw.storageFailed"; }
    if (scope === "local" && error !== "pw.storageFailed") {
      // Only retire the old sort after a durable write. A later save can retry cleanup.
      try { localStorage.removeItem(legacySortKey); } catch { /* The workspace already takes precedence. */ }
    }
    latest.current = { prefs: clean, error, owner, migrate: false };
    setState(latest.current);
    return true;
  };
  const reload = () => {
    latest.current = { ...read(), owner };
    if (latest.current.migrate) return save(latest.current.prefs);
    setState(latest.current);
    return !latest.current.error;
  };
  useEffect(() => {
    owner.live = true;
    // Only a committed session may migrate. Recheck for a newer write before saving.
    if (latest.current.migrate) reload();
    else setState(latest.current);
    return () => { owner.live = false; };
  }, [owner]);
  // The callback belongs to one operator session. Each edit reads the latest
  // preferences, including writes made after a confirmation dialog opened.
  const update = useCallback((change: (p: WorkspacePrefs) => WorkspacePrefs) => {
    if (!isCurrent()) return false;
    const before = latest.current.prefs, after = change(before);
    return after === before || save(after);
  }, [owner]);
  return { prefs: visible.prefs, error: visible.error, isCurrent, update, reset: () => {
    const {error, prefs} = latest.current;
    if (error === "pw.groupingInvalid") return save(prefs);
    return error === "pw.storageInvalid" && save(newWorkspacePrefs(), true);
  },
  retry: () => {
    if (!isCurrent()) return false;
    const { error, prefs } = latest.current;
    if (error === "pw.readFailed") return reload();
    return error === "pw.storageFailed" && save(prefs);
  } };
}
