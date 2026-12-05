// SPDX-License-Identifier: AGPL-3.0-or-later
import type { DragEvent } from "react";
import { useI18n } from "../i18n";
import type { ReorderPosition } from "../profileGroups";

/** The same ordinary and keyboard actions for groups and environments. */
export function ProfileOrderControl({ name, enabled, first, last, onMove, onDragStart, onDragEnd }: {
  name: string; enabled: boolean; first: boolean; last: boolean;
  onMove: (position: ReorderPosition) => void;
  onDragStart: (event: DragEvent<HTMLElement>) => void; onDragEnd: () => void;
}) {
  const {t} = useI18n();
  return <span className="profileOrderControls" title={t(enabled ? "pg.orderHelp" : "pg.orderGuard")}>
    <details className="profileOrderMenu" onKeyDown={event => {
      if (event.key === "Escape") {event.currentTarget.open = false; event.stopPropagation(); return;}
      if (event.target !== event.currentTarget.querySelector("summary")) return;
      const action = {ArrowUp: "up", ArrowDown: "down", Home: "top", End: "bottom"}[event.key] as ReorderPosition | undefined;
      if (action) {event.preventDefault(); event.stopPropagation(); if (enabled) onMove(action);}
    }}>
      <summary role="button" aria-label={t("pg.order", {name})} aria-disabled={!enabled} data-order-handle
        draggable={enabled} onClick={e => {if (!enabled) e.preventDefault();}}
        onDragStart={onDragStart} onDragEnd={onDragEnd}>⠿</summary>
      <div className="profileOrderOptions">{(["top", "bottom"] as const).map(position => <button key={position}
        className="ghost small" disabled={!enabled || (position === "top" ? first : last)}
        aria-label={t(position === "top" ? "pg.moveTop" : "pg.moveBottom", {name})}
        onClick={e => {e.currentTarget.closest("details")!.open = false; onMove(position);}}>{t(position === "top" ? "pg.top" : "pg.bottom")}</button>)}</div>
    </details>
    <button className="ghost small" disabled={!enabled || first} aria-label={t("pg.moveUp", {name})} onClick={() => onMove("up")}>↑</button>
    <button className="ghost small" disabled={!enabled || last} aria-label={t("pg.moveDown", {name})} onClick={() => onMove("down")}>↓</button>
  </span>;
}
