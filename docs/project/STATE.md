# Project state

<!-- resume:start -->
Task: BI — user requested automatic mixed-format proxy import, preview and checks.
Source: main ec99120; original worktree clean. Existing FP implementation retained.
Plan: [PROXY_IMPORT.md](PROXY_IMPORT.md); FP plan [PROXY_CHAIN.md](PROXY_CHAIN.md).
BI1 verified: mixed formats, CSV/escaped credentials/IPv6/rotation, limits and
redaction; final 16 parser tests pass (2 original red regressions now green).
BI2/BI3 verified on final installed agent + desktop in isolated local fixtures:
offline preview, HTTP/SOCKS5/mixed auto detection through front, selected import,
encryption/duplicates/session identity, 429 handling, no-direct fallback and
native paste/check/save/readback, accessible labels/focus/minimum width.
Evidence: tools/verify-proxy-import.py; dist-win/proxy-import-ui.png.
Full-suite baseline: agent 302 pass/2 ignored, shared 132 pass, desktop 43 pass;
final CSV hardening checked by focused parser tests and installed runtime/UI.
Latest TypeScript/Vite + NSIS build pass; Node queue/form checks 5 pass.
BI4 delivered locally: installer exit 0, binary identity verified. Installed
agent SHA256 51c6382f…ff9befa. Real-data fingerprint unchanged: 0 profiles, 1 proxy.
Saved front HTTP 127.0.0.1:10808 unchanged; v2rayN unchanged. Fury running with
empty automatic-import dialog open. Rollback: dist-win/rollback-front-proxy.
Delivery: source/docs/tests included in the local commit with this checkpoint;
official origin is never a push target. No extra worktree or new dependencies.
Next: operator imports/checks real provider records; no screenshot secrets used.
Pending: host-rejected scratch cleanup below; team/provider live acceptance.
<!-- resume:end -->

## Acceptance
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
