// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type ProfileGroupEdit, type ProfileGroupSnapshot, type Project } from "./api";

/** Shared metadata stays in Agent/Server. This cache never writes localStorage. */
export function useProfileGroups(operatorScope: string, project: Project | null, enabled: boolean) {
  const key = project && project.origin !== "shared" ? `${operatorScope}:${project.origin}:${project.id}` : "";
  const current = useRef(key); current.current = key;
  const epoch = useRef(0), writing = useRef(false), reviewRequired = useRef("");
  const [state, setState] = useState<{ key: string; data: ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean }>({ key: "", data: null, error: null, loading: false, saving: false });
  const visible = state.key === key ? state : { key, data: null, error: null, loading: !!key, saving: false };
  const refresh = useCallback(async () => {
    if (!project || !key || !enabled || writing.current) return;
    const request = ++epoch.current;
    setState(old => ({ key, data: old.key === key ? old.data : null, error: old.key === key ? old.error : null, loading: true, saving: false }));
    try {
      const data = await api.profileGroups(project.id, project.origin as "local" | "team");
      if (current.current === key && epoch.current === request) {
        reviewRequired.current = "";
        setState({ key, data, error: null, loading: false, saving: false });
      }
    } catch (error) {
      const denied = [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
      if (current.current === key && epoch.current === request) setState(old => ({ ...old, key, data: denied ? null : old.data, error, loading: false }));
    }
  }, [key, enabled, project?.id, project?.origin]);
  useEffect(() => {
    ++epoch.current;
    if (!key || !enabled) return;
    // A timer is not the operator's acknowledgement of a failed write. Keep
    // the draft and error until an explicit refresh reads the new revision.
    const poll = () => { if (reviewRequired.current !== key) void refresh(); };
    poll();
    const timer = setInterval(poll, 5000);
    return () => { clearInterval(timer); ++epoch.current; };
  }, [key, enabled, refresh]);
  const apply = async (change: ProfileGroupEdit["change"]): Promise<boolean> => {
    if (!project || !key || !visible.data || visible.error || visible.loading || writing.current) return false;
    writing.current = true; ++epoch.current;
    const data = visible.data;
    setState({ key, data, error: null, loading: false, saving: true });
    try {
      const saved = await api.profileGroups(project.id, project.origin as "local" | "team", { expected_revision: data.revision, change });
      if (current.current === key) setState({ key, data: saved, error: null, loading: false, saving: false });
      return current.current === key;
    } catch (error) {
      const denied = [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
      if (current.current === key) {
        reviewRequired.current = key;
        setState({ key, data: denied ? null : data, error, loading: false, saving: false });
      }
      return false;
    } finally { writing.current = false; }
  };
  return { ...visible, refresh, apply };
}
