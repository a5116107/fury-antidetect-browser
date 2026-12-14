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
  // Read every affected key before the first write. A blocked read must leave the copy intact.
  const changes = Object.entries(values)
    .filter(([key, value]) => preferenceKeys.includes(key) && typeof value === "string")
    .map(([key, value]) => ({ key, value, previous: storage.getItem(key) }))
    .filter(({ value, previous }) => value !== previous);
  let written = 0;
  try {
    for (const { key, value } of changes) {
      storage.setItem(key, value);
      written++;
    }
  } catch (error) {
    while (written > 0) {
      const { key, previous } = changes[--written];
      try {
        if (previous === null) storage.removeItem(key);
        else storage.setItem(key, previous);
      } catch { /* Keep undoing other keys. The pending restore is retried on launch. */ }
    }
    throw error;
  }
}

// History stores absolute paths. A bare Windows drive is relative to that drive's current directory.
function pathRoot(path: string): string {
  return path.match(/^(?:[a-z]:[/\\]|\\\\[^/\\]+[/\\][^/\\]+|\/)/i)?.[0] ?? "";
}

export function backupDirectory(path: string): string {
  const root = pathRoot(path);
  if (!root) return "";
  const slash = root === "/" ? path.lastIndexOf("/") : Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  const file = path.slice(slash + 1);
  if (slash < root.length - 1 || !file || file === "." || file === "..") return "";
  return path.slice(0, Math.max(root.length, slash));
}

function validCopyName(name: string): boolean {
  return !!name && name === name.trim() && name.length <= 100 && !/[<>:"/\\|?*\x00-\x1f]/.test(name)
    && !name.endsWith(".") && !/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/i.test(name);
}

export function backupTarget(parent: string, name: string) {
  if (!validCopyName(name)) return { invalidName: true, target: null };
  const root = pathRoot(parent);
  if (!root) return { invalidName: false, target: null };
  const separator = root === "/" || !parent.includes("\\") ? "/" : "\\";
  const directory = parent.replace(root === "/" ? /\/+$/ : /[/\\]+$/, "");
  return { invalidName: false, target: directory + separator + name };
}

export const backupRunning = (status: {state: string} | null) => !!status && ["running", "cancelling"].includes(status.state);
