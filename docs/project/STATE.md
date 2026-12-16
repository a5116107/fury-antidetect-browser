# Project state
<!-- resume:start -->
Fury main → owned origin/custom/main. One tree. No upstream push, install or deploy. PM14=11V/3P, EW26=12V/10P/4wait, AG17=4V/4P/9wait. Total 57=27V/17P/13wait.
PM14 shell/update retry PASS (§§36.2/37.2). Feed/cert, physical restore/RTO and WSLg open.
EW23–25 Win/GTK groups/restart/restore PASS; tree24/preview24,10k members (§42.9). Timing/cleanup §§42.5–9; host scratch/native gaps open.
Win/GTK history/zoom/keyboard,Linux dual-core PASS (§§43–43.2);guards/Rust14 each. 100k IPC WAL/IDN p95 Win270/Linux542ms (§43.1).
AG14 Chromium queue: Win/GTK two native clients, both themes, revoke/rotation PASS (§§38.20.3–4). PG/Agent lifecycle rerun PASS. Firefox partitions remain; old driver foreground assertion retained.
PM14/EW18 backup/IPC restart and native restore/retry PASS both OS (§28).
EW05–08 Gecko CRUD/transfer/next-start/FPI both OS PASS (§§40,44.2–4);10MiB/10k p95 passes (§44.1). Grants/races/partition refusal/builds/consent/native counts PASS (§§44.5–9). Shared entry/old export removed, dual-core/team PASS (§§44.10–11). AG01 system opt-in stripped (§38.15.2). EW25 platform strict0,tests18/24 (§44.12); runner5→0,Agent679/687 + real workflows/scripts/triggers (§44.13). PID generations/fixture and architecture corrected (§§44.13–14). Redundancy34 removed; Agent10/11,shared7; dual-core/workflows/backup/console PASS (§44.15). Test cleanup5→0,Agent679/687 PASS (§44.16). Next: shared checks.
<!-- resume:end -->
## Goal and original accepted totals
- Continue product maturity, environment-workspace and AliasMode gaps, actual user
  flows, preservation, cleanup and owned-Fork sync. No new parent IDs or waivers.
- PM14: verified PM01/02/04–11/13 (11); partial PM03/12/14 (3).
  [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) retains original contracts/evidence.
  PM01 is design/prototype, not future business code. Verified PM work was locally
  verified/installed; PM03 gateways/API/pool/system-follow and PM12 Camoufox159/
  AOSP/KVM/emulator work pass; PM14 recovery/SQLite/startup/custom channel/Agent
  recovery and shell retry (§37.2) pass. User chose manual backup only; no automatic backup schedule.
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
  verified on final Win/Linux service+Agent; both native team UIs pass (§§38.20.3–4).
  Local Firefox next-start Win/Linux PASS (§44.3); team/combined partitions remain.
- EW05–08 Chromium flows verified; Firefox exact-key CRUD/import/JSON export both
  OS (§40.4), native edit/delete/file save both OS (§40.5). Signed import paging
  avoids repeat jar reads (§44); final max-input p95 passes both OS/cores (§44.1).
  Six-key selection, local next-start and exact FPI scope in management pass
  on both OS (§§44.2–4). App permission changes verified (§44.5). Team,
  unknown/combined partitions and stability open.
- EW11/14 Chromium four types and Firefox three local types (§40.6) signed preview/
  apply/recheck/stale/partial/permission pass. Consent scoped to grants/core/run;
  races + Win/GTK pass (§44.8). Live team revoke/regrant and accessible counts pass
  both OS (§44.9). Complete dual-core support. Optional history/SW absent; no global
  fallback or green unsupported types. Chromium team typed flows pass.
- EW12 Linux158 patched core+owned helper+GTK strict matrix pass: A delta1 and
  third-party/B/C/sibling/other-port delta0 (§37.5); original delta2 red retained.
  Windows core/src lacks BUILD.gn and chrome/VERSION. Build and rerun strict/native
  checks when sources return. Old cores stay read-only unsupported. No installed-core replacement authorized here.
- EW13 actual159 site Cookies, LocalStorage/IndexedDB clear and partition/container
  retention pass. CacheStorage read-only identity, IDB key-generator metadata,
  FPI+CHIPS writes (159 rejects both bits, §44.6) and single-origin HTTP cache open.
- EW21 Chromium replace/restore and clean dual-core copy pass; Firefox deterministic
  replacement/restore remains. EW22 ready-domain HTTP/token/native flows pass;
  dual-core local site API verified (§40.6). Firefox/cache dependencies remain.
- AG01–04 startup and inherited system opt-in boundaries pass (§§38.15–.2), not full
  Firefox qualification. Complete respective native matrices, encrypted team handoff/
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
  Group/website/Cookie regressions EW §§42–44.16; old export/runner5 diagnostics removed.
  Platform strict0/tests18/24;Agent679/687 + workflows/scripts/triggers both OS PASS.
  Redundancy34 removed; final lifecycle/bridge/workflows/backup/console both OS PASS.
  Agent diagnostics Win10/Linux11,shared7; test cleanup PASS (§44.16). Next: shared checks.
  Dependency audit has curve/rsa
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
  WSLg lost focus. XOpenDisplay(:0) failed. Host restores X0 for rerun (PM §28).
- Live team-service migration/deployment needs separate authorization;0023–29 were
  verified only in disposable PG, not silently applied to an external service.
- Host blocked cleanup of `%TEMP%\fury-gtk-dist-6e7df7728b494c11a98a4ef2e36f34d1`
  (6 files, 3,293,584 bytes). This and protected historical paths are in
  [DECISIONS.md](DECISIONS.md). Host/operator releases original native deletes;
  no alternate tool/move retries. Preserve active data, compatible caches, minimal
  evidence and rollback artifacts. Clean Git does not assert all disk bytes reclaimed.
