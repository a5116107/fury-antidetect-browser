# Project state

<!-- resume:start -->
Task: PM06.1 ingress bounds committed as 86b38e3; PM09 complete; total 14.
Authorization: global remaining tasks; local build/install/commit; preserve user data.
Current: main 86b38e3, based on PM09 commit d957c40; no push to official upstream.
Verified full tasks: PM01/02/05/09 (4); PM03/06/14 partial (3); PM04/07/08/10/11/12/13 open (7).
PM09: agent 328 passed/2 ignored; desktop 46 passed; installed Chromium/native
flow, restart, data preservation, rollback and normal launch all PASS (PRODUCT_MATURITY.md §17).
PM06.1: API ingress max 32 concurrent requests, 3s header/body read deadline,
overflow 503 and stalled request 408; dispatch is not under the read deadline.
Agent: 330 passed/2 ignored; PM06.1 targeted tests 2/2; release check PASS.
PM06 v1 route/scope/pagination/error contract is frozen in PRODUCT_MATURITY.md §19;
token lifecycle, CRUD, idempotency, settings UI and installation remain open.
PM06 source changes are not yet installed.
Proof: dist-win/mirror-{native,agent-tests,desktop-tests,build}.log;
dist-win/mirror-installed-final.log (installed binaries, isolated FURY_HOME, exit 0).
Rollback: dist-win/rollback-mirror; installed user data and core preserved.
PM03.4 pool sharing rule awaits the user answer; existing manual sharing remains unchanged.
The workspace Widevine fixture was removed. Historical TEMP waits plus five
task-owned HTTP test scratch dirs remain; deletion was tool-policy rejected.
Next: implement PM06 token/listener/settings from §19 while the PM03.4 pool
allocation rule awaits the user answer; then continue PM03.4/.5 in original scope.
<!-- resume:end -->

## Acceptance
- Original PM total: 14; verified PM01/PM02/PM05/PM09 (4); PM03/PM06/PM14 partial (3); PM04/PM07/PM08/PM10/PM11/PM12/PM13 open (7).
- PM01: verified plan + actual 8-page/32-state prototype, not future business code.
- PM02: installed network settings, explicit system fixed-proxy read, validation,
  front failure/recovery and unchanged OS proxy/data. Plan sections 8/13.
- PM05: complete favorites/views/columns/bulk annotation/undo/permissions/performance;
  shared 141, desktop 45, agent 317/2 ignored at delivery; isolated PostgreSQL roles/
  CAS PASS, native 1k/10k and installed restart/data PASS. Plan section 15.
- PM03: .1/.2 installed, request metadata and guarded manual session change.
  .3 source/runtime/native/installed delivery verified; real supplier/team E2E pending.
  .4 pools/leases and .5 optional system/PAC following retain original acceptance.
- PM04: pending unified real-browser/DNS/WebRTC/IPv6/location check/history.
- PM06: partial; loopback ingress bounded/timeout committed at 86b38e3, source-verified
  but not installed. v1 contract
  frozen in PRODUCT_MATURITY.md §19; CRUD/token settings/pagination/idempotency remain pending.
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
- `%TEMP%/fury-front-proxy-iybedsym`: 3 files/66,144 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-front-proxy-836xzdwp`: 1 files/2,092 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-1540b620dc1b`: 3 files/189,336 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-15568fcd345c`: 3 files/189,336 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-156ee9febf7d`: 3 files/193,456 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d69-5c5e-74b2-9c24-d77925392b48`: 1 files/61,440 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d6d-fa63-74d3-9344-e8f699facba7`: 1 files/61,440 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-profile-metadata-01a21d6d-fa76-75d2-b0fd-adf88cdeb527`: 1 files/61,440 bytes. Earlier owner/consumer evidence recorded; native removal was denied. No alternate delete, move, or ignore path is used.
- `%TEMP%/fury-http-api-capacity-01a21e55-9965-7350-bab2-99a0eb614feb`, `%TEMP%/fury-http-api-capacity-01a21e57-5e64-7c82-9db2-0eec4cd93e4e`, `%TEMP%/fury-http-api-capacity-01a21e58-e609-7913-937c-f8ca1361bf9e`, `%TEMP%/fury-http-api-capacity-01a21e59-3c00-7102-a015-61431c193d90`, and `%TEMP%/fury-http-api-timeout-01a21e56-534c-7472-b28f-b4d4d0d5866b`: 9 files/546,512 bytes from this task's early red integration runs. The green test teardown now creates no new leftovers. Exact native PowerShell removal was rejected before execution by tool policy; Resource Reclaim forbids routing the same target through another tool or move.
- Release condition: host permits removal of these exact inactive paths. Unknown/new files stay protected.
