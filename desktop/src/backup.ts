// SPDX-License-Identifier: AGPL-3.0-or-later
/** One whitelist for collecting and applying local, non-account preferences. */
export function backupPreferenceKey(key: string): boolean {
  return ["fury.theme", "fury.language", "fury.when", "fury.update.auto"].includes(key)
    || key.startsWith("fury.workspace.profiles:local") || key.startsWith("fury.sort.");
}
export function backupPreferences(storage: Storage = localStorage): Record<string, string> {
  const result: Record<string, string> = {};
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i);
    if (key && backupPreferenceKey(key)) result[key] = storage.getItem(key) ?? "";
  }
  return result;
}
export function applyBackupPreferences(values: Record<string, string>, storage: Storage = localStorage) {
  for (const [key, value] of Object.entries(values)) if (backupPreferenceKey(key) && typeof value === "string") storage.setItem(key, value);
}
export function backupTarget(parent: string, name: string): string | null {
  if (!parent || !name.trim() || name !== name.trim() || /[<>:"/\\|?*\x00-\x1f]/.test(name)
    || /[. ]$/.test(name) || /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/i.test(name) || name.length > 100) return null;
  return parent.replace(/[/\\]+$/, "") + (parent.includes("\\") ? "\\" : "/") + name;
}
export const backupRunning = (status: {state: string} | null) => !!status && ["running", "cancelling"].includes(status.state);
