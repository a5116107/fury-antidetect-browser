# Project state
<!-- resume:start -->
Fury/main -> origin/custom/main; EW13 first-party storage slice verified; contract§38.1.
EW26=12verified/9partial(EW05,06,07,08,11,12,13,14,21)/5pending;PM14=11verified/3partial;AG17pending.
Actual159 Windows+Linux signed LocalStorage/IndexedDB clear; exact origin/default container.
B/C/other-port/other-container/third-party values and original pages retained; reopen PASS.
File/DataView/native binary stable reader shared with Chromium; same-size changes invalidate plan.
Empty/busy/large/cancel/navigation guards;Windows1280/900 themes/keyboard+GTK native PASS.
Fixed actual Linux lost deletion: accepted browser.close must not be followed by SIGHUP.
Final WinAgent/sidecar8bfd87de5452;Desktopa44e6b794a16;Servera5c6197bd708.
LinuxAgent/sidecar8d41837ab60a;Desktop4bf3f7c26dbe;frontendDbNb6g9W/OfN13rql.
FinalAgent528pass/2existingignored;unchanged Desktop62/Platform18/Server69/Shared153=830pass.
Final two-core Win lifecycle;Win/Linux Chromium native;real team PG/Tauri PASS.
Gecko team gate verified before data/browser creation;AG01/02 not enabled or completed.
5 old IPC fixtures now close SQLx/use existing TempDir/restore env/assert actual reclamation.
Focused IPC11pass twice+final Agent full;15 owned old roots+1 stale JS deleted8530071B.
Current scratch0;protected historical roots/caches/rollback retained;only cfg(test) changed after builds.
Firefox CacheStorage non-creating read and auto-increment metadata remain guarded.
EW12 strict cache still fails third-party isolation(delta2 vs1);original scope retained.
Next EW13 cache/partition qualification and EW22 ready domain/API adapters;full Firefox Cookie
provenance and EW21 deterministic restore remain open;totals never waived.
No user install/OSproxy/userdata changes;verified source follows standing owned-Fork sync.
<!-- resume:end -->
## Goal and acceptance
- Continue the accepted product-maturity, environment-workspace and AliasMode gaps,
  with actual user-flow evidence, cleanup and owned-Fork sync; no weakened totals.
- Original EW total26: verified EW01–04/EW09–10/EW15–20 (12); partial EW05–08/
  EW11/EW12/EW13/EW14/EW21 (9); pending EW22–26 (5).
  Contract: [ENVIRONMENT_WORKSPACE.md](ENVIRONMENT_WORKSPACE.md), latest evidence §§37.1/38.1.
- EW05/06/07: Chromium CRUD/import/export native Windows/Linux verified; full
  Firefox partition provenance/CRUD/import/export remain open. EW08: supported
  Chromium management/transfer/activity/cleanup journey verified, Gecko incomplete.
- EW11: exact Cookie/LocalStorage/IndexedDB/CacheStorage plan/apply/content
  revision/readback verified on actual Chromium158 Windows/Linux; limits, busy,
  cancellation, same-size mutations and third-party partitions verified.
  Optional history/Service Worker not implemented; no whole-environment fallback.
- EW14: preview/consent/stale/recheck/partial/permission flows verified for four
  Chromium types and two local Firefox types, native Windows/Linux; actual
  Chromium team flows verified; no false all-data success for unsupported types.
- EW13 partial: actual159 local LocalStorage/IndexedDB signed clear/reopen and
  partition/container retention verified on Windows/Linux; CacheStorage read-only
  identity, key-generator metadata, Cookie provenance and HTTP-cache remain open.
  Gecko team launch remains gated under AG01/02; no broader authority granted.
- EW21: Chromium replacement/restore and clean dual-core new copy verified (§31).
  Firefox deterministic replacement/restore remains open as explicitly accepted.
- EW12 partial: real Windows/Linux158 origin-filtered cache removal preserves
  B/C/sibling/other-port, but deletes third-party partition too (actual delta2 vs
  required1). No helper shipped; user scope choice requested, original isolation
  retained meanwhile. Strict kernel filter/integration owned by maintainers.
  EW13 Camoufox single-origin HTTP-cache qualification/implementation still pending.
  EW22: public HTTP/domain adapters and scope contracts pending; EW23/24: complete
  two-core regression and native platform matrix pending; EW25/26: full final
  cleanup/help/installation/rollback pending. Slice commits do not close parents.
- AG original17: pending17. [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md)§38 defines
  AG01–17; AG05 fourteen-operation contract/dependencies fixed, not implemented.
- PV5/PV6 verified, installed and owned-Fork delivered: automatic proxy protocols,
  responsive import and measured-exit country grouping/selection. [Proxy contract](PROXY_EXPERIENCE.md).
- PM original14: verified PM01/02/04–11/13 (11); PM03/12/14 partial (3).
  [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) retains original acceptance/evidence.
  PM01 is design/prototype, not future business code; PM02 network/settings,
  PM04 health, PM05 workspace, PM06 API, PM07 scheduler, PM08 workflows,
  PM09 real two-core sync, PM10 core pin/recovery, PM11 Linux and PM13 team/OIDC
  verified/installed. PM03 gateway/API/pool/fixed-system-follow locally verified;
  PM12 Camoufox159 and AOSP/KVM/phone-manager emulator flows verified/installed.
  PM14 manual backups, independent key recovery, SQLite/SQLx upgrade, startup
  contention, custom channel and Agent recovery locally verified/installed.
  User chose manual backups only; no automatic schedule.
## External observations and release conditions
- PM03 real providers: operator supplies actual allowlist/quota/response and final
  two-hop egress through manual UI extraction/check; endpoint templates are not proof.
  CP1–3 verified; CP4 actual10-row timing needs operator repaste. Default checker429
  versus alternate200 stays a lookup-limit verdict, not general proxy failure.
- PM12 physical phone: device holder supplies a handset and exercises installed APK
  TLS/pair/revoke/offline/start/stop/tasks; emulator evidence does not close handheld acceptance.
- PM14 signing: operator supplies owned feed/certificate identity and actual signed
  target-platform update. Physical restore/RTO requires a second actual machine,
  OS-bound data and accepted dataset/window. WSLg actual keyboard/passphrase input
  still needs operator observation; private X11 is distinct, not a replacement.
- Extended native team handoff foreground: host/operator grants actual foreground
  to the owned fixture window before the remaining OS-activation substep. Original
  strict checks retained; failed AttachThreadInput experiment removed (§35.2).
- External team-service migration/deployment separate; migration0023 only disposablePG.
- Historical host-rejected resources remain in place: inventories/owners/release in
  [DECISIONS.md](DECISIONS.md), including `%TEMP%/fury-activity-_8yocz3a`34637152B.
  Host/operator releases original native deletes; no alternate-tool retries.
  New failed Gecko root `%TEMP%/fury-site-data-pnwaxd9a`:76files/7829643B,
  maxpath261;original native delete host-rejected,retain without alternate retry.
  Producer now uses short fsd-prefix;later isolated roots reclaim normally.
  Active data, compatible caches, rollback packages and minimal evidence preserved.
