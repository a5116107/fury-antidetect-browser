# Project state
<!-- resume:start -->
Fury main → owned origin/custom/main. Win/Linux §40.8 PASS. One tree. Upstream push off. Actions=false. PM14=11V/3P; EW26=12V/10P/4wait; AG17=4V/4P/9wait unchanged. No install/deploy.
AG14 encrypted team queue verified with disposable PG only (§38.20.3). Windows native both themes, keyboard and ORK rotation PASS. Broad driver foreground assertion retained. Linux local API+GTK PASS, team GTK open.
PM14/EW18 backup §28. Win/Linux 26/25, Edge 19 PASS. Both IPC status retry + restart PASS. Win native create, history/status warnings, refresh, labels, preview, restore, pref rollback PASS. GTK component rollback/retry PASS. Prior Win 1000 pass/2 ignored.
PM14 update checks, preference retry and install concurrency verified (§36.2). Edge 10 simulated, Win desktop 80, Linux update 11 pass. Win native unconfigured reload PASS. Operator feed/cert, physical recovery/RTO and WSLg open.
EW05–08 Gecko CRUD/JSON PASS (§40.4). Native both OS edit/delete/save PASS. Linux dual-core Header/file/10k/drafts/keyboard and pending controls PASS (§40.5). Gecko 10k preview2139/2259ms; p95/2s target open. X11-before-DBus and strict child-window focus fixed; regression Win15/Linux22 pass. EW11/13/14/22 Gecko default-container site Cookie cleanup, Win/Linux native and API pass. 6/6 blank starts PASS. Next capture first-preview failure with stage/close. Prior unavailable + cleanupFailed open. Cache isolation open; FPI+CHIPS guarded; raw BiDi incomplete. Plain internal-host CONNECT has no capability/body; no blanket routing change. EW12 Win sources absent; no second tree. Protected scratch host/operator (§DECISIONS).
EW23/25 views/recovery PASS (§41). Win perf PASS (§42.3). GTK10k flows/SQLite/trace PASS; fold112ms PASS then256ms FAIL at CPU100%; max task182ms. Tree/focus/restore both OS PASS. Next Gecko team/partition gaps; preview/perf open. Cleanup DECISIONS.
<!-- resume:end -->
## Goal and original accepted totals
- Continue product maturity, environment-workspace and AliasMode gaps, actual user
  flows, preservation, cleanup and owned-Fork sync. No new parent IDs or waivers.
- PM14: verified PM01/02/04–11/13 (11); partial PM03/12/14 (3).
  [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) retains original contracts/evidence.
  PM01 is design/prototype, not future business code. Verified PM work was locally
  verified/installed; PM03 gateways/API/pool/system-follow and PM12 Camoufox159/
  AOSP/KVM/emulator work pass; PM14 recovery/SQLite/startup/custom channel/Agent
  recovery pass. User chose manual backup only; no automatic backup schedule.
- EW26: verified EW01–04/EW09–10/EW15–20 (12); partial EW05–08/EW11–14/EW21/EW22
  (10); pending EW23–26 (4). [ENVIRONMENT_WORKSPACE.md](ENVIRONMENT_WORKSPACE.md)
  §§38.1/39.1 retains original acceptance. AG original17: verified AG06/07/08/16 (4), partial
  AG01/05/09/14 (4), pending AG02–04/AG10–13/AG15/AG17 (9); see PM §38.5.
- PV5/PV6 protocol/import/exit-country grouping were verified, installed and Fork-
  delivered; [PROXY_EXPERIENCE.md](PROXY_EXPERIENCE.md). Native Chromium team handoff/
  locks/revocation/rotation and same-WebView A/B/A/B/A account/org isolation passed
  at37a3a90; do not reopen those met observations as generic manual sign-off.
## Developer-owned remaining work and closing conditions
- AG14 XLSX and local Chromium pending/version/scope/cancel/once-start/partial
  Win/Linux verified (§38.20.1). Team Chromium authority/encrypted handoff/revocation
  verified on final Win/Linux service+Agent (§38.20.3), Windows native team UI pass;
  Linux team GTK not inferred. Source synced0f5f9b4; Firefox partition remains.
