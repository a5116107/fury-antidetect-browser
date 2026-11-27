# Project state

<!-- resume:start -->
Task: CP — user reports slow proxy checks, 429 errors and poor location results.
Source: main 96a3835; only inherited untracked WidevineCdm/ (cleanup blocked).
Plan: [PROXY_IMPORT.md](PROXY_IMPORT.md); FP plan [PROXY_CHAIN.md](PROXY_CHAIN.md).
CP1 baseline: auto/ipapi 1782 ms -> 429; SOCKS5/ipify 2865 ms -> IP/no city.
Causes: custom URL disabled MMDB; repeated sniffs and diagnostic redials.
CP2 verified: original-request errors; 60s per-front/gateway protocol hints,
no IP/auth cache. Ten-row fixture opens 10 tunnels (old 30); auth failure one.
CP3 verified: quick IP + bundled DB-IP geo for custom/default channels;
short statuses, separate proxy_ok/checker_status. Geo aliases/429 reason fixed.
Live debug checks of active rows 1/2 succeeded in 2239/2011 ms, SOCKS5, SG,
Ulu Bedok, Asia/Singapore, source local; second reused the protocol hint.
CP4 local delivered: NSIS/install exit 0, installed identity verified, native
success/compact-429/checker-switch/save/readback and narrow/focus checks pass.
Agent 304 pass/2 ignored; 11 focused GeoIP and cache/queue regressions pass.
Installed agent SHA256 961a7286…c8f3c95f; no changes to v2rayN or stored records.
Installed data: 0 profiles, 1 proxy; front HTTP 127.0.0.1:10808; v2rayN unchanged.
Draft incident: the volatile 10-row draft was lost after fixture failure and
IntPtr.Zero startup-wait bug. Helper fixed; saved 1 proxy preserved. User informed
and asked to repaste into ready quick-mode window; 10-row live timing pending.
Delivery: owned code/tests/docs included in the local commit with this checkpoint.
Next: await operator's repaste for full live batch; no automatic import/rotation.
Official origin is never a push target. No new worktree/dependencies planned.
Pending: inherited host-rejected cleanup below; team live acceptance.
<!-- resume:end -->

## Acceptance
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
- Installed post-save restart was not executed: host rejected that command before
  process creation. Installation did close the original release and start the
  modified runtime; saved-setting restart recovery was proved with an isolated
  agent. Owner: host execution controls; release: permitted restart observation.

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
