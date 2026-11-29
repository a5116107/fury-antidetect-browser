// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { api, isDesktop } from "./api";
import { applyBackupPreferences } from "./backup";
import "./styles.css";

async function start() {
  if (isDesktop) {
    try {
      const preferences = await api.backupPreferences();
      applyBackupPreferences(preferences);
      await api.backupPreferences(true);
    } catch { console.warn("Restored local preferences need review; the workspace data was not changed."); }
  }
  createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
}
void start();
