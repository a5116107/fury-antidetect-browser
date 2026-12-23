# Project state
<!-- resume:start -->
Task: Global maturity closure; AG15 service verified; native fill, EW23-26/AG17 remain.
Authorization: Continue; commit/push origin/custom/main; preserve Docker/WSL and user data.
Verified command: python -B tools/verify-profile-group-schema.py --server-tests; cargo clippy -p fury-server --all-targets -- -D warnings; Agent/Desktop suites and strict Clippy.
Verified result: PG 79/0/0; Agent 773 passed/2 ignored; Desktop 87/0/0; Clippy passes. Native team journey untested.
Verification source: §38.25.6; migration/API, Agent/Tauri, recovery and RLS fixture.
Next action: Resume AG15 native team journey plus EW23-26/AG17 ready acceptance; keep WSL/core blocker scoped.
Attempt: 3
Blocker: Chromium158 core/src is an empty mountpoint; Ubuntu stopped while Docker runs.
Blocker owner: Host/operator mounts source or clears WSL blocker.
Release condition: core/src has BUILD.gn and chrome/VERSION, or WSL blocker clears.

Protected: DECISIONS paths,team/memory/Gecko roots;%TEMP%/fury-health-work-01a291b8-b3d6-7943-8503-9fd2a8865c53(3files/539536B),delete blocked before execution;releases;no retry.UnknownDec6 retained.
<!-- resume:end -->
## Goal and original accepted totals
- Continue product maturity, environment-workspace and AliasMode gaps, user flows, preservation, cleanup and Fork sync; keep original acceptance.
- PM14: PM01/02/04–11/13 verified (11), PM03/12/14 partial (3); [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) retains contracts. PM01 is design-only; PM03 gateways/API/pool/system-follow, PM12 Camoufox159/AOSP/KVM/emulator and PM14 recovery/SQLite/startup/custom channel/Agent recovery/shell retry (§37.2) pass; manual backups only.
- EW26: EW01–04/EW09–10/EW15–20 verified (12), EW05–08/EW11–14/EW21/EW22 partial (10), EW23–26 pending (4); [ENVIRONMENT_WORKSPACE.md](ENVIRONMENT_WORKSPACE.md) §§38.1/39.1 retains acceptance. AG17 original17: 7 verified, 6 partial, 4 pending (see PM §38.5).
- PV5/PV6 protocol/import/exit-country grouping verified, installed and Fork-delivered; [PROXY_EXPERIENCE.md](PROXY_EXPERIENCE.md). Native Chromium team handoff/locks/revocation/rotation and same-WebView A/B/A/B/A isolation passed at37a3a90; do not reopen.
## Developer work and closing conditions
- AG14 XLSX and local Chromium pending/version/scope/cancel/once-start/partial
  Win/Linux verified (§38.20.1). Team Chromium authority/encrypted handoff/revocation
  verified on final Win/Linux service+Agent; both native team UIs pass (§§38.20.3–4).
  Local Firefox Win/Linux PASS (§44.3); team Win default/FPI+six-key container/CHIPS
  native1280/900, missing-store and in-flight cancel/revoke PASS (§38.20.5);
  Org-key rotation/session no-replay and full cancel/revoke Win/Linux PASS; combined open.
- EW05–08 Chromium flows verified; Firefox exact-key CRUD/import/JSON export both
  OS (§40.4), native edit/delete/file save both OS (§40.5). Signed import paging
  avoids repeat jar reads (§44); final max-input p95 passes both OS/cores (§44.1).
  Six-key selection, local next-start and exact FPI scope in management pass
  on both OS (§§44.2–4);Cookie row entry/native files2OS pass(§44.23). Rights (§44.5). Team,
  unknown/combined partitions and stability open.
- EW11/14 Chromium four types and Firefox three local types (§40.6) signed preview/
  apply/recheck/stale/partial/permission pass. Consent scoped to grants/core/run;
  races + Win/GTK pass (§44.8). Live team revoke/regrant and accessible counts pass
  both OS (§44.9). Complete dual-core support. Optional history/SW absent; no global
  fallback or green unsupported types. Chromium team typed flows pass.
