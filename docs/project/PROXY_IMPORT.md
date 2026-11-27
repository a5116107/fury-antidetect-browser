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

Gateway usernames with `region-CC-sid-SERIAL-t-N` or
`region-CC-session-SERIAL-sessTime-N` receive a safe session summary in the
same preview and inventory. Requested region is not the measured exit; duration
parameters retain their original names and numbers without inferred units or an
expiry countdown. Full account/session identifiers remain out of the preview.
One line containing a second strong gateway signature is a `joinedRecords`
error: the operator reviews the boundary rather than the parser guessing a split.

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

### CP — slow checks and incomplete location (user screenshots)

- CP1: reproduce elapsed time and handshake counts without printing credentials.
  Baseline: first active row returned noIp/429 via ipapi in 1782 ms; an explicit
  SOCKS5 IP-only check succeeded in 2865 ms but returned no city/timezone.
  Source: custom HTTP checker disables the installed MMDB; auto detection
  repeats per row; failed checks re-dial for diagnostics and alternate protocols.
- CP2: use actual authenticated requests for automatic protocol selection;
  single-flight, bounded short-lived protocol hints per front route + gateway,
  never cache exit IP/identity. Capture the actual relay failure instead of
  repeating handshakes. Bound a row's network deadline; keep custom protocols,
  checker selections, credentials, no-write/no-rotate/no-direct invariants.
- CP3: explicit fast mode uses a small IP response plus the installed DB-IP City
  Lite database, even with an explicitly selected remote checker. Show proxy
  connectivity separately from IP-check quota failures, compact localized errors,
  source/latency/country/region/city/timezone when known. Never label DB-IP as
  IP2Location or make up absent geography. Preserve custom checker selection.
- CP4: tests include same-gateway ten-row counts/timing, one-hop failure without
  diagnostic redial, invalid auth, 429 boolean+reason, local geography and cache
  route/TTL isolation. Verify the real user's active row(s) only for this
  requested diagnosis; no import or rotation. Build/install once the final
  runtime/native UI checks pass, preserving the active unsaved draft in memory
  during the restart and all stored records. Commit locally, no upstream push.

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
