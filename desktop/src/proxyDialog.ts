// SPDX-License-Identifier: AGPL-3.0-or-later
import { useEffect, useRef } from "react";
/** Local modal focus/keyboard contract; no changes to unrelated app dialogs. */
export function useProxyDialog<T extends HTMLElement = HTMLDivElement>(close: () => void, enabled=true) {
  const root=useRef<T>(null);
  const callback=useRef(close); callback.current=close;
  useEffect(() => {
    if(!enabled)return;
    const previous=document.activeElement as HTMLElement | null;
    const dialog=root.current;
    if (dialog && !dialog.contains(document.activeElement)) dialog.querySelector<HTMLElement>('button:not(:disabled),input:not(:disabled),textarea:not(:disabled),select:not(:disabled)')?.focus();
    const key=(e:KeyboardEvent) => {
      if (e.target instanceof Element && e.target.closest('[role="dialog"]') !== dialog) return;
      if(e.key === "Escape") {e.preventDefault();callback.current();}
      if(e.key === "Tab" && dialog) {
        const items=[...dialog.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),textarea:not(:disabled),select:not(:disabled),summary,[tabindex="0"]')].filter(e=>e.getClientRects().length);
        const first=items[0], last=items.at(-1);
        if(e.shiftKey&&document.activeElement===first){e.preventDefault();last?.focus();}
        else if(!e.shiftKey&&document.activeElement===last){e.preventDefault();first?.focus();}
      }
    };
    dialog?.addEventListener("keydown",key);
    return ()=>{dialog?.removeEventListener("keydown",key);previous?.isConnected&&previous.focus();};
  },[enabled]);
  return root;
}
