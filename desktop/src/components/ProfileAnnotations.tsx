// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef, useState } from "react";
import { api, ApiError, type Profile } from "../api";
import { useI18n } from "../i18n";
import { applyMetadata, metadataOf, metadataValid, profileKey, sameMetadata, type MetadataChanges, type MetadataSnapshot } from "../profileWorkspace";
import { useProxyDialog } from "../proxyDialog";
import { useAsk } from "./Ask";

type State = "pending" | "saved" | "failed" | "unchanged" | "undone" | "undoFailed";
interface Row { profile: Profile; before: MetadataSnapshot; after: MetadataSnapshot; state: State; error?: string; conflict?: boolean; denied?: boolean }
export function ProfileAnnotations({ profiles, onClose, onRefresh, onBusy }: { profiles: Profile[]; onClose: () => void; onRefresh: () => Promise<Profile[] | void>; onBusy: (value: boolean) => void }) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const [stageOn, setStageOn] = useState(false), [tagsOn, setTagsOn] = useState(false), [notesOn, setNotesOn] = useState(false);
  const [stage, setStage] = useState(""), [tags, setTags] = useState(""), [notes, setNotes] = useState("");
  const [mode, setMode] = useState("replace");
  const [rows, setRows] = useState<Row[] | null>(null);
  const [busy, setBusy] = useState(false), [progress, setProgress] = useState(0), [error, setError] = useState("");
  const [submitted, setSubmitted] = useState(false), [undoMode, setUndoMode] = useState(false);
  const stop = useRef(false), lock = useRef(false);
  useEffect(() => () => { stop.current = true; }, []);
  const changed = stageOn || tagsOn || notesOn;
  const close = async () => {
    if (lock.current) return;
    if (changed && !submitted && await ask({ title: t("pw.discard"), detail: t("pw.discardDetail"), confirmLabel: t("ux.draftDiscard"), danger: true }) === null) return;
    onClose();
  };
  const modal = useProxyDialog(() => void close());
  const patchFor = (p: Profile): MetadataChanges => {
    const supplied = tags.split(",").map(s => s.trim()).filter(Boolean);
    return { ...(stageOn ? { status: stage } : {}), ...(notesOn ? { notes } : {}), ...(tagsOn ? { tags: mode === "append" ? [...new Set([...p.tags, ...supplied])] : mode === "remove" ? p.tags.filter(s => !supplied.includes(s)) : supplied } : {}) };
  };
  const preview = (source: Profile[]) => {
    if (!source.length || source.some(p => !metadataValid(patchFor(p)))) { setError(t("pw.invalid")); return; }
    setRows(source.map(profile => {
      const before = metadataOf(profile), after = applyMetadata(before, patchFor(profile));
      const denied = profile.origin === "shared" || !profile.permissions.includes("edit_profile");
      return { profile, before, after, state: denied ? "failed" : sameMetadata(before, after) ? "unchanged" : "pending", denied, error: denied ? t("pw.noPermission") : undefined };
    }));
    setError(""); setSubmitted(false); setUndoMode(false);
  };
  const run = async (undo: boolean) => {
    if (!rows || lock.current) return;
    lock.current = true; stop.current = false; setBusy(true); onBusy(true); setError(""); setProgress(0); setSubmitted(true); setUndoMode(undo);
    const next = rows.map(r => ({ ...r }));
    try {
      let done = 0;
      for (const row of next) {
        if (stop.current) break;
        if (row.denied || row.conflict || (undo ? !["saved", "undoFailed"].includes(row.state) : !["pending", "failed"].includes(row.state))) continue;
        try {
          const expected = undo ? row.after : row.before;
          const changes = undo ? row.before : Object.fromEntries(Object.entries(row.after).filter(([k, v]) => JSON.stringify(v) !== JSON.stringify(row.before[k as keyof MetadataSnapshot])));
          const result = await api.patchProfileMetadata(row.profile.id, expected, changes, row.profile.origin);
          if (!sameMetadata(result.current, undo ? row.before : row.after)) throw new Error(t("pw.changed"));
          row.state = undo ? "undone" : "saved"; row.error = undefined;
        } catch (e) {
          row.state = undo ? "undoFailed" : "failed";
          row.conflict = e instanceof ApiError && (e.status === 409 || e.status === 404 || e.code === "pw.changed");
          row.error = row.conflict ? t(undo ? "pw.undoChanged" : "pw.changed") : say(e);
        }
        setProgress(++done); setRows(next.map(r => ({ ...r })));
      }
      try { if (!await onRefresh()) setError(t("pw.refreshError")); } catch { setError(t("pw.refreshError")); }
    } finally { lock.current = false; setBusy(false); onBusy(false); }
  };
  const refresh = async () => {
    try {
      const current = await onRefresh();
      if (!current) throw new Error();
      const byKey = new Map(current.map(p => [profileKey(p), p]));
      setRows(previous => previous?.map(row => {
        // Completed items retain their original undo boundary. Refresh reviews
        // only unapplied conflicts, never reapplies an already successful item.
        if (!row.conflict || row.state === "saved") return row;
        const p = byKey.get(profileKey(row.profile));
        if (!p) return { ...row, denied: true, error: t("pw.changed") };
        const before = metadataOf(p), after = applyMetadata(before, patchFor(p));
        const denied = p.origin === "shared" || !p.permissions.includes("edit_profile");
        return { profile: p, before, after, state: denied ? "failed" : sameMetadata(before, after) ? "unchanged" : "pending", denied, conflict: false, error: denied ? t("pw.noPermission") : undefined };
      }) ?? null);
      setError("");
    } catch { setError(t("pw.refreshError")); }
  };
  const summary = rows && { saved: rows.filter(r => r.state === "saved").length, failed: rows.filter(r => ["failed", "undoFailed"].includes(r.state)).length, pending: rows.filter(r => r.state === "pending").length };
  const available = rows?.some(r => !r.denied && !r.conflict && ["pending", "failed"].includes(r.state));
  return <>{dialog}<div className="scrim" onMouseDown={e => e.target === e.currentTarget && void close()}><div className="modal profileAnnotations" ref={modal} role="dialog" aria-modal="true" aria-labelledby="annotations-title">
    <header className="modalHead"><h2 id="annotations-title">{t("pw.bulkTitle")} · {profiles.length}</h2><p className="hint">{t("pw.bulkHint")}</p></header>
    <div className="profileAnnotationsBody">
      {!rows ? <fieldset disabled={busy} className="profileAnnotationFields">
        <label className="profileFieldToggle"><input type="checkbox" checked={stageOn} onChange={e => setStageOn(e.target.checked)} />{t("pw.changeField", { field: t("pw.stage") })}</label>
        {stageOn && <input id="annotations-stage" aria-label={t("pw.stage")} value={stage} onChange={e => setStage(e.target.value)} />}
        <label className="profileFieldToggle"><input type="checkbox" checked={tagsOn} onChange={e => setTagsOn(e.target.checked)} />{t("pw.changeField", { field: t("pw.tags") })}</label>
        {tagsOn && <><select aria-label={t("pw.tags")} value={mode} onChange={e => setMode(e.target.value)}><option value="replace">{t("pw.replace")}</option><option value="append">{t("pw.append")}</option><option value="remove">{t("pw.remove")}</option></select><input id="annotations-tags" aria-label={t("pw.tagsHint")} value={tags} onChange={e => setTags(e.target.value)} /><p className="hint">{t("pw.tagsHint")}</p></>}
        <label className="profileFieldToggle"><input type="checkbox" checked={notesOn} onChange={e => setNotesOn(e.target.checked)} />{t("pw.changeField", { field: t("pw.notes") })}</label>
        {notesOn && <textarea id="annotations-notes" aria-label={t("pw.notes")} value={notes} onChange={e => setNotes(e.target.value)} rows={4} />}
      </fieldset> : <><table className="grid annotationPreview"><thead><tr><th>{t("col.name")}</th><th>{t("pw.before")}</th><th>{t("pw.after")}</th><th>{t("col.status")}</th></tr></thead><tbody>{rows.map(row => <tr key={profileKey(row.profile)}><td>{row.profile.name}</td><td><Metadata value={row.before} /></td><td><Metadata value={row.after} /></td><td><span>{t(`pw.${row.state}`)}</span>{row.error && <p className="error">{row.error}</p>}</td></tr>)}</tbody></table>
        {summary && <p className="profileBatchSummary" role="status">{t("pw.summary", summary)}</p>}
        {busy && <p role="status">{t("pw.progress", { done: progress, total: rows.length })}</p>}
        {submitted && <p className="hint">{t("pw.undoHint")}</p>}
      </>}
      {error && <p className="error" role="alert">{error}</p>}
    </div><footer className="modalFoot"><button disabled={busy} onClick={() => void close()}>{t(submitted ? "pw.closeResult" : "ui.cancel")}</button><div className="spacer" />
      {!rows && <button className="primary" disabled={!changed} onClick={() => preview(profiles)}>{t("pw.preview")}</button>}
      {rows && !submitted && <button disabled={busy} onClick={() => setRows(null)}>{t("pw.back")}</button>}
      {!undoMode && rows?.some(r => r.conflict) && <button disabled={busy} onClick={() => void refresh()}>{t("pw.refreshPreview")}</button>}
      {rows && available && !undoMode && <button className="primary" disabled={busy} onClick={() => void run(false)}>{t(submitted ? "pw.retry" : "pw.apply")}</button>}
      {rows?.some(r => ["saved", "undoFailed"].includes(r.state) && !r.conflict) && <button disabled={busy} onClick={() => void run(true)}>{t("pw.undo")}</button>}
      {busy && <button onClick={() => { stop.current = true; }}>{t("pw.cancelQueue")}</button>}
    </footer>
  </div></div></>;
}
function Metadata({ value }: { value: MetadataSnapshot }) { return <div className="annotationValue"><span>{value.status || "—"}</span><span>{value.tags.join(", ") || "—"}</span><span>{value.notes || "—"}</span></div>; }
