// SPDX-License-Identifier: AGPL-3.0-or-later
// Only loaded by isolated native verifiers. Report times, never draft data.
let sequence = 0;
let active;
window.__furyCookiePreviewTiming = true;
const fetchMessage = window.fetch;
window.fetch = function (resource, options) {
  const timing = active && String(resource).includes('manage_cookies') ? active : undefined;
  if (timing) timing.sent = performance.now() - timing.start;
  if (timing) timing.bytes = typeof options?.body === 'string' ? options.body.length : 0;
  return fetchMessage.call(this, resource, options).then(response => {
    if (timing) timing.headers = performance.now() - timing.start;
    return response;
  });
};

// The immutable Tauri invoke API registers its replies in this exposed map.
// Observe only the completion time; pass the reply through without retaining it.
const callbacks = window.__TAURI_INTERNALS__.callbacks;
const register = callbacks.set;
callbacks.set = function (id, callback) {
  return register.call(this, id, data => {
    if (active && data?.total === 10000 && data.token && data.rows?.length === 100) {
      active.reply = performance.now() - active.start;
    }
    return callback(data);
  });
};
document.title = 'Fury Cookie timing ready';
document.addEventListener('click', event => {
  if (!(event.target instanceof Element)) return;
  const button = event.target.closest('.cookieImportHeader button.primary');
  if (!button) return;
  const start = performance.now();
  const timing = active = {start};
  const section = button.closest('.cookieImport');
  const first = () => section.querySelector('.cookieImportTable tbody input[type=checkbox]');
  const mustResetSelection = first()?.checked === false;
  let busy = false;
  // On refresh, the previous page stays in the DOM. Only sample completion
  // after this click's busy transition, not the previously rendered page.
  const observer = new MutationObserver(records => {
    busy ||= button.disabled || records.some(record => record.oldValue !== null);
  });
  observer.observe(button, {attributes: true, attributeFilter: ['disabled'], attributeOldValue: true});
  const sample = () => {
    if (!button.isConnected || performance.now() - start > 20_000) {
      observer.disconnect();
      return;
    }
    if (!busy || button.disabled) {
      requestAnimationFrame(sample);
      return;
    }
    observer.disconnect();
    const summary = section.querySelector('.cookieImportSummary strong');
    const rows = section.querySelector('.cookieImportTable tbody')?.rows.length;
    const error = section.closest('.cookieWorkspace')?.querySelector('.cookieNotices [role=alert]');
    if (error || !/\b10000\b/.test(summary?.textContent ?? '') || rows !== 100 ||
        (mustResetSelection && !first()?.checked)) return;
    const ready = performance.now() - start;
    requestAnimationFrame(() => {
      if (active === timing) active = undefined;
      document.title = 'Fury Cookie sample ' + JSON.stringify({
        seq: ++sequence, ready: Math.round(ready), frame: Math.round(performance.now() - start),
        reply: Math.round(timing.reply ?? 0),
        sent: Math.round(timing.sent ?? 0), headers: Math.round(timing.headers ?? 0),
        bytes: timing.bytes ?? 0,
      });
    });
  };
  requestAnimationFrame(sample);
}, {capture: true});
