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
      if (e.defaultPrevented) return;
      if (e.target instanceof Element && e.target.closest('[role="dialog"]') !== dialog) return;
      if(e.key === "Escape") {e.preventDefault();callback.current();}
      // WebKitGTK can report Shift+Tab as an unidentified key with code Tab.
      const tab = e.key === "Tab" || (e.key === "Unidentified" && e.code === "Tab");
      if(tab && !e.defaultPrevented && !e.altKey && !e.ctrlKey && !e.metaKey && dialog) {
        const items=[...dialog.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled),textarea:not(:disabled),select:not(:disabled),summary,[tabindex="0"]')].filter(e=>e.getClientRects().length);
        const first=items[0], last=items.at(-1);
        if(e.shiftKey&&document.activeElement===first){e.preventDefault();last?.focus();}
        else if(!e.shiftKey&&document.activeElement===last){e.preventDefault();first?.focus();}
      }
    };
    // React handles child keys at its root. Listen after that bubble so an
    // open Select can consume Escape before the owning dialog closes.
    document.addEventListener("keydown",key);
    return ()=>{document.removeEventListener("keydown",key);previous?.isConnected&&previous.focus();};
  },[enabled]);
  return root;
}
