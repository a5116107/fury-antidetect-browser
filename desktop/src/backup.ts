// SPDX-License-Identifier: AGPL-3.0-or-later
import preferenceKeys from "../../shared/backup-preferences.json";

export function backupPreferences(storage: Storage = localStorage): Record<string, string> {
  const result: Record<string, string> = {};
  for (const key of preferenceKeys) {
    const value = storage.getItem(key);
    if (value !== null) result[key] = value;
  }
  return result;
}
export function applyBackupPreferences(values: Record<string, string>, storage: Storage = localStorage) {
  for (const [key, value] of Object.entries(values)) {
    if (preferenceKeys.includes(key) && typeof value === "string") storage.setItem(key, value);
  }
}
export function backupTarget(parent: string, name: string): string | null {
  if (!parent || !name.trim() || name !== name.trim() || /[<>:"/\\|?*\x00-\x1f]/.test(name)
    || /[. ]$/.test(name) || /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/i.test(name) || name.length > 100) return null;
  return parent.replace(/[/\\]+$/, "") + (parent.includes("\\") ? "\\" : "/") + name;
}
export const backupRunning = (status: {state: string} | null) => !!status && ["running", "cancelling"].includes(status.state);
