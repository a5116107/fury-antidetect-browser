// SPDX-License-Identifier: AGPL-3.0-or-later
// Native first-party APIs in the verified top-level BiDi sandbox, not page code.
(async function (readIndexedDB, kind, origin, page, expected) {
  const limit = 10 * 1024 * 1024;
  let ended = false, timer;
  function canonical(value) {
    if (Array.isArray(value)) return value.map(canonical);
    if (value !== null && typeof value === 'object') return Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])]));
    return value;
  }
  function guard() {
    if (ended) throw 'sc.busy';
    if (self !== top || location.origin !== origin || JSON.stringify([location.href, performance.timeOrigin]) !== page) throw 'sc.changed';
  }
  async function run() {
    guard();
    let items;
    if (kind === 'local_storage') {
      items = [];
      for (let i = 0; i < localStorage.length; i++) {
        const key = localStorage.key(i); if (key === null) throw 'sc.changed';
        items.push([key, localStorage.getItem(key)]);
      }
      items.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
    } else if (kind === 'indexed_db') {
      // The Agent binds native key-generator metadata before signing this
      // browser-only content snapshot or authorizing the final deletion.
      const result = await readIndexedDB();
      if (!result.ok) throw result.code;
      items = result.items;
    }
    else throw 'sc.unsupported';
    guard();
    if (items.length > 10000 || JSON.stringify(items).length > limit) throw 'ck.tooLarge';
    if (expected !== null) {
      if (JSON.stringify(canonical(items)) !== JSON.stringify(canonical(expected))) throw 'sc.changed';
      guard();
      if (kind === 'local_storage') localStorage.clear();
      else if (kind === 'indexed_db') {
        for (const db of items) {
          guard();
          await new Promise((resolve, reject) => {
            const request = indexedDB.deleteDatabase(db.name);
            request.onsuccess = () => resolve();
            request.onerror = request.onblocked = () => reject('sc.busy');
          });
        }
      }
    }
    return {ok: true, items, page};
  }
  try {
    return await Promise.race([run(), new Promise((_, reject) => { timer = setTimeout(() => reject('sc.busy'), 6500); })]);
  } catch (error) {
    return {ok: false, code: ['sc.busy', 'sc.changed', 'ck.tooLarge', 'sc.unreadable', 'sc.unsupported'].includes(error) ? error : 'sc.unreadable'};
  } finally {
    ended = true; clearTimeout(timer);
  }
})
