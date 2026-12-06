// SPDX-License-Identifier: AGPL-3.0-or-later
// Runs only in the verified first-party frame's isolated world. No page globals.
(async function () {
  const limit = 10 * 1024 * 1024, deadline = Date.now() + 5000;
  const databases = new Set(), transactions = new Set();
  let bytes = 0, records = 0, ended = false;
  function guard() {
    if (ended || Date.now() >= deadline) throw 'sc.busy';
    if (bytes > limit || records > 10000) throw 'ck.tooLarge';
  }
  function measure(v, seen = new Set(), depth = 0) {
    guard();
    if (depth > 100) throw 'sc.unreadable';
    if (typeof v === 'string') { bytes += v.length * 2; return; }
    if (v === null || typeof v !== 'object') { bytes += 16; return; }
    if (seen.has(v)) return;
    seen.add(v); bytes += 16;
    if (v instanceof Blob) { bytes += v.size; return; }
    if (v instanceof ArrayBuffer) { bytes += v.byteLength; return; }
    if (ArrayBuffer.isView(v)) { measure(v.buffer, seen, depth + 1); return; }
    if (v instanceof Map) { for (const [k, x] of v) { measure(k, seen, depth + 1); measure(x, seen, depth + 1); } return; }
    if (v instanceof Set) { for (const x of v) measure(x, seen, depth + 1); return; }
    for (const name of Object.getOwnPropertyNames(v)) {
      measure(name, seen, depth + 1);
      const d = Object.getOwnPropertyDescriptor(v, name);
      if (!('value' in d)) throw 'sc.unreadable';
      measure(d.value, seen, depth + 1);
    }
  }
  function binary(buffer) {
    const data = new Uint8Array(buffer);
    let text = '';
    for (let i = 0; i < data.length; i += 8192) text += String.fromCharCode(...data.subarray(i, i + 8192));
    return btoa(text);
  }
  async function encode(v, seen = new Map(), depth = 0) {
    guard();
    if (depth > 100) throw 'sc.unreadable';
    if (v === null) return ['null'];
    const type = typeof v;
    if (type === 'number') return ['number', Object.is(v, -0) ? '-0' : String(v)];
    if (type === 'bigint') return ['bigint', String(v)];
    if (['undefined', 'string', 'boolean'].includes(type)) return [type, v ?? null];
    if (type !== 'object') throw 'sc.unreadable';
    if (seen.has(v)) return ['ref', seen.get(v)];
    seen.set(v, seen.size);
    if (v instanceof Date) return ['date', String(v.getTime())];
    if (v instanceof RegExp) return ['regexp', v.source, v.flags];
    if (v instanceof ArrayBuffer) return ['buffer', binary(v)];
    if (ArrayBuffer.isView(v)) return ['view', Object.prototype.toString.call(v), v.byteOffset, v.byteLength, await encode(v.buffer, seen, depth + 1)];
    if (v instanceof Blob) return [v instanceof File ? 'file' : 'blob', v.type, v instanceof File ? [v.name, v.lastModified] : null, binary(await v.arrayBuffer())];
    if (v instanceof Map) {
      const out = [];
      for (const [k, x] of v) out.push([await encode(k, seen, depth + 1), await encode(x, seen, depth + 1)]);
      return ['map', out];
    }
    if (v instanceof Set) {
      const out = [];
      for (const x of v) out.push(await encode(x, seen, depth + 1));
      return ['set', out];
    }
    if (v instanceof Error || v instanceof DOMException) return ['error', v.name, v.message, v.stack ?? null, await encode(v.cause, seen, depth + 1)];
    const tag = Object.prototype.toString.call(v);
    if (['[object String]', '[object Number]', '[object Boolean]', '[object BigInt]'].includes(tag)) return ['boxed', await encode(v.valueOf(), seen, depth + 1)];
    if (tag !== '[object Object]' && tag !== '[object Array]') throw 'sc.unreadable';
    const out = [];
    for (const name of Object.getOwnPropertyNames(v).sort()) {
      const descriptor = Object.getOwnPropertyDescriptor(v, name);
      if (!('value' in descriptor)) throw 'sc.unreadable';
      out.push([name, await encode(descriptor.value, seen, depth + 1)]);
    }
    return [tag, out];
  }
  function open(info) {
    return new Promise((resolve, reject) => {
      const r = indexedDB.open(info.name, info.version);
      // An absent database must not be created by a read-only preview.
      r.onupgradeneeded = () => { r.transaction.abort(); reject('sc.changed'); };
      r.onblocked = () => reject('sc.busy');
      r.onerror = () => reject('sc.busy');
      r.onsuccess = () => {
        if (ended) { r.result.close(); reject('sc.busy'); return; }
        databases.add(r.result);
        r.result.onversionchange = () => r.result.close();
        resolve(r.result);
      };
    });
  }
  async function read() {
    const listed = await indexedDB.databases();
    guard();
    if (listed.length > 64 || listed.some(d => typeof d.name !== 'string' || !Number.isSafeInteger(d.version))) throw 'sc.unreadable';
    listed.sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    const items = [];
    for (const info of listed) {
      const db = await open(info);
      try {
        const names = Array.from(db.objectStoreNames).sort();
        if (names.length > 256) throw 'ck.tooLarge';
        const stores = [];
        if (names.length) await new Promise((resolve, reject) => {
          const tx = db.transaction(names, 'readonly');
          transactions.add(tx);
          tx.oncomplete = () => { transactions.delete(tx); resolve(); };
          tx.onabort = tx.onerror = () => { transactions.delete(tx); reject('sc.busy'); };
          for (const name of names) {
            const store = tx.objectStore(name), rows = [];
            const indexes = Array.from(store.indexNames).sort().map(n => { const i = store.index(n); return [n, i.keyPath, i.multiEntry, i.unique]; });
            stores.push({name, key_path: store.keyPath, auto_increment: store.autoIncrement, indexes, rows});
            const cursor = store.openCursor();
            cursor.onerror = () => reject('sc.busy');
            cursor.onsuccess = () => {
              try {
                guard(); const c = cursor.result;
                if (c) { records++; measure([c.key, c.value]); guard(); rows.push([c.key, c.value]); c.continue(); }
              } catch (e) { tx.abort(); reject(e); }
            };
          }
        });
        for (const store of stores) {
          const out = [];
          for (const row of store.rows) out.push(await encode(row));
          store.rows = out;
        }
        const item = {name: info.name, version: info.version, stores};
        if (JSON.stringify(item).length > limit) throw 'ck.tooLarge';
        items.push(item);
      } finally { db.close(); databases.delete(db); }
    }
    guard();
    const after = (await indexedDB.databases()).sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
    if (JSON.stringify(after) !== JSON.stringify(listed)) throw 'sc.changed';
    return {ok: true, items};
  }
  let timer;
  try {
    return await Promise.race([read(), new Promise((_, reject) => { timer = setTimeout(() => reject('sc.busy'), 5000); })]);
  } catch (error) {
    return {ok: false, code: ['sc.busy', 'sc.changed', 'ck.tooLarge', 'sc.unreadable'].includes(error) ? error : 'sc.unreadable'};
  } finally {
    ended = true; clearTimeout(timer);
    for (const tx of transactions) { try { tx.abort(); } catch { /* Already completed. */ } }
    for (const db of databases) db.close();
  }
})
