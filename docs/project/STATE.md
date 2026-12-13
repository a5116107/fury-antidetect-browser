# Project state
<!-- resume:start -->
Fury selected checkout on main; origin=owned Fork custom/main; upstream push disabled. Source baseline9330a6d; current AG09 evidence in PRODUCT_MATURITY.md §38.19.2.
PM14=11V/3P;EW26=12V/10P/4wait;AG17=4V/4P/9wait. Parent totals/acceptance unchanged.
AG09 native clients PASS Windows/Linux: four named groups, own Fury entry only, existing MCP servers retained. Same local32-tool permission set.
HAR native UI PASS Win Chromium158/Camoufox159 + Linux Chromium158: exact run/tab; fresh fields/consent each time; two grants consumed once/replayed by real MCP; unselected fields absent. Linux159 native UI still open.
Fixed missing-context HAR grant/console-HAR refresh guards; Node initial/stale/valid-context regressions PASS. Frontend177 modules PASS, entry index-CqgYpdr3; Win/Linux debug custom-protocol builds PASS.
Windows WebView fixture repaired with coherent isolated profile folders + HOMEDRIVE/HOMEPATH; real USERPROFILE/client configs never restored. Old no-listener observation resolved, not a product-wide WebView defect.
Native HAR fixture POST502 was existing loopback protection; reuse owned website/proxy route, no relay relaxation. Linux verifier waits for UI idle before independent IPC readback; no busy retries.
Win26 fixture tests PASS/11 platform skips; Linux26 PASS/6 platform skips. Native cleanup/X11 PASS. Previous Rust973 passed/2 existing ignored reused; no Rust production change.
AG14 XLSX Win/Linux verified; pending-Cookie application open. CSV privacy/identity Win/Linux verified. Next: migration import proxy identity; Linux159 native HAR; AG14 pending Cookies and other original ready gaps.
No installed app/user browser data/system proxy/team service changed. Reuse Win/WSL caches; no second worktree. Historical protected scratch remains per DECISIONS; no alternate deletion attempts.
<!-- resume:end -->
## Goal and acceptance
- Continue the accepted product-maturity, environment-workspace and AliasMode gaps,
  with actual user-flow evidence, cleanup and owned-Fork sync; no weakened totals.
- Original EW total26: verified EW01–04/EW09–10/EW15–20 (12); partial EW05–08/
  EW11/EW12/EW13/EW14/EW21/EW22 (10); pending EW23–26 (4).
  Contract/evidence: [ENVIRONMENT_WORKSPACE.md](ENVIRONMENT_WORKSPACE.md) §§38.1/39.1; AG05 [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) §38.8.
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
- EW12 partial: Linux158 patched core+source-owned helper+actual GTK signed
  preview/confirm/refetch/recheck verified, A delta1 and thirdparty/B/C/sibling/
  otherport delta0 (§37.5). Windows/Linux old cores readonly unsupported; original
  delta2 red retained. Windows new-core build+same strict/native matrix remain;
  no installed-core replacement. Developer owns remaining build/qualification.
  EW13 Camoufox single-origin HTTP-cache qualification/implementation still pending.
  EW22 partial: local ready-domain HTTP groups/focus/Cookie/activity/cleanup,
  Token-owner/current-scope/secret-free replay and grouped Windows/Linux UI verified.
  Full Firefox domain/HTTP-cache dependencies remain open. EW23/24: complete
  two-core regression and native platform matrix pending; EW25/26: full final
  cleanup/help/installation/rollback pending. Slice commits do not close parents.
- AG original17: verified AG06/AG07/AG08/AG16 (4); partial AG01/AG05/AG09/AG14 (4); pending AG02–04/AG10–13/AG15/AG17 (9). [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md)§38 defines
  AG01 startup boundary verified (§38.15), Firefox qualification open. AG05 ready12/14 plus connection, usage, delete/create/update and CookieURL verified; cache/identity references await approved behavior (§38.7.1).
  AG14 XLSX Win/Linux verified (§38.18.1), Cookie application open. Firefox provenance depends on EW/AG01. AG06/07/08/16 verified (§§38.9.1/38.10.3/38.11.4/38.13.1); AG09 local tabs/fields/upload/HTTP/console verified (§§38.12/38.16), native Chromium/Windows Gecko HAR and local clients verified; Linux Gecko UI, Firefox Playwright/tracing and remote connectors open.
- PV5/PV6 verified, installed and owned-Fork delivered: automatic proxy protocols,
  responsive import and measured-exit country grouping/selection. [Proxy contract](PROXY_EXPERIENCE.md).
- PM original14: verified PM01/02/04–11/13 (11); PM03/12/14 partial (3).
  [PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) retains original acceptance/evidence.
  PM01 is design/prototype, not future business code. PM02/04–11/13 locally verified/installed; PM03 gateway/API/pool/system-follow locally verified; PM12 Camoufox159 and AOSP/KVM/device-manager emulator flows verified/installed.
  PM14 manual backup/key recovery, SQLite/SQLx upgrade, startup contention, custom channel and Agent recovery locally verified/installed.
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
- External team-service migration/deployment separate; 0023–0028 verified only in disposablePG.
- Historical host-rejected scratch/assets/bytecode remain in place; exact paths,
  byte counts, ownership and release are retained in [DECISIONS.md](DECISIONS.md).
  Host/operator releases the original native deletes; no alternate-tool retries.
  This includes activity/Gecko/failed-fixture roots, earlier frontend assets and
  AG09 diagnostics (mcp-legacy-windows-red.log703B + mcp-typescript.log8100B).
  AG16 superseded B0f9lKDw/C32FVN35/CNUlz_KQ assets6142241B are in the same
  protected root and retained; CJXo8hjS retained; current BDvV3eiA/COL6YlfR are verification outputs; D8aY267h is prior evidence.
  Active data, compatible caches and rollback artifacts remain protected.
