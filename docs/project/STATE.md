# Project state
<!-- resume:start -->
Fury/main->origin/custom/main;HEAD3e2abbe;AG08 verified §38.11.4;commit/push pending.
EW26=12verified/10partial/4pending;PM14=11verified/3partial;AG17=3verified/1partial/13pending.
AG05ready11/14;AG06/07/08 verified;original EW/Firefox dependencies retained.
AG08 interval1-1440min/1-100fixedslots;on_open1-100events;original Sessions/claim/executor.
Only explicit localChromium opening triggers;borrowed random generation,no PID reuse/no CDP leak.
Win/Linux JS/Python2slots/open/cancel/timeout/actual crash/generation/revoke PASS.
Native Win/GTK create/results/pause/resume/cancel/readback;dark/light900/1280/keyboard PASS.
Actual full backup restores interval/on_open fixed invocations/sessions,all paused PASS bothOS.
886Rustpass/2oldignored;farm36 eachOS/trigger8;state14/workflow10/TS/noUnused/Vite PASS.
Legacy tasks/two-hop/no-takeover/recovery/RPA/debug/backup PASS;test roots/processes reclaimed.
Final AgentWin eaa100c0/Linuxe61ee180;frontendD90FcKky/eI34lSx7;script-triggers-artifacts.json.
Source+isolated deliverables only;no real installation/userdata/OSproxy/external changes.
Next:owned Fork sync;AG09 original19 MCP regression/local tools;Firefox branch keeps AG04.
Historical host-rejected assets/bytecode remain;no alternate/retry;operator releases deletes.
<!-- resume:end -->
## Goal and acceptance
- Continue the accepted product-maturity, environment-workspace and AliasMode gaps,
  with actual user-flow evidence, cleanup and owned-Fork sync; no weakened totals.
- Original EW total26: verified EW01–04/EW09–10/EW15–20 (12); partial EW05–08/
  EW11/EW12/EW13/EW14/EW21/EW22 (10); pending EW23–26 (4).
  Contract: [ENVIRONMENT_WORKSPACE.md](ENVIRONMENT_WORKSPACE.md), latest evidence §§38.1/39.1; AG05 contract PRODUCT_MATURITY §38.8.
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
  EW22 partial: local ready-domain HTTP groups/focus/Cookie/activity/cleanup,
  Token-owner/current-scope/secret-free replay and grouped Windows/Linux UI verified.
  Full Firefox domain/HTTP-cache dependencies remain open. EW23/24: complete
  two-core regression and native platform matrix pending; EW25/26: full final
  cleanup/help/installation/rollback pending. Slice commits do not close parents.
- AG original17: verified AG06/AG07/AG08 (3), partial AG05 (1), pending AG01–04/AG09–17 (13). [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md)§38 defines
  AG01–17; AG05 ready11/14+connection/last-use/delete/create/update verified; §38.8;
  cookies/cache/identity remain with original EW dependencies. AG06/07/08 verified (§§38.9.1/38.10.3/38.11.4); recovery and recurring/open triggers complete; AG09 open.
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
- Original extended native team handoff/foreground observation resolved on source
  37a3a90: strict --handoff actual two-client bidirectional data/locks/rotation and
  same-WebView A/B/A/B/A account/org recovery PASS; no relaxed/removed assertions.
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
- External team-service migration/deployment separate; migration0023 only disposablePG.
- Historical host-rejected resources remain in place: inventories/owners/release in
  [DECISIONS.md](DECISIONS.md), including `%TEMP%/fury-activity-_8yocz3a`34637152B.
  Host/operator releases original native deletes; no alternate-tool retries.
  New owned compatibility-test root in resume is also host-rejected:1file/212992B;
  failed-test producer now closes SQLite before propagating panic; later roots clean.
  Last-use red root523056B in resume also host-rejected; native delete only; no retry.
  Owned obsolete desktop/dist/assets/index-BVkj6rlW.js2962018B also host-rejected;
  retain without alternate retry; operator releases original delete request.
  Superseded owned BolE7D0r.js2962196B retained under the same pending host release;
  no repeat equivalent native-delete attempts after the established policy rejection.
  New failed Gecko root `%TEMP%/fury-site-data-pnwaxd9a`:76files/7829643B,
  maxpath261;original native delete host-rejected,retain without alternate retry.
  Producer now uses short fury-prefix;later isolated roots reclaim normally.
  AG05 obsolete ukRQM9ae/CeiV13Pv JS5927648B native delete host-rejected;
  retained, no alternate/repeat attempts. New CMNzkKsv.js2966444B likewise
  host-rejected; owner host/operator releases original native deletion.
  AG06 obsolete5assets12020228B and2bytecode60522B also host-rejected;no retry.
  Active data/caches/rollback preserved.
