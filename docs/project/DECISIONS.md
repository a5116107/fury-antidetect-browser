# Decisions

## 2026-11-27 — Explicit front proxy

The user selected option 3: implement a global front proxy inside Fury. First
support an explicit HTTP/SOCKS5 endpoint, preserving per-profile exit proxies.
Automatic Windows system-proxy/PAC discovery is outside this iteration. Keep
v2rayN configuration unchanged. Credentials remain local and encrypted. Prevent
route edits while a profile is running and reject unsupported WireGuard chaining
instead of skipping the configured front hop. Reuse the existing worktree and
commit locally; origin is official upstream and is not a push destination.

## 2026-11-27 — Verification findings

The old installed agent answered `unknown method "network.front_proxy.get"`.
The implementation now uses the existing HTTP CONNECT and SOCKS5 handshakes to
carry the exit gateway's hostname through the first hop. No extra transport
dependency or second parser was introduced. Local runtime fixtures proved two
distinct exits (front-only versus chained), encrypted persistence across an
agent restart, protocol sniffing, detailed diagnosis, rotation, a real Chromium
page load, and refusal to change the route while a browser is open.

The broader Windows test run exposed POSIX-only test assumptions: forward-slash
path comparisons, `/usr/bin/true`, `sleep`, a POSIX version-probe error message,
and abbreviated IPv4 resolution. The tests now use native paths/processes and
assert the Windows early-resolution failure without allowing a connection.
After these harness corrections, the agent suite passed 301 tests, with the two
existing optional fixture tests still ignored. Proxy usernames and passwords
are both redacted from Debug output.

The runtime verifier originally kept a Python SQLite handle open after its
transaction context, which prevented its TempDirectory cleanup on Windows.
It now uses `contextlib.closing`; subsequent verifier runs exit and reclaim
their scratch successfully. The host rejected explicit cleanup of the original
failed run; its exact residual path remains in STATE.md, not retried elsewhere.

## 2026-11-27 — Installed Windows delivery and checker quota

The final `npm run app:build -- --bundles nsis` completed successfully with the
existing TypeScript/Vite and Cargo caches. The current-user installer returned
zero. The installed agent exactly matches the release SHA256; the installed
desktop differs from the target desktop only at the three-byte Tauri bundle
channel marker (`UNK` in the build tree, `NSS` in the installer). Executable code
and all other bytes match. The original binaries and SQLite backup are retained
in `dist-win/rollback-0.7.2`; the original installer also remains in `dist-win`.

The installed app's native Windows accessibility controls verified invalid-port
rejection, saving, independent IPC reads, disable/re-enable, reopening settings,
accessible labels/focus, and minimum width. Its saved front hop is the existing
HTTP listener at 127.0.0.1:10808. Official update checks were disabled through the
ordinary UI so an upstream installer is not offered over the custom feature.
Windows automatic system-proxy/PAC discovery and v2rayN routing remain unchanged.

The default ipinfo checker returned HTTP 429 with `Rate limit hit`. An independent
alternate checker returned HTTP 200 through the same listener, and an installed
agent `proxies.check` with that explicit checker also succeeded using the saved
front hop. The UI regression explicitly tested the checker-error branch; it did
not relabel the failed default check as a successful connection test. Defaults
were preserved. Real dynamic-provider source-IP acceptance is still external.

The host rejected the remote-debug launch before execution, so the UI verifier
was replaced in place with native Windows accessibility; no debug listener was
opened. A separate installed post-save restart command was also rejected before
execution and was not retried through another tool. The isolated real-agent
runtime regression already proved encrypted settings surviving a restart.

## 2026-11-27 — Front-client routing boundary

The global first hop guarantees use of the configured v2rayN listener, not a
particular v2rayN outbound. Its existing rules still route the exit gateway's
hostname/IP. A provider that requires an overseas source must have its gateway
carried by an overseas outbound rather than DIRECT. No rule was changed or
claimed verified without the actual provider endpoint.
