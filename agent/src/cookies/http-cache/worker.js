// SPDX-License-Identifier: AGPL-3.0-or-later
// Invoked only by the owning Agent's exact extension-target CDP connection.
// No runtime/web message listener, host access, content script or public page.
(() => {
  chrome.runtime.onInstalled.addListener(() => {});
  const manifest = chrome.runtime.getManifest();
  const settings = chrome.browsingData.settings.bind(chrome.browsingData);
  const clear = chrome.browsingData.removeCache.bind(chrome.browsingData);
  Object.defineProperty(globalThis, 'furySiteHttpCache', {value: async request => {
    const available = await settings();
    const identity = {id: chrome.runtime.id, version: manifest.version, protocol: 1};
    if (available.furyFirstPartyHttpCache !== true || available.dataRemovalPermitted?.cache !== true) {
      return {...identity, state: 'unsupported'};
    }
    if (request.action === 'inspect') return {...identity, state: 'ready'};
    if (request.action !== 'clear' || typeof request.origin !== 'string') return {...identity, state: 'invalid'};
    const origin = new URL(request.origin);
    if (!['http:', 'https:'].includes(origin.protocol) || origin.origin !== request.origin || origin.username || origin.password) {
      return {...identity, state: 'invalid'};
    }
    // Never broaden this into clearBrowserCache or remove() with cookies.
    await clear({origins: [origin.origin], firstPartyOnly: true,
      originTypes: {unprotectedWeb: true, protectedWeb: false, extension: false}});
    return {...identity, state: 'submitted'};
  }});
})();
