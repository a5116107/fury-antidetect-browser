// SPDX-License-Identifier: AGPL-3.0-or-later
// Source-owned background only. No page listener, eval, external messaging or retry.
(async () => {
  const config = FURY_COOKIE_BRIDGE;
  const headers = { "X-Fury-Cookie-Bridge": config.token };
  const response = await fetch(config.url, { headers, credentials: "omit", cache: "no-store", redirect: "error" });
  if (response.status !== 200) return;
  const { id, request } = await response.json();
  let result = { ok: false };
  try {
    const stores = await browser.cookies.getAllCookieStores();
    const available = new Set(stores.map(store => store.id));
    if (request.action === "write" && Object.keys(request).length === 2) {
      if (!Array.isArray(request.cookies) || !request.cookies.length || request.cookies.length > 100) throw new Error();
      // Validate every target before the first write. Never map a missing
      // container/FPI/ancestor identity onto the default jar.
      const details = request.cookies.map(row => {
        const partition = row.partition;
        if (partition?.type !== "gecko" || !available.has(partition.storeId) ||
            typeof partition.firstPartyDomain !== "string" || typeof row.hostOnly !== "boolean") throw new Error();
        const out = { url: `${row.secure ? "https" : "http"}://${row.domain.replace(/^\./, "")}/`,
          name: row.name, value: row.value, path: row.path, secure: row.secure, httpOnly: row.httpOnly,
          storeId: partition.storeId, firstPartyDomain: partition.firstPartyDomain };
        if (!row.hostOnly) out.domain = row.domain;
        if (row.partitionKey) out.partitionKey = row.partitionKey;
        if (row.expires !== undefined) out.expirationDate = row.expires;
        if (row.sameSite !== undefined) out.sameSite = { None: "no_restriction", Lax: "lax", Strict: "strict" }[row.sameSite];
        return out;
      });
      for (const row of details) await browser.cookies.set(row);
      result = { ok: true };
    } else if (request.action === "list" && Object.keys(request).length === 1) {
      const cookies = [];
      for (const { id: storeId } of stores) {
        const rows = await browser.cookies.getAll({ storeId, firstPartyDomain: null, partitionKey: {} });
        for (const row of rows) {
          const cookie = { name: row.name, value: row.value, domain: row.domain, path: row.path,
            secure: row.secure, httpOnly: row.httpOnly, hostOnly: row.hostOnly, session: row.session,
            partition: { type: "gecko", storeId: row.storeId, firstPartyDomain: row.firstPartyDomain } };
          if (!row.session) cookie.expires = row.expirationDate;
          const same = { no_restriction: "None", lax: "Lax", strict: "Strict" }[row.sameSite];
          if (same) cookie.sameSite = same;
          if (row.partitionKey) cookie.partitionKey = row.partitionKey;
          cookies.push(cookie);
          if (cookies.length > 25000) throw new Error();
        }
      }
      result = { ok: true, cookies };
      if (new TextEncoder().encode(JSON.stringify(result)).byteLength > 15 * 1024 * 1024) result = { ok: false };
    } else throw new Error();
  } catch { /* No raw error or Cookie content enters logs. */ }
  await fetch(config.url, { method: "POST", headers: { ...headers, "Content-Type": "application/json" },
    body: JSON.stringify({ id, result }), credentials: "omit", cache: "no-store", redirect: "error" });
})().catch(() => { /* Failed transport carries no URL, capability or data into logs. */ });
