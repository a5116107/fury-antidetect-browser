# Project state

<!-- resume:start -->
PM07 verified/installed; original14; main9bd33ad; local code/tests/build/install/
commit authorized; user/OS data+rollback preserved; no official-origin push.
Totals7 done/2 partial/5 open. Contract PRODUCT_MATURITY.md section23.
Single farm scheduler: once/daily warm+health, persisted fences/global6/OS lease,
cancel+cleanup, crash review/no replay, failed-only retry, corrupt storage reload,
request replay guard. Old WarmDialog/duplicated UI and native wrappers removed.
Final source agent380/2existing ignored, desktop46 PASS; TypeScript/Vite/NSIS PASS.
Native consent/create/time/pause/reopen/cancel/partial+retry/unsaved/search/delete/
keyboard/contrast/2themes/2sizes/one-title PASS; tasks-installed-ui.log.
Real Chromium batch/cancel/occupied/restart/failed-only retry PASS (tasks-runtime).
Native team task+real lock/permission+encrypted bundle PASS; installed-team.log.
NSIS exit0; original-data readback+rollback PASS; 11tables/integrity/farm/settings/
core/OS proxy unchanged. Desktop differs only UNK->NSS Tauri marker; agent exact.
New fixture cleanup PASS. Prior rejected historical scratch remains protected.
Next dependency-ready PM10: verify available genuine core versions, extend existing
installer/launch+profile pin+recovery; PM08 also ready after PM07. Do not mark them
complete from prototypes. Supplier/signing are scoped waits, not global blockers.
<!-- resume:end -->

## Acceptance
- Original PM total: 14; verified PM01/PM02/PM04/PM05/PM06/PM07/PM09 (7); PM03/PM14 partial (2); PM08/PM10/PM11/PM12/PM13 open (5).
- PM01: verified plan + actual 8-page/32-state prototype, not future business code.
- PM02: installed network settings, explicit system fixed-proxy read, validation,
  front failure/recovery and unchanged OS proxy/data. Plan sections 8/13.
- PM05: verified favorites/views/columns/bulk editing/undo/permissions/performance;
  real PostgreSQL roles/CAS, native 1k/10k, install/restart/data PASS. §15.
- PM03: .1/.2 installed, request metadata and guarded manual session change.
  .3 source/runtime/native/installed and native owner team transport verified;
  real supplier and multi-member handoff acceptance remain pending.
  .4 local pool implementation and installed acceptance verified per §20; .5
  system fixed-follow locally verified per §21; real supplier/team acceptance pending.
- PM04: verified real-browser identity/context/network/location checks, bounded
  encrypted history, explicit optional services, permissions, native UI/install/
  rollback/data preservation and Windows configuration isolation. Plan section 22.
- PM06: verified ingress bounds, scoped CRUD/check/import/rotate/credential routes,
  keyset pagination, ETag/If-Match, token-bound idempotency, RFC 9457/settings UI.
  Source/native/UI build and NSIS install PASS. §19.
  Installed Settings→Local API enable/token/copy/use/revoke/401/disable and
  close/reopen defaults pass. Five user table digests match; no test token,
  idempotency row or API setting remains. Remaining API gap: none locally.
- PM07: verified installed task center, single scheduler, persisted claim/run fence,
  cancellation cleanup, no restart replay, failed-only retry and current team permissions.
  Agent380/2 ignored, desktop46; native UI/runtime/team/install/data/rollback PASS. §23.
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
- Additional failed test scratch `%TEMP%/fury-health-recovery-01a2222d-06ba-7213-95b7-3f4cc8578f05`: one fixture.db/139264 bytes; bounded native removal rejected before execution in PM07. Host/operator releases native removal; producer now covers real 600ms exclusive handles.
- PM04 test scratch: 13 `fury-health-{history,work}-UUID` TEMP roots from this turn, 27 files/4,830,600 bytes; path/link/content/process inventory verified. Native exact-name removal was rejected before execution; keep these roots pending host/operator release, no alternate tool. Producer now explicitly closes SQLite pools before TempDir; focused tests pass with no additional roots.
