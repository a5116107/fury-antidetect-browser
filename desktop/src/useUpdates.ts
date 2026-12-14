// SPDX-License-Identifier: AGPL-3.0-or-later
import { useCallback, useEffect, useRef, useState } from "react";
import { api, type UpdateProgress } from "./api";

type UpdateCheck = Awaited<ReturnType<typeof api.checkUpdate>>;
const AUTO = "fury.update.auto";
const DISMISSED = "fury.update.dismissed";
const SIX_HOURS = 6 * 60 * 60 * 1000;

function preference(key: string) {
  try { return localStorage.getItem(key); } catch { return null; }
}

export function useUpdates() {
  const [autoCheck, setAutoCheck] = useState(() => preference(AUTO) !== "off");
  const [saveFailed, setSaveFailed] = useState(false);
  const [update, setUpdate] = useState<UpdateCheck | null>(null);
  const [dismissed, setDismissed] = useState(() => preference(DISMISSED));
  const [manualBusy, setManualBusy] = useState(false);
  const [checkError, setCheckError] = useState<unknown>(null);
  const [installing, setInstalling] = useState<UpdateProgress | null>(null);
  const [installError, setInstallError] = useState<unknown>(null);
  const checking = useRef<{ manual: boolean } | null>(null);
  const install = useRef<{ timer: number } | null>(null);

  useEffect(() => () => {
    checking.current = null;
    if (install.current) window.clearInterval(install.current.timer);
    install.current = null;
  }, []);

  const check = useCallback(async (manual: boolean) => {
    if (install.current) return;
    if (manual) {
      setManualBusy(true);
      setCheckError(null);
    }
    // An explicit check can use an in-flight startup check, even if the
    // operator then turns off future background checks.
    if (checking.current) {
      if (manual) checking.current.manual = true;
      return;
    }
    const request = { manual };
    checking.current = request;
    try {
      const result = await api.checkUpdate(true);
      if (checking.current !== request) return;
      setUpdate(result);
      setCheckError(null);
      setInstallError(null);
      if (request.manual && result.status === "available") setDismissed(null);
    } catch (error) {
      if (checking.current === request && request.manual) setCheckError(error);
    } finally {
      if (checking.current === request) {
        checking.current = null;
        setManualBusy(false);
      }
    }
  }, []);

  const unconfigured = update?.status === "unconfigured";
  useEffect(() => {
    if (!autoCheck || unconfigured) return;
    // Defer the first call so a discarded StrictMode mount never starts IPC.
    let active = true;
    const run = () => { if (active) void check(false); };
    queueMicrotask(run);
    const timer = window.setInterval(run, SIX_HOURS);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [autoCheck, unconfigured, check]);

  function changeAuto(enabled: boolean) {
    if (!enabled && !checking.current?.manual) checking.current = null;
    setAutoCheck(enabled);
    try {
      localStorage.setItem(AUTO, enabled ? "on" : "off");
      setSaveFailed(false);
    } catch {
      setSaveFailed(true);
    }
  }

  function dismiss() {
    if (!update?.latest || install.current) return;
    setDismissed(update.latest);
    try { localStorage.setItem(DISMISSED, update.latest); } catch { /* session only */ }
  }

  async function installUpdate() {
    if (update?.status !== "available" || install.current || checking.current?.manual) return;
    checking.current = null;
    setInstallError(null);
    const initial: UpdateProgress = { stage: "checking", received: 0, total: null, error: null };
    setInstalling(initial);
    const attempt = { timer: 0 };
    install.current = attempt;
    let reading = false;
    attempt.timer = window.setInterval(async () => {
      if (reading || install.current !== attempt) return;
      reading = true;
      try {
        const progress = await api.updateProgress();
        if (install.current === attempt && attempt.timer) setInstalling(progress);
      } catch { /* The install command owns the terminal result. */ }
      finally { reading = false; }
    }, 300);
    try {
      await api.installUpdate();
      if (install.current === attempt) setInstalling({ ...initial, stage: "restarting" });
    } catch (error) {
      if (install.current !== attempt) return;
      install.current = null;
      setInstallError(error);
      setInstalling(null);
    } finally {
      window.clearInterval(attempt.timer);
      attempt.timer = 0;
    }
  }

  return {
    update, dismissed, dismiss, installing, installError, installUpdate,
    settings: {
      autoCheck, changeAuto, saveFailed, update, checkError, manualBusy,
      checkNow: () => check(true), installing: !!installing,
    },
  };
}

export type UpdateSettings = ReturnType<typeof useUpdates>["settings"];
