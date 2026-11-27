# Project state

<!-- resume:start -->
Task: PM05 verified installed; PM03.3 API extraction now dependency-ready.
Authorization: global remaining work, complete tasks, scoped cleanup; preserve data.
Base: main ece8504; local task commits only, no official-upstream push.
Plan: PRODUCT_MATURITY.md sections 15/14; original 14 tasks retained.
PM05: favorites/views/columns/metadata preview, stop/retry/conflict/undo,
per-operator preferences and native 1k/10k verification delivered in place.
Evidence: shared 141, desktop 45, agent 317 pass/2 ignored; team PostgreSQL
permission/CAS tests PASS; native main/minimum/restart/storage/1k/10k PASS.
Installed NSIS exit 0; hashes match (desktop UNK/NSS marker only); five tables
unchanged (1 profile/21 proxies), OS proxy unchanged; rollback-profile-workspace.
User supplied two plain-text API templates; endpoint-unknown blocker resolved.
Next: commit PM05; PM03.3 explicit fetch->redacted preview->confirmed import,
through saved front, no automatic real-provider requests or quota consumption.
No guessed expiry; PM03.4/PM03.5 and PM04/PM06-PM14 remain open.
Cleanup: native PowerShell removal rejected again; no alternate tool/shell retry.
New fixture producers reclaimed; older exact paths remain in cleanup wait.
<!-- resume:end -->
## Acceptance
- PM03: partial — .1/.2 verified installed; .3/.4/.5 and external acceptance remain open. Duration parameters only; no expiry countdown, per user decision.
- PM05: verified installed — section 15; full original favorites/views/columns/bulk/performance acceptance.
- PM01: verified — 14 unique tasks and actual 8-page/32-state prototype.
- PM02: verified local delivery — see PRODUCT_MATURITY.md sections 8/13; installed UI/data/OS settings checked.
- PV1/PV2: verified — sourced existing UI replacement, shared shell, compact table/ drawer/import; loading/retry and multibyte name feedback.
- PV3: verified — final packaged native journeys, dark/light, 900x560/1280x800, details/focus/scroll/long-name save/readback; no real provider operations.
- PV4: verified local delivery — source build, installer, installed restart, all-table digest/IPC readback; task commit only, no upstream sync.
- PX1: verified — commercial workflow review and product acceptance in plan.
- PX2: verified — encrypted recovery, scoped observations, mutation/binding guards, safe null/empty-ID unbind and localized recovery errors.
- PX3: verified — filters, visible selections, batch progress/cancel/retry, delete protections and unified current/historical verdicts in native UI.
- PX4: verified locally — import-to-binding handoff, immediate saved readback, unsaved confirmations, keyboard/focus, 900-CSS-pixel UI and native restart.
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
- Installed PX close/restart verified: native controls and independent IPC/SQLite
  readback retain front settings and saved inventory.
- Full team sync/launch E2E remains untested; PM05 annotation API roles verified;
  remaining owner: operator; release: isolated sealing/import/binding acceptance. CP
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

- PM05 failed-store fixtures: `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-1540b620dc1b`,
  same prefix ending `15568fcd345c` and `156ee9febf7d`: 9 files/572128 bytes.
  Tests now close SQLite pools before teardown; originals retained for host cleanup.

- Additional PM05 teardown-race fixtures: `%TEMP%/fury-profile-metadata-01a21d69-5c5e-74b2-9c24-d77925392b48`,
  `01a21d6d-fa63-74d3-9344-e8f699facba7`, `01a21d6d-fa76-75d2-b0fd-adf88cdeb527` under same prefix:
  3 files/184320 bytes; producer now bounded-retries native handle release, new runs leave none.
