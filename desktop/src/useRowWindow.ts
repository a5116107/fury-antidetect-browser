// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffectEvent, useLayoutEffect, useRef, useState } from "react";

type Options = {from: number; buffer: number; estimate: number; selector: string};

/** Keep the two spacer rows in the same logical pixels as scrollTop, even at
 *  page zoom. Leave a few rows beyond either edge for wheel and keyboard input. */
export function useRowWindow(count: number, {from, buffer, estimate, selector}: Options) {
  const tableRef = useRef<HTMLTableElement>(null);
  const atEnd = useRef(false);
  const [rowHeight, setRowHeight] = useState(estimate);
  const [range, setRange] = useState({start: 0, end: 24});
  const windowed = count > from;

  // Keep one observer for the mounted table. A fold changes the item count,
  // and the next scroll or resize needs the latest count and measured height.
  const update = useEffectEvent((scroller: HTMLElement, table?: HTMLTableElement) => {
    let step = rowHeight;
    if (table) {
      const rows = table.querySelectorAll<HTMLTableRowElement>(selector);
      if (rows.length) {
        let sum = 0;
        rows.forEach(row => {sum += row.offsetHeight;});
        const average = sum / rows.length;
        if (average > 20 && Math.abs(average - step) > 2) {
          step = average;
          setRowHeight(step);
        }
      }
    }
    // A tall last slice can exceed the old estimate. Always render real rows
    // at the end so the next measurement can correct it.
    const height = scroller.clientHeight;
    const top = atEnd.current ? Math.max(0, count * step - height) : scroller.scrollTop;
    const start = Math.max(0, Math.min(count - 1, Math.floor(top / step)) - buffer);
    const end = Math.min(count, Math.ceil((top + height) / step) + buffer);
    setRange(old => old.start === start && old.end === end ? old : {start, end});
  });

  function reveal(index: number) {
    atEnd.current = false;
    const scroller = tableRef.current?.parentElement;
    if (!scroller) return;
    scroller.scrollTop = windowed ? Math.max(0, index - buffer) * rowHeight : 0;
    if (windowed) update(scroller);
  }

  useLayoutEffect(() => {
    const table = tableRef.current;
    const scroller = table?.parentElement;
    if (!windowed || !table || !scroller) return;
    const scroll = () => {
      // Both integer heights can round away from the fractional scroll offset.
      atEnd.current = scroller.scrollTop > 0 && scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop <= 2;
      update(scroller);
    };
    const keydown = (event: KeyboardEvent) => {
      // The scrollport owns these keys only while it has focus. Row controls
      // keep their own Home/End commands for reordering.
      if (event.target !== scroller || event.defaultPrevented || event.altKey || event.metaKey || event.shiftKey ||
          (event.key !== "Home" && event.key !== "End")) return;
      event.preventDefault();
      atEnd.current = event.key === "End";
      scroller.scrollTop = atEnd.current ? scroller.scrollHeight : 0;
      update(scroller);
    };
    const observer = new ResizeObserver(() => {
      if (atEnd.current) scroller.scrollTop = scroller.scrollHeight;
      update(scroller, table);
    });
    observer.observe(scroller);
    observer.observe(table);
    scroller.addEventListener("scroll", scroll, {passive: true});
    scroller.addEventListener("keydown", keydown);
    return () => {
      observer.disconnect();
      scroller.removeEventListener("scroll", scroll);
      scroller.removeEventListener("keydown", keydown);
    };
  }, [windowed]);

  // A fold can expand the list beneath the focused heading at the old end.
  // Only pin the edge across changes to row geometry for the same list.
  useLayoutEffect(() => {atEnd.current = false;}, [count]);

  useLayoutEffect(() => {
    const scroller = tableRef.current?.parentElement;
    if (scroller && windowed && atEnd.current && range.end === count) scroller.scrollTop = scroller.scrollHeight;
  }, [windowed, range, count, rowHeight]);

  return {tableRef, range, rowHeight, windowed, reveal};
}
