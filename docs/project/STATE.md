# Project state

<!-- resume:start -->
Task: FP — global front proxy; user approved option 3 and local installation.
Source: upstream main 6dcf979, original worktree clean.
Goal: front HTTP/SOCKS5 → per-profile exit; browser/checks share route, fail closed.
Plan: [PROXY_CHAIN.md](PROXY_CHAIN.md).
FP1 verified: 8 focused tests pass; broader agent suite 301 pass, 2 ignored.
Latest release agent passed tools/verify-front-proxy.py with real Chromium.
FP2 verified: TypeScript/Vite build; installed native UI save, disable/enable,
independent IPC read, reopening, labels, focus and minimum width checks pass.
FP3 installed: NSIS exit 0; new shell/agent running from %LOCALAPPDATA%/Fury.
Saved front: enabled HTTP 127.0.0.1:10808, existing v2rayN; no v2rayN edits.
Data: existing %APPDATA%/Fury, zero profiles preserved; rollback in dist-win.
Delivery: task-owned source included with this checkpoint in a local Git commit;
official origin is not a push destination. No extra worktree was created.
Next: provider-specific two-hop verification once a real exit is imported.
IP checker: ipinfo HTTP 429; alternate checker succeeds via installed agent.
The UI verifier passed the expected checker-error path, not its success path.
External wait: real dynamic-proxy egress needs provider endpoint/credentials;
post-save installed restart command and old scratch cleanup were host-rejected.
Isolated-agent restart persistence passed. Do not retry host-rejected operations.
<!-- resume:end -->

## Acceptance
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
- `%TEMP%/fury-front-proxy-iybedsym`: failed verifier left about 65 KiB of test
  database/logs after a SQLite handle-lifetime bug. Script now closes that handle.
  Native cleanup was rejected by host policy; preserve the path, no tool/shell
  retry. Owner: this task; release: host-supported cleanup permission/status.
