# Project state

<!-- resume:start -->
Task: PV — proxy frontend visual/interaction redesign, verified local delivery.
Base: main cb9823d; local task commit only, no upstream push.
Plan: [PROXY_EXPERIENCE.md](PROXY_EXPERIENCE.md); earlier [PROXY_IMPORT.md](PROXY_IMPORT.md).
PX1-PX5 delivered before PV: encrypted draft/observation, scoped actions and
binding guards; agent 307 pass/2 ignored, desktop 43 pass, parser 16 pass.
PV1/PV2 verified: compact workspace/table, safe drawer, split-pane import,
shared sidebar; no backend/dependency/lock changes or real provider QA probes.
PV3 final packaged checks pass with Vite stopped: import/bind/readback,
long names, dark/light, focus, close/restart, sticky headers and scroll actions.
1280x800 table 432px; 900x560 table 262px; rows 66px; console/page errors 0.
PV4 NSIS exit 0; installed UI and ordinary close/restart/readback pass.
All five stored tables unchanged: 1 profile, 21 proxies, settings/checks/drafts.
Evidence: dist-win/proxy-visual-native.log, proxy-visual-candidate.json,
proxy-visual-installed.json; rollback-proxy-visual/ holds old programs and DB.
Agent SHA256 c942fa8fa37fd0813305479fb26a850d3847d548eaf3b7fb38c2ac4da0e78b1f.
Current installed Fury is open on redesigned proxy page; Vite/fixtures exited.
Next: no ready work in PV local scope. Preserve team/provider acceptance and
inherited host-rejected cleanup below; no upstream push or cleanup bypass.
<!-- resume:end -->

## Acceptance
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
