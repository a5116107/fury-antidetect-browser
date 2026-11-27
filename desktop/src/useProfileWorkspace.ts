// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { newWorkspacePrefs, sanitizeWorkspace, type WorkspacePrefs } from "./profileWorkspace";

/** Per-operator presentation preferences, never a second profile inventory. */
export function useProfileWorkspace(scope: string) {
  const key = `fury.workspace.profiles:${scope}`;
  const read = () => {
    try {
      const raw = localStorage.getItem(key);
      const prefs = raw ? sanitizeWorkspace(JSON.parse(raw)) : newWorkspacePrefs();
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
      return { key, prefs, error: "" };
    } catch { return { key, prefs: newWorkspacePrefs(), error: "pw.storageInvalid" }; }
  };
  const [state, setState] = useState(read);
  const latest = useRef(state); latest.current = state;
  useEffect(() => { const value = read(); latest.current = value; setState(value); }, [key]);
  const visible = state.key === key ? state : { key, prefs: newWorkspacePrefs(), error: "" };
  const save = (prefs: WorkspacePrefs) => {
    let error = "";
    try { localStorage.setItem(key, JSON.stringify(sanitizeWorkspace(prefs))); }
    catch { error = "pw.storageFailed"; }
    const next = { key, prefs, error }; latest.current = next; setState(next);
  };
  return { ...visible, save, update: (change: (p: WorkspacePrefs) => WorkspacePrefs) => save(change(latest.current.key === key ? latest.current.prefs : visible.prefs)),
    reset: () => save(newWorkspacePrefs()), retry: () => save(visible.prefs) };
}
