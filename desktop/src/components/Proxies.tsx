// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { Icon, IconButton } from "./Icon";
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type LocalProxy, type Profile } from "../api";
import { flag } from "../flag";
import { useI18n } from "../i18n";
import { useAsk } from "./Ask";
import { ProxyForm, addedByMe, proxyLock } from "./ProxyForm";
import { runProxyBatch } from "../proxyBatch";
import { ProxyPaste } from "./ProxyPaste";
import { PartnerCard } from "./Partner";
import { sortRows, useSort } from "../sort";
import { SortTh } from "./SortTh";
import { proxyExit, type ProxyAction } from "../proxyAction";

const SORT_KEYS = ["name", "address", "lastSeen", "usedBy"] as const;
type SortKey = (typeof SORT_KEYS)[number];

/** The proxies this machine knows about.
 *
 *  A section rather than a list buried in the profile editor, because an exit
 *  outlives the profile that first needed it: the same residential IP carries
 *  three accounts, and the place to see that is here — the "used by" column is
 *  the one number that matters, since several accounts behind one address is
 *  the oldest farm signal there is. */
export function Proxies({
  profiles,
  local,
  myEmail = null,
  canCheck,
  canRotate,
  onCheckProxy,
  onRotateProxy,
  proxyActionFor,
  onProxySaved,
}: {
  profiles: Profile[];
  local: boolean;
  myEmail?: string | null;
  canCheck: boolean;
  canRotate: boolean;
  onCheckProxy: (proxy: LocalProxy, checker?: string | null) => Promise<boolean>;
  onRotateProxy: (proxy: LocalProxy) => Promise<boolean>;
  proxyActionFor: (proxy: LocalProxy) => ProxyAction | undefined;
  onProxySaved: (id: string) => void;
}) {
  const { t, say } = useI18n();
  const { ask, dialog } = useAsk();
  const [rows, setRows] = useState<LocalProxy[]>([]);
  const [editing, setEditing] = useState<LocalProxy | null | undefined>(undefined);
  const [pasting, setPasting] = useState(false);
  const [shopping, setShopping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [checking, setChecking] = useState<{ done: number; total: number } | null>(null);

  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [checker, setChecker] = useState("quick");
  const [stopping, setStopping] = useState(false);
  const batch = useRef<AbortController | null>(null);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; batch.current?.abort(); }; }, []);
  const checkAll = async (selection = false) => {
    const list = rows.filter(p => (!selection || selected.has(p.id)) && proxyActionFor(p)?.status !== "pending");
    if (!canCheck || !list.length || batch.current) return;
    const abort = new AbortController(); batch.current = abort; setStopping(false);
    setChecking({ done: 0, total: list.length });
    try {
      await runProxyBatch(list, async p => { await onCheckProxy(p, checker || null); }, (done, total) => {
        if (alive.current) setChecking({ done, total });
      }, abort.signal);
    } catch (e) { if (alive.current) setError(say(e)); }
    finally {
      batch.current = null;
      if (alive.current) { setChecking(null); setStopping(false); await load(); }
    }
  };

  /** Local proxies whose password the keychain will not open now. They read
   *  back blank, and nothing used to say so: a tester re-typed every one after
   *  an update (15.10.2026). */
  const [unreadable, setUnreadable] = useState<string[]>([]);
  const [stillLocked, setStillLocked] = useState(false);

  const load = useCallback(async () => {
    try {
      const loaded = await api.proxies();
      setRows(loaded);
      setSelected(previous => new Set([...previous].filter(id => loaded.some(p => p.id === id))));
      setError(null);
    } catch (e) {
      setError(say(e));
    }
    if (local) {
      void api.vaultStatus().then((v) => setUnreadable(v.unreadable), () => {});
    }
  }, [local]);

  useEffect(() => {
    void load();
  }, [load]);

  // Counted once, not once per row per render: forty proxies over two
  // thousand profiles is eighty thousand comparisons on every sort.
  const used = new Map<string, number>();
  for (const p of profiles) if (p.proxy) used.set(p.proxy.id, (used.get(p.proxy.id) ?? 0) + 1);
  const usedBy = (id: string) => used.get(id) ?? 0;

  const sort = useSort<SortKey>("fury.sort.proxies", SORT_KEYS);
  const shown = sortRows(rows, sort, (p, key) => {
    switch (key) {
      case "name":
        return p.name;
      case "address":
        return [p.host, p.port];
      case "lastSeen": {
        // Where the exit is: country, then address. After "check all" the
        // result breaks ties within one exit, faster first, failed last.
        const action = proxyActionFor(p);
        const exit = proxyExit(action, { country: p.last_country, ip: p.last_ip });
        const check = action?.action === "check" ? action : undefined;
        return [exit?.country, exit?.ip, check?.status === "error" ? Number.MAX_SAFE_INTEGER : check?.ms ?? null];
      }
      case "usedBy":
        return usedBy(p.id);
    }
  });

  return (
    <>
      {dialog}
      <div className="toolbar">
        <button className="primary" onClick={() => setEditing(null)}>
          {t("px.newOne")}
        </button>
        <button onClick={() => setPasting(true)}>{t("bi.title")}</button>
        <label htmlFor="proxy-checker">{t("bi.checker")}</label>
        <select id="proxy-checker" value={checker} disabled={checking !== null} style={{ width: "auto" }} onChange={e => setChecker(e.target.value)}>
          <option value="quick">{t("bi.quick")}</option><option value="">{t("bi.default")}</option><option value="https://ipapi.co/json/">ipapi.co</option><option value="https://api.ipify.org?format=json">ipify (IP)</option>
        </select>
        {canCheck && rows.length > 0 && (
          <button className="ghost" disabled={checking !== null} onClick={() => void checkAll()}>
            {checking ? t("px.checkingN", { done: checking.done, total: checking.total }) : t("px.checkAll", { n: rows.length })}
          </button>
        )}
        {canCheck && selected.size > 0 && !checking && <button onClick={() => void checkAll(true)}>{t("bi.checkSelected", { n: selected.size })}</button>}
        {checking && <button disabled={stopping} onClick={() => { batch.current?.abort(); setStopping(true); }}>{t(stopping ? "bi.stopping" : "bi.stop")}</button>}
        {!checking && rows.some((p) => proxyActionFor(p)?.action === "check") && (
          <span className="muted small">
            {t("px.checkSummary", {
              ok: rows.filter((p) => proxyActionFor(p)?.action === "check" && (proxyActionFor(p)?.status === "ok" || proxyActionFor(p)?.proxyConnected)).length,
              bad: rows.filter((p) => proxyActionFor(p)?.action === "check" && proxyActionFor(p)?.status === "error" && !proxyActionFor(p)?.proxyConnected).length,
            })}
          </span>
        )}
        <div className="spacer" />
        {rows.length > 0 && (
          <button className="partnerBuy" aria-expanded={shopping} onClick={() => setShopping((v) => !v)}>
            <Icon name="tag" size={14} /> {t("partner.buy")} <span className="partnerPill">{t("partner.upTo")}</span>
          </button>
        )}
        <IconButton icon="refresh" label={t("bar.refresh")} onClick={() => void load()} />
      </div>

      {error && <div className="notice warnBar">{error}</div>}
      {unreadable.length > 0 && (
        <div className="notice warnBar">
          {t("px.vaultUnreadable", { n: unreadable.length, list: unreadable.join(", ") })}
          {stillLocked && <> {t("px.vaultStillLocked")}</>}{" "}
          <button
            className="linky"
            onClick={async () => {
              const v = await api.vaultStatus(true).catch(() => null);
              setStillLocked(v !== null && v.unreadable.length > 0);
              await load();
            }}
          >
            {t("px.vaultRetry")}
          </button>
        </div>
      )}

      {shopping && rows.length > 0 && <PartnerCard onHide={() => setShopping(false)} />}

      <div className="tableWrap">
        {rows.length === 0 ? (
          <div className="pad">
            <p className="empty">{t("px.none")}</p>
            <PartnerCard />
          </div>
        ) : (
          <table className="grid">
            <thead>
              <tr>
                <th><input type="checkbox" style={{ width: 14, height: 14, accentColor: "var(--accent)" }} aria-label={t("bi.selectAll")} disabled={checking !== null} checked={rows.length > 0 && rows.every(p => selected.has(p.id))} onChange={e => setSelected(new Set(e.target.checked ? rows.map(p => p.id) : []))} /></th>
                <SortTh k="name" sort={sort}>{t("px.label")}</SortTh>
                <SortTh k="address" sort={sort}>{t("px.address")}</SortTh>
                <SortTh k="lastSeen" sort={sort}>{t("px.lastSeen")}</SortTh>
                <SortTh k="usedBy" sort={sort} first="desc">{t("px.usedBy")}</SortTh>
                <th />
              </tr>
            </thead>
            <tbody>
              {shown.map((p) => {
                const action = proxyActionFor(p);
                const check = action?.action === "check" ? action : undefined;
                const rotation = action?.action === "rotate" ? action : undefined;
                const exit = proxyExit(action, { ip: p.last_ip, country: p.last_country });
                const checkLabel = check?.status === "pending" ? t("px.checking") : t("px.check");
                const checkTitle = check?.status === "ok"
                  ? t("px.checkOk", { ms: check.ms ?? 0 })
                  : check?.status === "error"
                    ? check.error ?? t("px.checkBad")
                    : checkLabel;
                const rotationLabel = rotation?.status === "pending" ? t("px.rotating") : t("px.rotateNow");
                const rotationTitle = rotation?.status === "error"
                    ? rotation.error ?? t("px.rotateFailed")
                    : rotationLabel;
                const locked = proxyLock(p, myEmail, t);
                return (
                <tr key={p.id}>
                  <td><input type="checkbox" style={{ width: 14, height: 14, accentColor: "var(--accent)" }} aria-label={p.name} disabled={checking !== null} checked={selected.has(p.id)} onChange={() => setSelected(s => { const next = new Set(s); next.has(p.id) ? next.delete(p.id) : next.add(p.id); return next; })} /></td>
                  <td>
                    <div className="name">{p.name}</div>
                    <div className="muted small">
                      {p.kind}
                      {p.added_by && <> · {addedByMe(p, myEmail) ? t("px.addedByYou") : t("px.addedBy", { who: p.added_by })}</>}
                    </div>
                  </td>
                  <td className="mono">
                    {p.host}:{p.port}
                    {p.username && <div className="muted small">{p.username}</div>}
                  </td>
                  <td className="muted small">
                    {exit?.ip ?? "—"}
                    {exit?.country && (
                      <>
                        {" · "}
                        <span className="flag">{flag(exit.country)}</span> {exit.country}
                      </>
                    )}
                    {check?.status === "pending" && check.afterRotation && <div>{t("px.checking")}</div>}
                    {check?.status === "ok" && <div className="ok">{t("px.checkOk", { ms: check.ms ?? 0 })}<div>{[exit?.region, exit?.city, exit?.timezone ?? p.last_timezone].filter(Boolean).join(" · ")}</div></div>}
                    {check?.checkerCountry && <div title={t("px.serverInWhy")}>{t("px.serverIn", { country: check.checkerCountry })}</div>}
                    {check?.status === "error" && (
                      <div className="warn" title={check.error}>
                        {check.proxyConnected
                          ? t(check.checkerStatus === 429 ? "bi.checkerLimited" : "bi.checkerFailed", { status: check.checkerStatus ?? "—" })
                          : check.error ?? t(check.errorCode === "noIp" ? "px.checkNoIp" : "px.checkBad")}
                        {check.suggestedKind && <div>{t("bi.protocolSuggestion", { kind: check.suggestedKind })} <button className="linky" onClick={() => setEditing(p)}>{t("bi.inspect")}</button></div>}
                      </div>
                    )}
                    {rotation?.status === "error" && <div className="warn" title={rotation.error}>{rotation.error ?? t("px.rotateFailed")}</div>}
                  </td>
                  <td className="muted">
                    {usedBy(p.id) === 0 ? "—" : t("px.usedByN", { n: usedBy(p.id) })}
                  </td>
                  <td className="actions">
                    <div>
                      {/* The same two icons a profile row has, in the same
                          places: one table's pencil is every table's pencil. */}
                      {canCheck && (
                        <IconButton
                          icon="probe"
                          label={checkLabel}
                          title={checkTitle}
                          disabled={checking !== null || action?.status === "pending"}
                          onClick={() => void onCheckProxy(p, checker || null)}
                        />
                      )}
                      {canRotate && !!p.rotate_url && locked === null && (
                        <IconButton
                          icon="refresh"
                          label={rotationLabel}
                          title={rotationTitle}
                          disabled={checking !== null || action?.status === "pending"}
                          onClick={() => void onRotateProxy(p)}
                        />
                      )}
                      <IconButton icon="pencil" label={t("row.edit")} onClick={() => setEditing(p)} />
                      <IconButton
                        icon="trash"
                        danger
                        label={t("row.delete")}
                        title={locked ?? undefined}
                        disabled={locked !== null}
                        onClick={async () => {
                          const go = await ask({
                            title: t("row.delete"),
                            detail: t("px.confirmDelete", { name: p.name }),
                            confirmLabel: t("ui.delete"),
                            danger: true,
                          });
                          if (go === null) return;
                          try {
                            await api.deleteProxy(p.id);
                          } catch (e) {
                            setError(say(e));
                          }
                          await load();
                        }}
                      />
                    </div>
                  </td>
                </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>

      {editing !== undefined && (
        <ProxyForm
          editing={editing}
          myEmail={myEmail}
          onClose={() => setEditing(undefined)}
          onSaved={async (id) => {
            onProxySaved(id);
            setEditing(undefined);
            await load();
          }}
        />
      )}

      {pasting && (
        <ProxyPaste onClose={() => setPasting(false)} onSaved={() => void load()} />
      )}
    </>
  );
}