- EW05–08 Chromium flows verified; managed Firefox exact-key CRUD/import/JSON
  export pass both OS (§40.4); native both OS edit/delete/file save pass (§40.5).
  Timing verified (§40.8); Linux dual-core Header/file/10k/drafts/pending pass (§40.5).
  Team, preview timing/stability and FPI+CHIPS remain;
  private-mode/unknown provenance stays read-only, no implicit store mapping.
- EW11/14 Chromium four types and Firefox three local types (§40.6) signed preview/
  apply/recheck/stale/partial/permission flows pass. Complete missing dual-core
  support. Optional history/SW absent; never use whole-environment fallback or
  green unsupported types. Actual Chromium team typed flows already pass.
- EW12 Linux158 patched core+owned helper+GTK strict matrix pass: A delta1 and
  third-party/B/C/sibling/other-port delta0 (§37.5); original delta2 red retained.
  Windows core/src lacks BUILD.gn and chrome/VERSION. Build and rerun strict/native
  checks when sources return. Old cores stay read-only unsupported. No installed-core replacement authorized here.
- EW13 actual159 site Cookies, LocalStorage/IndexedDB clear and partition/container
  retention pass. CacheStorage read-only identity, IDB key-generator metadata,
  FPI+CHIPS write qualification and single-origin HTTP-cache implementation open.
- EW21 Chromium replace/restore and clean dual-core copy pass; Firefox deterministic
  replacement/restore remains. EW22 ready-domain HTTP/token/native flows pass;
  dual-core local site API verified (§40.6). Firefox/cache dependencies remain.
- AG01–04 startup restriction boundary passes (§38.15), not full Firefox capability
  qualification. Complete respective native matrices, encrypted team handoff/
  permissions, extensions, Playwright connection and actual page/user flows.
- AG05 12/14 compatible routes, connection/usage/create/update/delete/CookieURL
  pass (§38.7.1); cache and identity mappings need actual qualified domain service,
  not legacy trim/reseed. Resolve only affected contract choices; no blanket block.
- AG09 local tabs/fields/upload/network/console/HAR/client upgrade verified; Firefox
  Playwright and complete tracing remain. AG10 remote MCP needs PKCE/scoped device
  sessions and revoke/offline/reconnect proof, not merely local config switches.
- AG11/12 BYO-model service/AI workspace/task/script-repair journeys remain; enforce
  approved limited tools, secret boundaries, streaming/stop/receipts/recovery.
- AG13 upgrade/migration fingerprint baseline across cores/machines and legitimate
  change/unknown/mismatch/reseed-invalidated states remain. AG15 dual-core image/
  video controls/site exceptions and domain/frame/focus/one-time credential fill open.
- EW23–26 and AG17 require original integrated regressions, native platform matrix,
  final dead-path/help/license cleanup and authorized package/install/rollback.
  Slice commits do not close parents. Existing dependency audit has curve/rsa
  observations; three serde_json findings were fixed by1.0.157, not a zero-risk claim.
## External observations and release conditions
- PM03 operator completes actual supplier allowlist/quota/response/manual extraction
  and final two-hop egress. CP1–3 pass; CP4 real10-row timing needs operator repaste.
  Checker429 vs alternate200 is lookup-limit, not general proxy failure. Never
  silently change a running environment's exit; URL templates are not live proof.
- PM12 no Android/ADB interface found. Device holder supplies phone for APK TLS/
  pair/revoke/offline/start/stop/tasks; emulator proof is distinct.
- PM14 operator supplies owned feed/certificate and actual signed target update;
  second physical machine/OS-bound data/agreed dataset/window for restore/RTO.
  WSLg input passed once, then lost focus. Host restores X0 for rerun (PM §28).
- Live team-service migration/deployment needs separate authorization;0023–29 were
  verified only in disposable PG, not silently applied to an external service.
- Protected historical scratch/assets/bytecode: exact paths/bytes/owners are in
  [DECISIONS.md](DECISIONS.md). Host/operator releases original native deletes;
  no alternate tool/move retries. Preserve active data, compatible caches, minimal
  evidence and rollback artifacts. Clean Git does not assert all disk bytes reclaimed.
