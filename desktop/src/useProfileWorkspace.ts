// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { newWorkspacePrefs, sanitizeWorkspace, type WorkspacePrefs } from "./profileWorkspace";

/** Per-operator presentation preferences, never a second profile inventory. */
export function useProfileWorkspace(scope: string) {
  const key = `fury.workspace.profiles:${scope}`;
  const read = () => {
    try {
      const raw = localStorage.getItem(key);
      let groupingRecovered = false;
      const prefs = raw ? sanitizeWorkspace(JSON.parse(raw), () => { groupingRecovered = true; }) : newWorkspacePrefs();
      // Migrate the old global profile sort once, into this machine's local
      // presentation scope; never reuse it for another operator's account.
      if (!raw && scope === "local") {
        const legacy = localStorage.getItem("fury.sort.profiles");
        if (legacy) {
          const migrated = sanitizeWorkspace({ ...prefs, sort: JSON.parse(legacy) });
          localStorage.setItem(key, JSON.stringify(migrated));
          localStorage.removeItem("fury.sort.profiles");
          return { key, prefs: migrated, error: "" };
        }
      }
      return { key, prefs, error: groupingRecovered ? "pw.groupingInvalid" : "" };
    } catch { return { key, prefs: newWorkspacePrefs(), error: "pw.storageInvalid" }; }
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
  useEffect(() => {
    owner.live = true;
    setState(latest.current);
    return () => { owner.live = false; };
  }, [owner]);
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
    const next = { key, prefs: clean, error, owner }; latest.current = next; setState(next);
    return true;
  };
  return { ...visible, isCurrent, update: (change: (p: WorkspacePrefs) => WorkspacePrefs) => {
    if (!isCurrent()) return false;
    const before = latest.current.prefs, after = change(before);
    return after === before || save(after);
  }, reset: () => save(latest.current.error === "pw.groupingInvalid" ? latest.current.prefs : newWorkspacePrefs(), true),
  retry: () => save(latest.current.prefs) };
}
