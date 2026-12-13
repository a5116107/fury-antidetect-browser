# Project state
<!-- resume:start -->
Fury repo=`fury-antidetect-browser`; main HEAD `df9acb5` matches origin/custom/main; selected checkout; no edits before current status update.
PM14=11V/3P;EW26=12V/10P/4wait;AG17=4V/4P/9wait.
AG14 XLSX Win/Linux native chooser/empty/error/reselect/create/group/restart PASS; 4MiB+1 TXT retained; Cookie application open.
AG09 Chromium157/Camoufox159 HAR capture PASS; native UI partial. WebView2 child gets port 9336, but no listener; random port and port 0 probes also failed (no DevToolsActivePort); §38.19.2.
CSV privacy/import Win+Linux PASS; proxy/login/header previews stay masked.
XLSX uses local Rust parser/calamine0.40 MIT; bounded ZIP/XML, formula-free, no upload or path grant.
Limits4MiB/32MiB/256ZIP/20sheets/10krows/64cols/100kcells; strict coordinates/duplicate checks; prior input retained.
Windows Tauri CLI embeds index-DbLbEESM; Linux Tauri/custom-protocol embeds same entry. GTK chooser/restart scratch0.
Build script watches TAURI_CONFIG; direct Cargo builds require tauri/custom-protocol, not devUrl.
Dependency audit5 records: existing curve/rsa;3 serde_json advisories fixed by1.0.157.
No installed app, user data, proxy or team service changed. Reuse Win/WSL caches and159 archives; local core.autocrlf=true keeps both Git views clean.
AG09 console/HAR grants are default-off, exact-tab/run and one-time; MCP cannot grant or expand. HAR fields/size caps tested; native Windows roundtrip remains unverified after two port modes.
Next: continue independent ready tasks; keep native HAR/client UI partial until an isolated Windows WebView2 listener and UI roundtrip are observed. Console shipped at `10d1250`; external waits remain.
AG01/EW12/AG05 and original PM external waits retained; counts never waived.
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
  AG01 startup navigation boundary verified (§38.15); Firefox qualification remains. AG05 ready12/14+connection/last-use/delete/create/update/CookieURL verified; §38.8;
  cache/identity reference side effects conflict with Fury rules; user choice asked (§38.7.1).
  AG14 XLSX native Win/Linux verified (§38.18.1); waiting-cookie application remains open. Full Firefox provenance retains EW dependencies; independent AG01/EW13 remain ready. AG06/07/08/16 verified (§§38.9.1/38.10.3/38.11.4/38.13.1); AG09 §§38.12.1–4/38.16.1–4 local+tabs+fields+upload+HTTP/console verified; Windows and Linux Chromium158 composites close normally; Firefox Playwright/full tracing/connector scopes remain open.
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
- External team-service migration/deployment separate; 0023–0028 verified only in disposablePG.
- Historical host-rejected scratch/assets/bytecode remain in place; exact paths,
  byte counts, ownership and release are retained in [DECISIONS.md](DECISIONS.md).
  Host/operator releases the original native deletes; no alternate-tool retries.
  This includes activity/Gecko/failed-fixture roots, earlier frontend assets and
  AG09 diagnostics (mcp-legacy-windows-red.log703B + mcp-typescript.log8100B).
  AG16 superseded B0f9lKDw/C32FVN35/CNUlz_KQ assets6142241B are in the same
  protected root and retained; CJXo8hjS retained; current BDvV3eiA/COL6YlfR are verification outputs; D8aY267h is prior evidence.
  Active data, compatible caches and rollback artifacts remain protected.
