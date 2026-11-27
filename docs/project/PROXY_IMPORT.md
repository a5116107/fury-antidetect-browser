# Automatic proxy-list import and checks

## Approved outcome

The operator pastes a mixed supplier list or opens a text/CSV file, sees a
credential-redacted per-line preview, checks the entries and saves valid rows.
The existing Proxies page and encrypted local store remain the sole inventory.
Do not import, print or test the screenshot's provider credentials automatically.

Formats: HTTP/HTTPS/SOCKS5/SOCKS5H URIs; host:port[:user:password];
user:password@host:port; host:port@user:password; unambiguous
user:password:host:port; space/tab/comma/semicolon/pipe-separated fields; protocol
prefixes; bracketed IPv6; optional trailing [HTTP(S) rotation URL]. Blank/comment
lines and CSV headers are identified. Unsupported protocols are per-line errors,
not downgraded. An explicit protocol outranks the batch preference. Automatic
mode probes HTTP/SOCKS5/HTTPS through the configured front; a multi-protocol
listener prefers SOCKS5. Unresolved rows remain visible for explicit correction.

Limits: 100 usable rows, 512 KiB input, 4096 bytes per line, 80-byte name prefix,
2048-byte HTTP(S) checker/rotation URL, 3 concurrent checks. No network on paste
or parsing; only explicit check/save actions probe. Checks do not rotate, save,
switch existing proxy identities or fall back to direct. Cancellation stops new
checks; already-started requests finish within the existing request timeout.

The row limit allows one additional CSV header. User-selected protocols and
checker endpoints are visible; checking does not silently switch a stored
proxy's protocol. IPv6 and percent-escaped URI credentials use the same native
parser/builders as actual relay connections. Local import de-duplicates against
the existing store as well as the pasted block; the team path de-duplicates the
current block and retains the existing server-side sealing/permissions.

## Tasks and acceptance

- BI1 parser: replace unsafe assumptions in the shared parser. Prove mixed
  formats, escaped credentials/IPv6, secret-safe errors, limits and ambiguities
  with focused failing-then-passing tests; keep existing format tests passing.
- BI2 native agent/API: one shared preview/import contract, automatic protocol
  resolution through the front, redacted responses, local duplicate skipping
  (different session usernames stay distinct), selected-line save and checker
  choice. Local fixtures prove no writes during preview/check and no direct
  fallback. Preserve team sealing/permission behavior.
- BI3 existing UI: mixed-format preview, optional file selection, per-row status,
  check-all/check-selection, progress/cancel, save selection, IP/country/city/zone/
  latency and readable failure reasons. Existing wrong-protocol saved entries
  expose diagnostics rather than changing their saved protocol silently.
- BI4 local delivery: focused and applicable broader tests, TypeScript/Vite,
  Windows build; preserve installed custom version and data, install/start when
  profiles are idle; exercise ordinary native controls with isolated fixtures,
  commit only task-owned changes locally. Official upstream is not a push target.

## Design and evidence boundaries

Use the existing modal/table/form tokens and icons; AIGC Radar UI search returned
only an unrelated spark chart, so no external UI dependency is introduced.
Live provider/source-IP acceptance remains separate from local fixture proof.
The known ipinfo HTTP 429 is a checker error, not a dead-proxy verdict; offer an
explicit alternate checker without silently switching the checker or route.

## Reproducible checks

```powershell
cargo test --locked -p fury-shared proxy_list:: -- --test-threads=1
cargo test --locked -p fury-agent -- --test-threads=1
cargo test --locked -p fury-desktop -- --test-threads=1
node tools/verify-proxy-batch.mjs
python tools/verify-proxy-import.py --agent target/release/fury-agent.exe
```

For the ordinary Windows controls, close the real Fury window first (the app is
single-instance), then add `--desktop target/release/fury-desktop.exe` to the
last command. The verifier uses an isolated FURY_HOME and local front/exit/IP
checker fixtures; it does not touch real proxy records. Screenshot:
`dist-win/proxy-import-ui.png`. `dist-win/rollback-front-proxy` preserves the
previous custom installed binaries and a SQLite backup for this upgrade.
