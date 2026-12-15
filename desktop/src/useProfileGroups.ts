// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type ProfileGroupEdit, type ProfileGroupSnapshot, type Project } from "./api";
import { groupRef, type GroupScope } from "./profileGroups";

/** Shared metadata stays in Agent/Server. This cache never writes localStorage. */
export function useProfileGroups(operatorScope: string, project: Project | null, enabled: boolean) {
  const key = project && project.origin !== "shared" ? `${operatorScope}:${project.origin}:${project.id}` : "";
  const current = useRef(key); current.current = key;
  const epoch = useRef(0), writing = useRef(false), reviewRequired = useRef("");
  const [state, setState] = useState<{ key: string; data: ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean }>({ key: "", data: null, error: null, loading: false, saving: false });
  const latest = useRef(state); latest.current = state;
  const publish = (value: typeof state) => {latest.current = value; setState(value);};
  const visible = state.key === key ? state : { key, data: null, error: null, loading: !!key, saving: false };
  const refresh = useCallback(async () => {
    if (!project || !key || !enabled || writing.current) return null;
    const request = ++epoch.current;
    setState(old => ({ key, data: old.key === key ? old.data : null, error: old.key === key ? old.error : null, loading: true, saving: false }));
    try {
      const data = await api.profileGroups(project.id, project.origin as "local" | "team");
      if (current.current === key && epoch.current === request) {
        reviewRequired.current = "";
        publish({ key, data, error: null, loading: false, saving: false });
        return data;
      }
    } catch (error) {
      const denied = [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
      if (current.current === key && epoch.current === request) publish({ ...latest.current, key, data: denied ? null : latest.current.data, error, loading: false });
    }
    return null;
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
  const apply = useCallback(async (change: ProfileGroupEdit["change"], expectedRevision?: number): Promise<ProfileGroupSnapshot | null> => {
    const snapshot = latest.current;
    if (!project || !key || snapshot.key !== key || !snapshot.data || snapshot.error || writing.current) return null;
    writing.current = true; ++epoch.current;
    const data = snapshot.data;
    publish({ key, data, error: null, loading: false, saving: true });
    try {
      const saved = await api.profileGroups(project.id, project.origin as "local" | "team", { expected_revision: expectedRevision ?? data.revision, change });
      if (current.current === key) {publish({ key, data: saved, error: null, loading: false, saving: false }); return saved;}
      return null;
    } catch (error) {
      const denied = [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
      if (current.current === key) {
        reviewRequired.current = key;
        publish({ key, data: denied ? null : data, error, loading: false, saving: false });
      }
      return null;
    } finally { writing.current = false; }
  }, [key, project?.id, project?.origin]);
  return { ...visible, refresh, apply };
}

/** Read-only master-view metadata. A small worker pool and completion-based
 *  polling avoid one unbounded request per project on every React render. */
export function useProfileGroupOverview(operatorScope: string, scopes: GroupScope[], enabled: boolean) {
  const key = JSON.stringify([operatorScope, scopes.map(p => groupRef(p, null))]);
  const [state, setState] = useState<{key: string; entries: Record<string, {data: ProfileGroupSnapshot | null; error?: unknown}>}>({key: "", entries: {}});
  useEffect(() => {
    if (!enabled || !scopes.length) return;
    let stopped = false, timer: ReturnType<typeof setTimeout>;
    const cycle = async () => {
      let index = 0;
      const worker = async () => {
        while (!stopped && index < scopes.length) {
          const scope = scopes[index++], ref = groupRef(scope, null);
          try {
            const data = await api.profileGroups(scope.id, scope.origin as "local" | "team");
            if (!stopped) setState(old => ({key, entries: {...(old.key === key ? old.entries : {}), [ref]: {data}}}));
          } catch (error) {
            if (!stopped) setState(old => {
              const denied = [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
              const entries = old.key === key ? old.entries : {};
              return {key, entries: {...entries, [ref]: {data: denied ? null : entries[ref]?.data ?? null, error}}};
            });
          }
        }
      };
      await Promise.all(Array.from({length: Math.min(4, scopes.length)}, worker));
      if (!stopped) timer = setTimeout(() => void cycle(), 5000);
    };
    void cycle();
    return () => {stopped = true; clearTimeout(timer);};
  }, [key, enabled]);
  return useMemo(() => scopes.map(project => ({project, ...(state.key === key ? state.entries[groupRef(project, null)] : undefined) ?? {data: null}})), [scopes, key, state]);
}
