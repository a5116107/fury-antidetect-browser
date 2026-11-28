# Project state

<!-- resume:start -->
Task: global remaining; PM06.2 local API verified complete; original total 14.
Authorization: global remaining tasks; local build/install/commit; preserve user data.
Current: main; PM03.4 delivered at c91495d, PM06.2 at 5086e69; no push to origin.
Verified full tasks: PM01/02/05/06/09 (5); PM03/14 partial (2); PM04/07/08/10/11/12/13 open (7).
PM03.4: agent 340 passed/2 ignored; desktop 46 passed; `npm run build` passed;
release and installed-binary native verifiers passed. NSIS install exit 0; installed
agent SHA matches release. Normal window opened/closed; user DB integrity OK and
five existing business-table row counts/digests unchanged. Evidence/screenshots
in `dist-win/proxy-pools-*.png`; rollback in `dist-win/rollback-proxy-pools`.
PM06.1/PM06.2 final source is packaged and installed. Windows NSIS exited 0;
installed Agent SHA matches final Release. HTTP lists use SQLite keyset/limit
queries and bounded batch annotations. Settings→Local API enabled a loopback
listener, copied an ephemeral read-only token, exercised SQL profile/proxy pages,
cursor continuation, filters, redaction/scope/Origin/RFC 9457, revoked to
immediate 401, stopped the listener, and close/reopen read back defaults.
`dist-win/pm06-local-api/` contains the installer, before/after DB summaries and
the native acceptance verifier; `dist-win/rollback-pm06-local-api/` contains the
pre-update executable pair and pre-update DB. UI-created setting and revoked
test token were removed; DB integrity is OK and five business-table digests
match the pre-install backup.
Cleanup: unused `Tunnel.peer` removed; Dock/Widevine macOS-only members annotated;
agent Rust dead-code warnings cleared. Cargo workspace metadata cleanup remains verified.
The old Widevine workspace fixture is removed. Thirteen historical TEMP test dirs
remain after exact-path inventory; native removal was rejected before execution.
PM06.2 finding: HTTP reused full local Proxy JSON, exposing passwords/rotation URLs
in `/v1/proxies` and nested `/v1/profiles`. Added HTTP-only redaction; regression
ran red (1 failed) then green (1 passed), with IPC/UI shape unchanged.
Next: PM03.5 system-follow behavior. A product choice is pending on how to
handle PAC/multiple system endpoints; running environments remain pinned and
failures must not fall back direct. Real supplier/team observations and other
original task acceptances remain open. No external service was contacted.
<!-- resume:end -->

## Acceptance
- Original PM total: 14; verified PM01/PM02/PM05/PM06/PM09 (5); PM03/PM14 partial (2); PM04/PM07/PM08/PM10/PM11/PM12/PM13 open (7).
- PM01: verified plan + actual 8-page/32-state prototype, not future business code.
- PM02: installed network settings, explicit system fixed-proxy read, validation,
  front failure/recovery and unchanged OS proxy/data. Plan sections 8/13.
- PM05: complete favorites/views/columns/bulk annotation/undo/permissions/performance;
  shared 141, desktop 45, agent 317/2 ignored at delivery; isolated PostgreSQL roles/
  CAS PASS, native 1k/10k and installed restart/data PASS. Plan section 15.
- PM03: .1/.2 installed, request metadata and guarded manual session change.
  .3 source/runtime/native/installed delivery verified; real supplier/team E2E pending.
  .4 local pool implementation and installed acceptance verified per §20; .5
  optional system/PAC following and real supplier/team acceptance remain pending.
- PM04: pending unified real-browser/DNS/WebRTC/IPv6/location check/history.
- PM06: locally verified complete: PM06.1 ingress bounds, PM06.2 scoped
  CRUD/check/import/rotate/credential routes, keyset pagination, ETag/If-Match,
  token-bound idempotency, RFC 9457 and settings UI. Final source: agent 352
  passed/2 ignored; desktop 46 passed; UI build and NSIS install exit 0.
  Installed Settings→Local API enable/token/copy/use/revoke/401/disable and
  close/reopen defaults pass. Five user table digests match; no test token,
  idempotency row or API setting remains. Remaining API gap: none locally.
- PM07: pending task scheduling/cancel/restart/non-idempotent recovery (PM03/PM06).
- PM08: pending visual RPA/templates/debug/publish (PM07); no placeholder completion.
- PM09: verified complete; real two-core click/text/layout/lifecycle, native UI/install/restart, rollback and data preservation. PRODUCT_MATURITY.md §17.
- PM10: pending two real Chromium versions/per-profile pin/upgrade recovery (PM04).
- PM11: pending actual Linux graphical/headless/install/upgrade validation (PM10).
- PM12: pending independent Firefox/mobile/cloud-device deliveries (PM10/resources).
- PM13: pending SSO/revocation/cross-org/team handoff (PM06/PM07, isolated IdP).
- PM14: incremental local installers/data rollback verified; full signed update channel
  and product backup/restore remain open; certificate owner: operator.

## Preserved prior evidence and external observations
- FP1-FP3, BI1-BI4, PX1-PX5, PV1-PV4 delivered locally per PROXY_CHAIN.md,
  PROXY_IMPORT.md and PROXY_EXPERIENCE.md; no upstream sync claimed.
- CP1-CP3 verified one-tunnel checks, route-bound protocol hints and local geolocation.
  CP4 partial: original ten-row live timing awaits operator repaste after lost draft.
- Real supplier source-IP allowlist, quota/actual response and final dynamic egress:
  owner operator; release actual two-hop provider observation. Templates resolved
  endpoint discovery only. No API was automatically called and no expiry inferred.
- Default checker independently returned HTTP 429; alternate check via same front
  returned 200. Keep reachability vs lookup-limit verdicts separate; default unchanged.
- Full team sealing/import/binding/launch E2E remains pending operator/isolated server;
  PM05 metadata-role tests do not close team handoff or PM13.

## Owned cleanup wait (host/operator release: permitted native removal)
- The workspace former `WidevineCdm/` import (4 files/22,972,850 bytes) is removed
  after target validation inside the repository. Installed core and rollback were preserved.
- `%TEMP%/fury-front-proxy-{iybedsym,836xzdwp}`: 4 files/68,236 bytes.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-{1540b620dc1b,15568fcd345c,156ee9febf7d}`, `fury-profile-metadata-01a21d69-5c5e-74b2-9c24-d77925392b48`, `fury-profile-metadata-01a21d6d-fa63-74d3-9344-e8f699facba7`, `fury-profile-metadata-01a21d6d-fa76-75d2-b0fd-adf88cdeb527`: 12 files/756,448 bytes.
- `%TEMP%/fury-http-api-capacity-{01a21e55-9965-7350-bab2-99a0eb614feb,01a21e57-5e64-7c82-9db2-0eec4cd93e4e,01a21e58-e609-7913-937c-f8ca1361bf9e,01a21e59-3c00-7102-a015-61431c193d90}` and `%TEMP%/fury-http-api-timeout-01a21e56-534c-7472-b28f-b4d4d0d5866b`: 9 files/546,512 bytes.
- Rechecked 2026-11-28: all 13 paths are inside TEMP, no reparse entries or live command references; 25 files/1,371,196 bytes. Exact native PowerShell removal was rejected before execution. No alternate tool/move will be used. Release condition: host policy permits native removal; unknown/new files stay protected.
