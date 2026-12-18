// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { useI18n } from "../i18n";

interface Request {
  title: string;
  detail?: string;
  /** Present for a prompt; absent for a plain confirmation. */
  placeholder?: string;
  initial?: string;
  confirmLabel: string;
  danger?: boolean;
  /** A password: typed into a field that does not show it. */
  secret?: boolean;
  scroll?: boolean;
}

/** Confirmations and prompts, drawn by the application.
 *
 *  Not `window.confirm`. wry ships no JavaScript dialog delegate at all — no
 *  alert, no confirm, no prompt — and WKWebView answers `false` and `null`
 *  immediately when the host does not implement those panels. So every native
 *  dialog in this app was a silent no-op: pressing Delete did nothing, and
 *  creating a project did nothing, with no error anywhere to explain it.
 *
 *  Drawing them here is what the app should have done regardless. A system
 *  dialog cannot be translated with the rest of the interface, ignores the
 *  theme, and says "localhost wants to…" in a window that is not a browser. */
export function useAsk(): {
  ask: (req: Request) => Promise<string | null>;
  cancel: () => void;
  dialog: React.ReactNode;
} {
  const { t } = useI18n();
  const [request, setRequest] = useState<Request | null>(null);
  const [value, setValue] = useState("");
  const resolver = useRef<((v: string | null) => void) | null>(null);
  const previousFocus = useRef<HTMLElement | null>(null);
  const form = useRef<HTMLFormElement | null>(null);
  useLayoutEffect(() => {
    if (request?.scroll && request.placeholder === undefined) {
      // Keep keyboard confirmation without jumping past the source and hash
      // when an extension declares several screens of permissions.
      form.current?.querySelector<HTMLButtonElement>("#ask-confirm")?.focus({preventScroll:true});
    }
  }, [request]);

  const ask = useCallback((req: Request) => {
    previousFocus.current = document.activeElement as HTMLElement | null;
    setRequest(req);
    setValue(req.initial ?? "");
    return new Promise<string | null>((resolve) => {
      resolver.current = resolve;
    });
  }, []);

  const settle = useCallback((v: string | null) => {
    setRequest(null);
    resolver.current?.(v);
    resolver.current = null;
    const previous = previousFocus.current;
    setTimeout(() => { if (previous?.isConnected) previous.focus(); }, 0);
  }, []);
  const cancel = useCallback(() => {
    if (resolver.current) settle(null);
  }, [settle]);

  const dialog = request ? (
    <div
      className="scrim askScrim"
      onMouseDown={(e) => e.target === e.currentTarget && settle(null)}
    >
      <form
        ref={form}
        className="palette"
        style={request.scroll ? {maxHeight:"calc(100vh - 32px)",overflowY:"auto"} : {maxHeight:"none"}}
        role="dialog"
        aria-modal="true"
        aria-labelledby="ask-title"
        onKeyDown={e => {
          if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); settle(null); }
          if (e.key === "Tab") {
            const items=[...e.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled),input:not(:disabled)')];
            const first=items[0],last=items.at(-1);
            if (e.shiftKey && document.activeElement===first) {e.preventDefault();last?.focus();}
            else if (!e.shiftKey && document.activeElement===last) {e.preventDefault();first?.focus();}
          }
        }}
        onSubmit={(e) => {
          e.preventDefault();
          // A prompt with nothing typed is a cancel, not an empty name.
          settle(request.placeholder !== undefined ? value.trim() || null : "");
        }}
      >
        <div style={{ padding: "var(--s-5) var(--s-5) var(--s-3)" }}>
          <div id="ask-title" className="name" style={{ marginBottom: "var(--s-2)" }}>
            {request.title}
          </div>
          {request.detail && <p className="hint askDetail" style={{ margin: 0 }}>{request.detail}</p>}
          {request.placeholder !== undefined && (
            <input
              style={{ marginTop: "var(--s-3)" }}
              type={request.secret ? "password" : "text"}
              value={value}
              autoFocus
              placeholder={request.placeholder}
              onChange={(e) => setValue(e.target.value)}
            />
          )}
        </div>
        <div className="modalFoot">
          <div className="spacer" />
          <button type="button" className="ghost" onClick={() => settle(null)}>
            {t("ui.cancel")}
          </button>
          <button
            id="ask-confirm"
            type="submit"
            className={request.danger ? "danger" : "primary"}
            // Autofocus goes to the input when there is one; otherwise the
            // action gets it, so Enter and Escape both work with no mouse.
            autoFocus={request.placeholder === undefined && !request.scroll}
            disabled={request.placeholder !== undefined && !value.trim()}
          >
            {request.confirmLabel}
          </button>
        </div>
      </form>
    </div>
  ) : null;

  return { ask, cancel, dialog };
}
