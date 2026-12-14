// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { newWorkspacePrefs, sanitizeWorkspace, type WorkspacePrefs } from "./profileWorkspace";

const legacySortKey = "fury.sort.profiles";

/** Per-operator presentation preferences, never a second profile inventory. */
export function useProfileWorkspace(scope: string) {
  const key = `fury.workspace.profiles:${scope}`;
  const read = () => {
    try {
      const raw = localStorage.getItem(key);
      if (raw === null) {
        const prefs = newWorkspacePrefs();
        const legacy = scope === "local" ? localStorage.getItem(legacySortKey) : null;
        if (legacy === null) return { prefs, error: "", migrate: false };
        return { prefs: sanitizeWorkspace({ ...prefs, sort: JSON.parse(legacy) }), error: "", migrate: true };
      }
      let error = "";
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
    if (!isCurrent() || (latest.current.error === "pw.storageInvalid" && !explicitRecovery)) return false;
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
    let error = "";
    try { localStorage.setItem(key, JSON.stringify(clean)); }
    catch { error = "pw.storageFailed"; }
    if (scope === "local" && error !== "pw.storageFailed") {
      // Only retire the old sort after a durable write. A later save can retry cleanup.
      try { localStorage.removeItem(legacySortKey); } catch { /* The workspace already takes precedence. */ }
    }
    const next = { prefs: clean, error, owner, migrate: false }; latest.current = next; setState(next);
    return true;
  };
  useEffect(() => {
    owner.live = true;
    // Only a committed session may migrate. Recheck for a newer write before saving.
    if (latest.current.migrate) {
      latest.current = { ...read(), owner };
      if (latest.current.migrate) save(latest.current.prefs);
    }
    setState(latest.current);
    return () => { owner.live = false; };
  }, [owner]);
  return { prefs: visible.prefs, error: visible.error, isCurrent, update: (change: (p: WorkspacePrefs) => WorkspacePrefs) => {
    if (!isCurrent()) return false;
    const before = latest.current.prefs, after = change(before);
    return after === before || save(after);
  }, reset: () => {
    const {error, prefs} = latest.current;
    if (error === "pw.groupingInvalid") return save(prefs);
    return error === "pw.storageInvalid" && save(newWorkspacePrefs(), true);
  },
  retry: () => save(latest.current.prefs) };
}
