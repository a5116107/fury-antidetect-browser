// SPDX-License-Identifier: AGPL-3.0-or-later
import { useRef, useState } from "react";
import { api, type ProfileGroupSnapshot, type Project } from "../api";
import { useI18n } from "../i18n";
import { orderedGroupNodes } from "../profileGroups";
import { useAsk } from "./Ask";

export interface CreationGroupContext { project: Project; data: ProfileGroupSnapshot; initial: string | null }
interface PendingGroup {context: CreationGroupContext; target: string; ids: string[]}

/** Creation still uses the existing single-item/batch/import path. Grouping is
 *  an explicit second step: retain known created IDs on failure and retry only
 *  that step, never run creation or import again. */
export function useCreatedProfileGroup(context: CreationGroupContext | null | undefined, projectId: string | null, origin: string) {
  const {t} = useI18n(); const {ask, dialog} = useAsk();
  // Keep the user's destination intent if permissions are revoked while the
  // form is open. Fresh domain calls enforce rights; dropping the context
  // would silently create ungrouped instead of reporting the failed step.
  const openedContext = useRef(context);
  const [target, setTarget] = useState(context?.initial ?? null), [pending, setPending] = useState<PendingGroup | null>(null);
  const [targetName, setTargetName] = useState(context?.data.groups.find(g => g.id === context.initial)?.name ?? "");
  const [busy, setBusy] = useState(false), [message, setMessage] = useState(""); const lock = useRef(false), consumed = useRef(false);
  const source = context ?? openedContext.current;
  const available = source?.project.id === projectId && source.project.origin === origin ? source : null;
  const apply = async (request: PendingGroup) => {
    if (lock.current) return false;
    lock.current = true; setBusy(true); setMessage("");
    try {
      const {context, target, ids} = request;
      let snapshot = await api.profileGroups(context.project.id, context.project.origin as "local" | "team");
      if (!snapshot.groups.some(g => g.id === target)) throw new Error("groups.missing");
      const members = new Map(snapshot.members.map(m => [m.profile_id, m]));
      // A retry after an unknown response can acknowledge the intended result,
      // but does not override another actor's intervening group assignment.
      if (ids.some(id => !members.has(id) || (members.get(id)!.group_id !== null && members.get(id)!.group_id !== target))) throw new Error("groups.changed");
      const remaining = ids.filter(id => members.get(id)!.group_id !== target);
      for (let start = 0; start < remaining.length; start += 1000) {
        const batch = remaining.slice(start, start + 1000);
        snapshot = await api.profileGroups(context.project.id, context.project.origin as "local" | "team", {expected_revision: snapshot.revision, change: {action: "assign", profile_ids: batch, group_id: target}});
        if (!batch.every(id => snapshot.members.some(m => m.profile_id === id && m.group_id === target))) throw new Error("groups.changed");
      }
      setPending(null); setMessage(t("pg.createdGrouped", {n: ids.length})); return true;
    } catch {
      setPending(request); setMessage(t("pg.createdPending", {n: request.ids.length, name: targetName})); return false;
    } finally {lock.current = false; setBusy(false);}
  };
  const finish = async (created: unknown[]) => {
    consumed.current = true;
    if (!available || target === null || !created.length) return true;
    const ids = created.map(item => typeof item === "string" ? item : (item as {id?: string})?.id).filter((id): id is string => typeof id === "string" && !!id);
    if (ids.length !== created.length || new Set(ids).size !== ids.length) {setMessage(t("pg.createdUnknown")); return false;}
    return await apply({context: available, target, ids});
  };
  const close = async (done: () => void) => {
    if (lock.current) return;
    if (pending && await ask({title: t("pg.createdClose"), detail: t("pg.createdPending", {n: pending.ids.length, name: targetName}), confirmLabel: t("ui.close")}) === null) return;
    done();
  };
  const control = (done: () => void | Promise<void>, disabled: boolean) => <>{dialog}{(available || message) && <div className="createdProfileGroup">
    {available && <label>{t("pg.creationGroup")}<select aria-label={t("pg.creationGroup")} value={target ?? "~ungrouped"} disabled={disabled || busy || !!pending || consumed.current} onChange={e => {setTarget(e.target.value === "~ungrouped" ? null : e.target.value); setTargetName(available.data.groups.find(g => g.id === e.target.value)?.name ?? "");}}>
      <option value="~ungrouped">{t("pg.ungrouped")}</option>{orderedGroupNodes(available.data).map(g => <option key={g.id} value={g.id}>{g.path}</option>)}
      {target && !available.data.groups.some(g => g.id === target) && <option value={target}>{targetName} · {t("groups.missing")}</option>}
    </select></label>}
    {message && <p role="status" className={pending ? "warn" : "hint"}>{message}</p>}
    {pending && <button disabled={disabled || busy} onClick={async () => {if (await apply(pending)) await done();}}>{t(busy ? "pg.moving" : "pg.retryCreatedGroup")}</button>}
  </div>}</>;
  return {finish, close, control, pending: !!pending || (consumed.current && !!message), consumed: consumed.current, busy};
}
