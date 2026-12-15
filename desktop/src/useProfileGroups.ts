// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { api, type ProfileGroupEdit, type ProfileGroupSnapshot, type Project } from "./api";
import { groupRef, type GroupScope } from "./profileGroups";

function accessLost(error: unknown) {
  return [401, 403, 404].includes((error as {status?: number})?.status ?? 0);
}

/** Shared metadata stays in Agent/Server. This cache never writes localStorage. */
export function useProfileGroups(operatorScope: string, project: Project | null, enabled: boolean) {
  const key = project && project.origin !== "shared" ? `${operatorScope}:${project.origin}:${project.id}` : "";
  // Returning to the same project must not reactivate its old callbacks.
  const owner = useMemo(() => ({key, enabled}), [key, enabled]);
  const activeOwner = useRef<typeof owner | null>(null);
  const reading = useRef<symbol | null>(null), writing = useRef(false), reviewRequired = useRef(false);
  useLayoutEffect(() => {
    activeOwner.current = owner;
    return () => {
      activeOwner.current = null;
      reading.current = null;
      writing.current = false;
      reviewRequired.current = false;
    };
  }, [owner]);
  const [state, setState] = useState<{ key: string; data: ProfileGroupSnapshot | null; error: unknown; loading: boolean; saving: boolean }>({ key: "", data: null, error: null, loading: false, saving: false });
  const latest = useRef(state);
  const publish = (value: typeof state) => {latest.current = value; setState(value);};
  const visible = state.key === key ? state : { key, data: null, error: null, loading: !!key, saving: false };
  const refresh = useCallback(async (background = false) => {
    if (!project || !key || !enabled || activeOwner.current !== owner || writing.current) return null;
    // Only an explicit read can acknowledge a failed edit in this view.
    if (background && (reading.current || reviewRequired.current)) return null;
    const request = Symbol();
    reading.current = request;
    const previous = latest.current.key === key ? latest.current : null;
    // Disabling a focused control on every poll drops keyboard focus. A write
    // still checks the revision and supersedes any pending read.
    if (!background || !previous?.data) {
      publish({ key, data: previous?.data ?? null, error: previous?.error ?? null, loading: true, saving: false });
    }
    try {
      const data = await api.profileGroups(project.id, project.origin as "local" | "team");
      if (reading.current === request) {
        reviewRequired.current = false;
        publish({ key, data, error: null, loading: false, saving: false });
        return data;
      }
    } catch (error) {
      if (reading.current === request) {
        publish({ key, data: accessLost(error) ? null : previous?.data ?? null, error, loading: false, saving: false });
      }
    } finally {
      if (reading.current === request) reading.current = null;
    }
    return null;
  }, [owner, project?.id, project?.origin]);
  useEffect(() => {
    if (!key || !enabled) return;
    void refresh();
    const timer = setInterval(() => void refresh(true), 5000);
    return () => clearInterval(timer);
  }, [key, enabled, refresh]);
  const apply = useCallback(async (change: ProfileGroupEdit["change"], expectedRevision?: number): Promise<ProfileGroupSnapshot | null> => {
    const snapshot = latest.current;
    if (!project || !key || !enabled || activeOwner.current !== owner || snapshot.key !== key || !snapshot.data || snapshot.error || writing.current) return null;
    writing.current = true; reading.current = null;
    const data = snapshot.data;
    publish({ key, data, error: null, loading: false, saving: true });
    try {
      const saved = await api.profileGroups(project.id, project.origin as "local" | "team", { expected_revision: expectedRevision ?? data.revision, change });
      if (activeOwner.current === owner) {publish({ key, data: saved, error: null, loading: false, saving: false }); return saved;}
      return null;
    } catch (error) {
      if (activeOwner.current === owner) {
        reviewRequired.current = true;
        publish({ key, data: accessLost(error) ? null : data, error, loading: false, saving: false });
      }
      return null;
    } finally { if (activeOwner.current === owner) writing.current = false; }
  }, [owner, project?.id, project?.origin]);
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
              const entries = old.key === key ? old.entries : {};
              return {key, entries: {...entries, [ref]: {data: accessLost(error) ? null : entries[ref]?.data ?? null, error}}};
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
