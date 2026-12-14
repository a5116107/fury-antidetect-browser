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
        if (legacy === null) return { key, prefs, error: "", migrate: false };
        return { key, prefs: sanitizeWorkspace({ ...prefs, sort: JSON.parse(legacy) }), error: "", migrate: true };
      }
      let error = "";
      const prefs = sanitizeWorkspace(JSON.parse(raw), () => { error = "pw.groupingInvalid"; });
      return { key, prefs, error, migrate: false };
    } catch { return { key, prefs: newWorkspacePrefs(), error: "pw.storageInvalid", migrate: false }; }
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
    let error = "";
    let clean: WorkspacePrefs;
    try {
      clean = sanitizeWorkspace(prefs, () => { error = "pw.groupingInvalid"; });
    } catch {
      const next = {...latest.current, error: "pw.storageInvalid"}; latest.current = next; setState(next);
      return false;
    }
    try { localStorage.setItem(key, JSON.stringify(clean)); }
    catch { error = "pw.storageFailed"; }
    if (scope === "local" && error !== "pw.storageFailed") {
      // Only retire the old sort after a durable write. A later save can retry cleanup.
      try { localStorage.removeItem(legacySortKey); } catch { /* The workspace already takes precedence. */ }
    }
    const next = { key, prefs: clean, error, owner, migrate: false }; latest.current = next; setState(next);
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
  return { key, prefs: visible.prefs, error: visible.error, isCurrent, update: (change: (p: WorkspacePrefs) => WorkspacePrefs) => {
    if (!isCurrent()) return false;
    const before = latest.current.prefs, after = change(before);
    return after === before || save(after);
  }, reset: () => save(latest.current.error === "pw.groupingInvalid" ? latest.current.prefs : newWorkspacePrefs(), true),
  retry: () => save(latest.current.prefs) };
}
