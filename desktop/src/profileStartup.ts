// SPDX-License-Identifier: AGPL-3.0-or-later
// Immediate form feedback only; shared-rs/profile_startup.rs enforces saves and launches.
export function invalidStartupUrl(urls: readonly string[]): number | null {
  const index=urls.findIndex(value=>!value || value.trim()!==value || /^[-/\\]/.test(value) || /[\u0000-\u001f\u007f-\u009f]/.test(value));
  return index<0?null:index+1;
}