- EW12 Linux158 patched core+owned helper+GTK strict matrix pass: A delta1 and
  third-party/B/C/sibling/other-port delta0 (§37.5); original delta2 red retained.
  core/src is an empty mountpoint;original ext4 source158/HEAD1de57fa+out exists.
  Mount privilege awaits user;developer reruns native checks after grant.Old cores stay read-only.
- EW13 actual159 site Cookies, LocalStorage/IndexedDB clear and partition/container
  retention pass. IDB key-generator metadata passes (§38.2); CacheStorage read-only
  identity, FPI+CHIPS writes (159 rejects both bits, §44.6) and single-origin HTTP cache open.
- EW21 Chromium replace/restore and clean dual-core copy pass; Firefox deterministic
  replacement/restore remains. EW22 ready-domain HTTP/token/native flows pass;
  dual-core local site API verified (§40.6). Firefox/cache dependencies remain.
- AG01–04 startup/config/isolation and XPI/session/native-control Win PASS (§38.15).
  AG03 local/signed/AMO/team Win+Linux and GTK1280/900 PASS (§§38.15.14–15).
  AG02 Windows PG+native two-client encrypted handoff/recovery
  PASS (§38.15.11); unsupported restrictions rejected before network/profile writes.
  AG01/02 Win/Linux native DevTools/export + same-core regressions pass (§§38.15.17–18);
  0304 one-shot native+OTP fix bothOS PASS(§38.15.19);team fill/wipe/final+AG04 open;4gates stay.
- AG05 local adapters14/14 verified (§§38.7.2–3): independent full-data reset consent,
  scope/receipt,failure restart fence;replay revoke/expiry/scope2OS(§38.7.4);EW21 kept.
  Typed cache reuses qualified types; EW12/13, team reset and full acceptance open.
- AG09 local tabs/fields/upload/network/console/HAR/client/cancel (§38.19.3) verified; Firefox
  Playwright and complete tracing remain. AG10 remote MCP needs PKCE/scoped device
  sessions and revoke/offline/reconnect proof, not merely local config switches.
- AG11 verified: service two OS + selected actual model/native task (§§38.21–22.2).
  AG12 verified:Win/Linux model/script/version/recovery+themes900/1280 PASS (§38.23.2).
  EW24 editor zoom24/24 and selection4/4 both OS PASS (EW§44.22.1).
- AG13 Windows baseline/config/reset/native/157→158/rollback verified (§38.24.1);
  list/recovery pass (§38.24.3),Linux158/159 baseline+native UI/queue PASS;two-host open.
  AG15 local fill bothOS/cores verified (§38.25.2); team service/migration verified
  (§38.25.6; 79 PG tests, strict Clippy); native team fill remains open. Gecko
  media/Agent/config/native UI bothOS verified (§38.25.3–5); Chromium journey open.
- EW23–26/AG17: integrated regressions/native matrix, dead-path/help/license cleanup,
  authorized package/install/rollback remain. Group/website/Cookie regressions
  (§§42–44.17), EW25 docs/build and platform/runner/bridge evidence (§§44.12–17)
  retained; stale comments/diagnostics removed. Agent strict0both
  (Linux781/2 ignored, Win770/2); Desktop84/83; Server70/70 real-PG no skips
  (§38.28/§44.21); final two-client Win/Linux checks pass. Three serde_json findings
  fixed at1.0.157; curve/rsa audit observations remain.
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
- Host blocked historical memory/Gecko/GTK roots in [DECISIONS.md](DECISIONS.md),
  plus dist-win/gecko-linux-{ui,build.sh,cache-prepare.py}:10files/9869847B;
  new health-work scratch in checkpoint:3files/539536B,delete blocked before execution.
  Native deletion rejected before execution;host/operator releases original delete.
  No alternate tool/move retry;preserve evidence/cache/data/rollback and unknown roots.
  Clean Git does not assert all disk bytes reclaimed.
