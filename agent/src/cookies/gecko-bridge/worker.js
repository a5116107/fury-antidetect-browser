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
    if (request.action !== "list" || Object.keys(request).length !== 1) throw new Error();
    const stores = await browser.cookies.getAllCookieStores();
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
  } catch { /* No raw error or Cookie content enters logs. */ }
  await fetch(config.url, { method: "POST", headers: { ...headers, "Content-Type": "application/json" },
    body: JSON.stringify({ id, result }), credentials: "omit", cache: "no-store", redirect: "error" });
})().catch(() => { /* Failed transport carries no URL, capability or data into logs. */ });
