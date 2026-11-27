# Project state

<!-- resume:start -->
Task: PM01/PM02 — plan and first-stage network experience, verified local delivery.
Authorization: plan then PM02 code; operator approved graceful profile closure/install.
Base: main d1727e7; task-only local commit, no upstream push.
Plan: [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md), 14 tasks; PM03-PM14 planned only.
PM01: 8-page/32-state working prototype and plan/link/recovery checks pass.
PM02: Windows read-only fixed proxy discovery, draft/apply/discard, network tab,
honest 429/auth/timeout verdicts, keyboard/focus, 4.5:1 primary contrast verified.
Evidence: final native Tauri/agent and UIA at 900x560/1280x800, dark/light;
real Chromium two-hop fixtures, 6-second/64KiB/error protections pass.
Installed: NSIS exit 0; agent exact hash, shell only Tauri installer-marker differs.
Normal close/restart and all five table digests unchanged; OS proxy unchanged.
1 profile / 21 proxies / 1 credential / 1 project / 22 settings retained.
Evidence: dist-win/maturity-network-{runtime,native,build}.log and installed.json;
rollback-maturity-network/ protects previous executables and DB (integrity=ok).
Current installed Fury is open at Settings > Network; fixture/prototype tools closed.
Next: PM03 is proposed. Preserve inherited provider/team/cleanup waits below; no bypass.
<!-- resume:end -->

## Acceptance
- PM01: verified — plan links/14 unique tasks and actual 8-page/32-state prototype.
- PM02: verified local delivery — see PRODUCT_MATURITY.md sections 8/13; installed UI/data/OS settings checked.
- PV1/PV2: verified — sourced design, existing frontend replacement and shared
  shell, compact table/drawer/import; loading/retry and multibyte name feedback.
- PV3: verified — final packaged native journeys, dark/light, 900x560/1280x800,
  details/focus/scroll/long-name save/readback; no real provider operations.
- PV4: verified local delivery — source build, installer, installed restart,
  all-table digest/IPC readback; task commit only, no upstream sync.
- PX1: verified — commercial workflow review and product acceptance in plan.
- PX2: verified — encrypted recovery, scoped observations, mutation/binding
  guards, safe null/empty-ID unbind and localized recovery errors.
- PX3: verified — filters, visible selections, batch progress/cancel/retry,
  delete protections and unified current/historical verdicts in native UI.
- PX4: verified locally — import-to-binding handoff, immediate saved readback,
  unsaved confirmations, keyboard/focus, 900-CSS-pixel UI and native restart.
- PX5: verified local delivery — final source tests/build, NSIS install,
  installed controls/restart, executable identity and unchanged-data readback;
  source/docs/tests in the local task commit, no upstream sync authorized.
- CP1: verified — old boolean-429 reason regression failed, now passes; old
  ten-row fixture needed 30 tunnels, new path needs 10 with distinct sessions.
- CP2: verified — single-flight route-bound 60-second protocol hints; no cached
  IP/auth, actual error observation, no diagnostic redial; hanging checker
  returns in 6.01 s; no-fallback and real Chromium regressions pass.
- CP3: verified — live first two rows both returned SG/city/zone in 2239/2011 ms;
  local DB-IP source and compact connected-but-limited state tested natively.
- CP4: partial — source/build/installed app and unchanged saved data verified;
  live original ten-row timing awaits operator repaste after draft loss. Native
  startup helper corrected and fresh window opening proved. User notified.
- BI1: verified — shared parsing regressions and limits, 16 focused parser tests.
- BI2: verified locally — offline/redacted preview, chained protocol detection,
  selected import, duplicate/session identity, encryption and failure fixtures.
- BI3: verified — installed native paste/parse/check/save/readback and minimum
  width/accessibility; TypeScript/Vite; queue cancellation/concurrency regressions.
- BI4: local source, build and installed app delivered; runtime/data verified.
  Source/docs/tests included in the local commit. Team-server integration not
  exercised; existing sealing/permissions retained in code. Task-owned cleanup
  wait below is not complete and the worktree is not described as clean.
- FP1: verified — four HTTP/SOCKS5 combinations, remote exit DNS, encrypted
  persistence and no-fallback failures; full Windows agent suite passes after
  correcting POSIX-only test harness assumptions.
- FP2: verified — settings/API/translations built; native installed UI validation,
  save/read, disable/re-enable and narrow-width accessibility tested. Screenshot:
  `dist-win/front-proxy-settings.png`. Default IP-check success remains unverified
  while ipinfo rate-limits this exit; its actual error path was tested instead.
- FP3: verified local delivery — current-user installer succeeded, new runtime was started
  over the existing data. Agent SHA256 matches the release binary; shell differs
  only at the three-byte Tauri `UNK`/`NSS` installer-channel marker. Source and
  checkpoint are included in this local commit; no upstream push is authorized.
  Source-built NSIS package: `target/release/bundle/nsis/`.

## Verification limits
- Real provider source-IP policy and final dynamic egress: owner is the operator
  supplying/importing a provider endpoint and credentials; release is an actual
  two-hop provider check. No provider/account data was invented.
- Default IP-check endpoint: HTTP 429 confirmed independently. An alternate IP
  checker returned HTTP 200 through the same listener and succeeded through the
  installed agent with the saved front hop. Default endpoint was not changed.
- Installed normal close/restart is now verified for PX: native controls and
  independent IPC/SQLite readback retain the front settings and saved inventory.
- Team-server E2E remains untested; owner: operator of a test team server;
  release: isolated team roles/sealing/import/binding acceptance. Original CP
  ten-row provider timing awaits the operator repasting its rows into Fury.

## Owned cleanup wait
- Repository `WidevineCdm/`: 4 files, 22,972,850 bytes. Early batch verifier used
  `FURY_CORE=.` and the agent staged a CDM into the repository. The producer now
  uses a missing path inside its isolated home; the corrected runtime run passes
  and leaves no import temp home. Host rejected native cleanup before execution.
  No retry through another tool. Owner: host/operator; release: permitted removal
  of this task-owned disposable directory. Never stage it or ignore it to claim
  a clean worktree. Real installed core/rollback artifacts are protected.
- `%TEMP%/fury-front-proxy-iybedsym`: failed verifier left about 65 KiB of test
  database/logs after a SQLite handle-lifetime bug. Script now closes that handle.
  Native cleanup was rejected by host policy; preserve the path, no tool/shell
  retry. Owner: this task; release: host-supported cleanup permission/status.

- PX fixture cleanup: `%TEMP%/fury-front-proxy-836xzdwp`, runtime.log only
  (2092 bytes); test exited, host rejected cleanup before execution. No retry.
