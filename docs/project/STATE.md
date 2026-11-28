# Project state

<!-- resume:start -->
Task: PM04 health/history verified and installed; original total 14; main.
Authorization: local edits/tests/build/install/commit; preserve user/OS data and
rollback; no official-origin push. Base b076566. Totals 6 done/2 partial/6 open.
Contract/evidence: PRODUCT_MATURITY.md section 22. Agent 367 passed/2 ignored
(health 10), desktop 46, probe JS 12, fixture/helper regressions 4 passed.
Installed native health run/cancel/history/settings/copy, 2 themes/2 sizes,
keyboard, 12px/4.5:1 labels and immediate historical invalidation PASS.
Real Chromium two-hop/DNS/IPv6/429/tab preservation/restart/encryption PASS.
Native real-server sealing/import/binding/lock/launch/health/encrypted cookie
push and owner/foreign boundaries PASS; member handoff remains separate.
Windows Known Folder fixture isolation fixed: explicit FURY_HOME owns both
shell settings/window-state; real preferences hashes unchanged. Fixture metadata
from the failing run removed; local mode and original machine ID retained.
Actual-user readback PASS: 1 profile/21 proxies; all 11 SQLite table digests,
core SHA and system proxy unchanged; integrity=ok. Actual rollback/reinstall PASS.
NSIS exit 0; sidecar exact identity; shell only documented UNK->NSS tag differs.
Owned fixture processes/containers/scratch reclaimed; historical rejected TEMP
paths protected. Obsolete 139-line verifier removed after migrated controls PASS.
Next: PM07 persisted run/claim/cancel/restart contract and existing farm dispatch
integration, then task-center UI/native acceptance. PM10 manifest/per-profile pin
is also dependency-ready. Supplier live/signing waits do not block this local work.
<!-- resume:end -->

## Acceptance
- Original PM total: 14; verified PM01/PM02/PM04/PM05/PM06/PM09 (6); PM03/PM14 partial (2); PM07/PM08/PM10/PM11/PM12/PM13 open (6).
- PM01: verified plan + actual 8-page/32-state prototype, not future business code.
- PM02: installed network settings, explicit system fixed-proxy read, validation,
  front failure/recovery and unchanged OS proxy/data. Plan sections 8/13.
- PM05: complete favorites/views/columns/bulk annotation/undo/permissions/performance;
  shared 141, desktop 45, agent 317/2 ignored at delivery; isolated PostgreSQL roles/
  CAS PASS, native 1k/10k and installed restart/data PASS. Plan section 15.
- PM03: .1/.2 installed, request metadata and guarded manual session change.
  .3 source/runtime/native/installed and native owner team transport verified;
  real supplier and multi-member handoff acceptance remain pending.
  .4 local pool implementation and installed acceptance verified per §20; .5
  system fixed-follow locally verified per §21; real supplier/team acceptance pending.
- PM04: verified real-browser identity/context/network/location checks, bounded
  encrypted history, explicit optional services, permissions, native UI/install/
  rollback/data preservation and Windows configuration isolation. Plan section 22.
- PM06: locally verified complete: PM06.1 ingress bounds, PM06.2 scoped
  CRUD/check/import/rotate/credential routes, keyset pagination, ETag/If-Match,
  token-bound idempotency, RFC 9457 and settings UI. Final source: agent 353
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
- Native owner sealing/import/binding/lock/launch/health and encrypted bundle push
  now pass with local Docker/server/core. Multi-member key handoff/takeover and
  independent-machine restore remain unverified, not environment-blocked; these
  are distinct from metadata/health permissions and still do not close PM13.

## Owned cleanup wait (host/operator release: permitted native removal)
- The workspace former `WidevineCdm/` import (4 files/22,972,850 bytes) is removed
  after target validation inside the repository. Installed core and rollback were preserved.
- `%TEMP%/fury-front-proxy-{iybedsym,836xzdwp}`: 4 files/68,236 bytes.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-{1540b620dc1b,15568fcd345c,156ee9febf7d}`, `fury-profile-metadata-01a21d69-5c5e-74b2-9c24-d77925392b48`, `fury-profile-metadata-01a21d6d-fa63-74d3-9344-e8f699facba7`, `fury-profile-metadata-01a21d6d-fa76-75d2-b0fd-adf88cdeb527`: 12 files/756,448 bytes.
- `%TEMP%/fury-http-api-capacity-{01a21e55-9965-7350-bab2-99a0eb614feb,01a21e57-5e64-7c82-9db2-0eec4cd93e4e,01a21e58-e609-7913-937c-f8ca1361bf9e,01a21e59-3c00-7102-a015-61431c193d90}` and `%TEMP%/fury-http-api-timeout-01a21e56-534c-7472-b28f-b4d4d0d5866b`: 9 files/546,512 bytes.
- Rechecked 2026-11-28: all 13 paths are inside TEMP, no reparse entries or live command references; 25 files/1,371,196 bytes. Exact native PowerShell removal was rejected before execution. No alternate tool/move will be used. Release condition: host policy permits native removal; unknown/new files stay protected.

- Farm test cleanup: identified 287 UUID-named TEMP directories, 287 farms.json files/669,325 bytes, matching the old test producer. A native removal command with path/link/content/process checks was rejected before execution on 2026-11-28; none were deleted. These historical paths remain protected pending host-policy release. New farm-test fixtures leave zero directories after regression.
- Retained cleanup inventory: `dist-win/pm06-local-api/farm-cleanup-candidates.xml` was part of the rejected native cleanup command; no alternate removal attempted.
- Interrupted API fixture `%TEMP%/fury-local-api-hccz5rzs`: 139 files/7992874 bytes. Its native removal was rejected before execution; host/operator releases native removal. The shared helper now allows a bounded 10-second WebView flush; real 4-second Windows-lock, failed-body/repetition and bounded-failure tests pass. Installed API verification repeated twice with cleanup PASS.
- PM04 test scratch: 13 `fury-health-{history,work}-UUID` TEMP roots from this turn, 27 files/4,830,600 bytes; path/link/content/process inventory verified. Native exact-name removal was rejected before execution; keep these roots pending host/operator release, no alternate tool. Producer now explicitly closes SQLite pools before TempDir; focused tests pass with no additional roots.
