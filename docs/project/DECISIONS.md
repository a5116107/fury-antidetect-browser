# Decisions

## 2026-12-08 — Standalone CLI follows its proxy exit

The standalone launch uses the existing IPC exit checker and the same configured
upstream as its browser relay. Timezone, country-derived language and coordinates
follow that exit when available; `--timezone`, `--country`, `--lang` and `--geo`
remain explicit overrides. A failed or incomplete lookup keeps launch usable;
missing timezone/country use warned UTC/en-US fallbacks, and missing coordinates
remain unset. A local HTTP proxy fixture verifies the request path without an
outside service.

## 2026-11-27 — Explicit front proxy

The user selected option 3: implement a global front proxy inside Fury. First
support an explicit HTTP/SOCKS5 endpoint, preserving per-profile exit proxies.
Automatic Windows system-proxy/PAC discovery is outside this iteration. Keep
v2rayN configuration unchanged. Credentials remain local and encrypted. Prevent
route edits while a profile is running and reject unsupported WireGuard chaining
instead of skipping the configured front hop. Reuse the existing worktree and
commit locally; origin is official upstream and is not a push destination.

## 2026-11-27 — Verification findings

The old installed agent answered `unknown method "network.front_proxy.get"`.
The implementation now uses the existing HTTP CONNECT and SOCKS5 handshakes to
carry the exit gateway's hostname through the first hop. No extra transport
dependency or second parser was introduced. Local runtime fixtures proved two
distinct exits (front-only versus chained), encrypted persistence across an
agent restart, protocol sniffing, detailed diagnosis, rotation, a real Chromium
page load, and refusal to change the route while a browser is open.

The broader Windows test run exposed POSIX-only test assumptions: forward-slash
path comparisons, `/usr/bin/true`, `sleep`, a POSIX version-probe error message,
and abbreviated IPv4 resolution. The tests now use native paths/processes and
assert the Windows early-resolution failure without allowing a connection.
After these harness corrections, the agent suite passed 301 tests, with the two
existing optional fixture tests still ignored. Proxy usernames and passwords
are both redacted from Debug output.

The runtime verifier originally kept a Python SQLite handle open after its
transaction context, which prevented its TempDirectory cleanup on Windows.
It now uses `contextlib.closing`; subsequent verifier runs exit and reclaim
their scratch successfully. The host rejected explicit cleanup of the original
failed run; its exact residual path remains in STATE.md, not retried elsewhere.

## 2026-11-27 — Installed Windows delivery and checker quota

The final `npm run app:build -- --bundles nsis` completed successfully with the
existing TypeScript/Vite and Cargo caches. The current-user installer returned
zero. The installed agent exactly matches the release SHA256; the installed
desktop differs from the target desktop only at the three-byte Tauri bundle
channel marker (`UNK` in the build tree, `NSS` in the installer). Executable code
and all other bytes match. The original binaries and SQLite backup are retained
in `dist-win/rollback-0.7.2`; the original installer also remains in `dist-win`.

The installed app's native Windows accessibility controls verified invalid-port
rejection, saving, independent IPC reads, disable/re-enable, reopening settings,
accessible labels/focus, and minimum width. Its saved front hop is the existing
HTTP listener at 127.0.0.1:10808. Official update checks were disabled through the
ordinary UI so an upstream installer is not offered over the custom feature.
Windows automatic system-proxy/PAC discovery and v2rayN routing remain unchanged.

The default ipinfo checker returned HTTP 429 with `Rate limit hit`. An independent
alternate checker returned HTTP 200 through the same listener, and an installed
agent `proxies.check` with that explicit checker also succeeded using the saved
front hop. The UI regression explicitly tested the checker-error branch; it did
not relabel the failed default check as a successful connection test. Defaults
were preserved. Real dynamic-provider source-IP acceptance is still external.

The host rejected the remote-debug launch before execution, so the UI verifier
was replaced in place with native Windows accessibility; no debug listener was
opened. A separate installed post-save restart command was also rejected before
execution and was not retried through another tool. The isolated real-agent
runtime regression already proved encrypted settings surviving a restart.

## 2026-11-27 — Front-client routing boundary

The global first hop guarantees use of the configured v2rayN listener, not a
particular v2rayN outbound. Its existing rules still route the exit gateway's
hostname/IP. A provider that requires an overseas source must have its gateway
carried by an overseas outbound rather than DIRECT. No rule was changed or
claimed verified without the actual provider endpoint.

## 2026-11-27 — Automatic mixed-format import

The operator supplied screenshots of a supplier-style bulk importer and an
existing proxy saved as HTTP despite a SOCKS5 example, then explicitly requested
automatic recognition/parsing. The existing ProxyPaste and Proxies components
were replaced in place, with one shared Rust format parser used by form pastes,
preview, local/team import and relay URI decoding. Explicit protocols outrank
the batch setting; automatic probes travel through the global front, prefer
SOCKS5 on mixed ports and leave unresolved rows visible rather than guessing HTTP.

The pure preview is offline and omits usernames/passwords/rotation links. Import
skips credential-aware local duplicates while retaining distinct session users;
the existing encrypted vault and team sealing/permission paths remain in use.
Health checks do not save or rotate. Both tables share a bounded three-worker
queue; cancellation stops new work and drains in-flight checks. The visible IP
checker selection is explicit; HTTP 429 is distinguished from proxy failure.

Two parser regression tests failed on the old code (invalid host accepted and
URI password left encoded) and passed after the shared replacement. Current
checks: 16 parser tests, 302 agent tests (2 existing ignored), 10 focused GeoIP
checks, five Node queue/form regression groups, TypeScript/Vite and native
desktop cargo check. Local runtime fixtures proved HTTP/SOCKS5/mixed auto
detection through a front, selected import, encryption, duplicates/session
identity, no writes during preview/check and no direct fallback.

The final installed Windows binaries passed ordinary native controls from
paste through parsing, checks, selected save and independent IPC readback, plus
accessible labels/focus and the 900-CSS-pixel minimum width. The UI verifier was
corrected to read WebView2 DataItem names and wait for focus; neither initial
verifier failure was an app failure. The current-user installer returned zero.
The final installed agent matches SHA256 51c6382f050d29d71a28496e59ebee28a212fede55edcf54cf19ab1e5ff9befa;
the shell matches except for the known Tauri installer-channel marker. Real
data fingerprints match before/after (0 profiles, 1 existing proxy), including
all proxy fields and enabled front setting; no screenshot credentials were
imported or tested. Previous custom binaries and database are preserved under
`dist-win/rollback-front-proxy`.

The first batch fixture set FURY_CORE to '.', causing normal agent startup to
stage Widevine into the repository. The producing verifier now uses an isolated
missing-core path and cleans its TempDirectory after success/failure. Native
cleanup of the original 22,972,850-byte copy was host-rejected and not retried;
its path remains explicit in STATE.md, untracked and excluded from commits.

The optional full desktop test exposed one untouched CRLF-only harness failure:
`the_skill_is_the_one_the_server_sends` compared the embedded Markdown prefix
against LF bytes. Git HEAD checks proved both the source and Markdown content
unchanged. Only that assertion now compares the first two logical lines; no
assistant integration/runtime behavior was changed. The full desktop suite is
rerun after this test-only correction passed 43 tests with zero failures. A final
parser hardening also recognizes quoted CSV password characters (@, colon and
URI-like strings) before interpreting credential bytes as an address; all 16
parser tests pass with these cases added, without weakening existing assertions.

## 2026-11-27 — Proxy check latency and location correction

The user's next screenshots showed repeated HTTP 429 responses, a boolean
`true` instead of a reason, and inconsistent HTTP/SOCKS guesses within one
gateway. Read-only measurements of the active first row: auto/ipapi took 1782 ms
and returned noIp/429; explicit SOCKS5/ipify took 2865 ms and returned an IP but no
city/zone. The installed 127 MB DB-IP file was present; an explicit HTTP checker
disabled it in the old resolver. The old ten-row local fixture opened 30 front
tunnels because each check repeated unauthenticated protocol sniffing.

Checks now share one actual-request path: SOCKS5-first authenticated automatic
selection with a 60-second bounded single-flight hint per gateway and front
configuration; never an exit-IP or credential cache. The relay records the
original request's status, replacing diagnostic redials and serial alternate
checks. Explicit protocols do not change; front/auth/checker failures never
trigger direct fallback or a hidden checker switch. Network budget is six
seconds per attempt and fifteen total per row. Errors/bodies stay bounded and
credentials redacted. The removed `check_failure` / `speaks_instead` paths and
stale call-site references were checked absent.

The visible quick option uses ipify for the IP and local DB-IP City Lite for
country/region/city/timezone. Explicit remote checker selections also get the
installed database when available; explicit MMDB-path failures retain their
required-file semantics. No commercial IP2Location branding or invented fields
are used. Two real active rows passed in 2239/2011 ms, both SOCKS5, SG, Ulu Bedok,
Asia/Singapore, source local; the second reused only the protocol hint. These
two timings are not a ten-row throughput measurement and cannot establish a
speed advantage over a different vendor's service. The original 429 was an
endpoint quota error, not a slower successful response.

Evidence: full agent suite 304 pass, two existing ignored; focused GeoIP suite
11 pass; route/TTL/single-flight cache regression; five Node queue/form groups;
TypeScript/Vite, native cargo check and Windows NSIS build. Final installed
fixtures pass with ten distinct-session rows opening ten tunnels, rejected auth
opening one tunnel, a connected hanging checker returning in 6.01 s, no direct
fallback, and native success/compact localized HTTP 429/checker-switch/import/
readback/accessibility/minimum-width checks. The installed agent matches SHA256
961a7286c04362cdf7eee3b258d397b32bb90a13a6fd3f0f9e56a0a8c8f3c95f;
desktop differs only at the established Tauri installer-channel marker. The
pre/post stored-data fingerprint matches (0 profiles, 1 proxy and enabled front).
Previous custom binaries and a SQLite backup are in `dist-win/rollback-proxy-import`.

The upgrade workflow failed to restore the unsaved ten-row draft. The native
checker-switch test first dereferenced a transient missing button; its polling
now tolerates the reparse render. Then the restoration helper treated
IntPtr.Zero as a boolean (a truthy value-type object), skipped the window-startup
wait and called FromHandle(0). The command process exited and its volatile draft
was lost. The helper now compares IntPtr.Zero explicitly and successfully opens
the newly started window. This does not recover that draft: the user was told
plainly and asked to repaste into the ready quick-mode importer, without sending
credentials to chat. Stored data is preserved. Full original ten-row live timing
remains pending; no credential-bearing draft was written to a file or log.

## 2026-11-27 — PX: proxy workflows are a product, not a diagnostics console

The user explicitly requires productized proxy interactions. Reuse the existing
inventory, forms, profile picker and routing implementation. The commercial
workflow references, journey map and acceptance are in `PROXY_EXPERIENCE.md`.
The user-facing path is import → understand the check → bind a saved proxy →
maintain it. Prefer one context-sensitive batch action, clear empty/error states,
plain verdicts and actionable recovery. Put implementation detail behind details;
do not introduce a paid tier, provider purchase flow or a second proxy manager.

Persist unfinished imports only in the existing local encrypted vault, scoped to
the local/team identity; serialize writes and explicit clearing. Window close
waits for the latest draft. A failed vault operation preserves visible work and
does not downgrade to plaintext. Latest saved observations are whitelisted,
route-bound, aged and invalidated on edits/rotation. Tests do not change or rotate
real providers. Existing proxy sharing remains supported with usage warnings.

Guard route mutations on the same lease as checks/launch. Assigned proxies must
be reassigned before deletion; running profiles block route edits and rebinding.
The empty-ID bulk-unbind request is an established contract: normalize it just
like storage, while rejecting a deleted nonempty ID. A minimal IPC reproduction
failed before the correction and passed afterward. Guard failures carry the
existing translation-code envelope, not raw English-only recovery instructions.

Native click QA found both a confirmation-layer collision and a save-before-
refresh race. Raise the shared confirmation above its invoking modal, retain
focus/Escape behavior, and finish profile refresh before closing the saved
dialog. The regression immediately reopens the saved profile and reads its
binding, then verifies the corresponding proxy is protected from deletion.
Harness selectors distinguish navigation from a same-named table header; no
forced clicks or synthetic DOM updates stand in for the user's actions.

Final evidence: agent 307 passed / 2 existing ignored, desktop 43 passed, shared
parser 16 passed (unchanged matching evidence), TypeScript/Vite and Windows NSIS
build. Final native import/check/quota/filter/bind/reopen/confirm/focus/close/
restart checks pass with zero observed page/console errors or failed requests.
Actual Chromium loads a local page through both hops and rejects mutations while
running. The Python named-pipe fixture now matches the native bounded busy-open
retry and never replays a request after writing it.

NSIS exited 0; actual installed controls, normal close/restart and independent
IPC/SQLite readback pass. The 1 profile, 21 proxies, front settings and drafts
match the pre-install digest. Installed agent matches release SHA256
`ff4735f817c72e17828694bb4199591d8634218864c60d1bd1a289f54faa0074`;
desktop differs only at the established three-byte installer-channel marker.
Rollback binaries and both the earlier and latest pre-install database backups
remain under `dist-win/rollback-proxy-experience/`. No schema migration or upstream
push. Team E2E, the original ten-row provider timing and inherited host-rejected
cleanup remain explicitly open; local fixture timing is not a vendor benchmark.

## 2026-11-27 — PV: redesign the proxy UI in place

The user's screenshot rejects the previous visual result, not its routing or
saved-data behavior. Use ui-studio/frontend-design; retrieve the MIT shadcn
dashboard-01 reference through AIGC Radar and preserve its notice in NOTICE.
Adapt the tabbed inventory, integrated toolbar, bordered table and detail sheet
to existing React primitives. No new UI library, font download, chart or backend
implementation is added. Shared sidebar geometry stays stable across navigation.

Visual contract: single heading/import action, one-line front path, status
shortcuts, compact filters/contextual batch controls, 66px two-line rows with
separate exit/location/timing/assignment columns. Full result/source/timezone
details and secondary operations live in the accessible side drawer. Input and
preview share the split import dialog, with independently scrolling content and
a fixed footer. Narrow windows retain row actions and sticky headers. Light and
dark themes share semantic colors; delete is quiet until hover.

Actual QA corrected two UX gaps: the saved picker must show loading/error/retry,
not briefly imply an empty binding; Chinese name length must be validated against
the existing 200-byte backend rule, not only the input's UTF-16 maxlength. Tests
read loaded visible text and independently query the saved profile through the
agent. A long accepted multilingual name is saved/reopened and wraps in details.

Native test infrastructure uses current Win32 window geometry and refreshed UIA
roots after WebView transitions: cached UIA nodes returned an infinite rectangle
and missed a restore notice in failed packaged runs. Preserve those failures in
the existing log, add fixture-only failure capture, then rerun changed tests.
Do not weaken assertions or change product behavior to fit stale accessibility.

Final verification consumed the packaged release with Vite stopped: complete
import/check/quota/bind/readback/confirm/draft restart flow, dark/light, 1280x800
(432px table) and 900x560 (262px table), 66px rows, scroll/header/action access,
drawer focus/Escape and long-name validation. Page/console errors and failed
requests were zero. TypeScript/Vite, Node regression and NSIS build passed;
unchanged Rust/parser evidence is reused rather than claimed as freshly rerun.

Final NSIS install exited 0. Actual installed controls and ordinary restart pass;
all five SQLite tables and independent agent readback preserve 1 profile,
21 proxies, settings, checks and encrypted drafts. Candidate/installed hashes
are in dist-win/proxy-visual-candidate.json and proxy-visual-installed.json;
desktop differs only at its known three-byte installer marker, agent is exact.
Rollback uses dist-win/rollback-proxy-visual/. Current installed window is open
on the new proxy page. Local task commit only; previous team/provider acceptance
and host-rejected cleanup waits are unchanged. Vite and fixture processes exited.

## 2026-11-27 — Product maturity scope and first-stage authorization

The user requests productized/mature gap closure with visual and interaction quality, and explicitly selected plan-on-disk followed by first-stage code repairs. PRODUCT_MATURITY.md is the forward plan; the existing proxy delivery contracts remain preserved. PM02 is the current implementation scope: read Windows fixed system proxy into a draft (not continuous follow/PAC), replace the existing settings section in place, and distinguish a reachable but limited IP checker from a failed first hop. No OS proxy writes, user DB migration, provider probes, new UI framework, or official-upstream push. PM03-PM14 retain separate acceptance; delivering this vertical does not close the remaining product gaps.

### PM02 confirmed failures and repair boundaries

The isolated existing-agent regression reproduced HTTP 429 as an IPC error (`The front proxy did not return a valid exit IP`). The new path returns a structured lookup-limited result without response text, with a 6-second total deadline and 64KiB limit. The client's internal timeout could win the outer deadline and was classified as a generic connection failure; reqwest timeout now maps to the same timeout code. A second negative fixture proved relay-generated HTTP 502 after rejected front credentials was mistaken for a checker response: the existing relay observation now decides route failure before interpreting HTTP status, with no extra dial. Network UI dark primary text initially inherited 3.81:1 white/orange contrast; the existing light-theme solid accent is now shared through tokens for >=4.5:1 in this surface. No provider source-IP policy or full-team behavior was inferred from fixtures. The operator explicitly approved graceful closure of the one active environment and local installation after validation.

### PM02 busy-state timing regression

A repeated native run caught the settings Done action remaining enabled for one render after the child had entered its test state. The child formerly propagated busy through a passive effect; it now updates both the child and parent busy state in the originating event, keeping close/tab guards consistent. The test retains the immediate disabled assertion rather than hiding the window by increasing waits. The auxiliary native verifier also selects the installed PowerShell 7 host and uses UTF-8 output instead of relying on legacy console encoding.

## 2026-11-27 — PM03 format evidence and no inferred session expiry

User supplied two gateway credential formats and explicitly chose parameter recognition without expiry countdown. Credentials are not copied into fixtures/docs/logs, and providing formats is not treated as a request to consume provider traffic. One supplied line joins two records: report it rather than guessing the password boundary. The initial AIGC Radar reuse search returned unrelated projects; keep the established parser, inventory and encrypted store, without a new dependency/service. Reuse the already loaded shadcn-dashboard-01 reference. Implement gateway session management first, retaining API extraction/pool/follow-system and real-provider/team acceptance as open PM03 scope.

### PM03 native conflict recovery and focus

The real packaged WebView reproduced a session-recovery defect: after a stale
revision was rejected, refreshing removed the focused recovery button, leaving
focus on the document body; the drawer-local Escape listener no longer received
keyboard events. The existing handler now restores focus to Change session when
refresh succeeds. The native regression checks an actual IPC concurrent change,
localized conflict, latest-session readback, restored focus and Escape closure;
it does not mock a success reply. The native verifier also scopes the Proxy
navigation button to its navigation region to distinguish the profile sort head.

### PM03 single-entry form contract parity

Final contract review found the promised form consumer missing from the initial
session UI. The existing parse_proxy_line command now returns the same shared
metadata; the form explains debounced current inputs without moving any field or
probing the gateway. Metadata is bound to the complete current input and stale
responses never describe newer credentials. Ordinary or malformed credentials
clear the previous explanation. Native regression covers both formats, clearing,
discard confirmation and minimum-window form controls without provider traffic.

## 2026-11-27 — PM05 full-task authorization and metadata boundary

The user expands implementation to the remaining global plan and requests at
least one complete task, blocker repair, debt cleanup and a clean workspace.
Supplier API documentation is scoped to PM03.3; independent PM05 proceeds with
all original favorites/view/columns/bulk/recovery/performance acceptance intact.
Annotations use one shared partial CAS contract and change only status/tags/notes;
no full browser settings round-trip, migration or credentials. Agent serializes
metadata changes under the route edit lock and a SQLite immediate transaction;
the team endpoint checks organization/RBAC and locks the profile row, committing
metadata plus audit atomically. The old farming stage full-upsert path is removed.

Pure tests and native checks distinguish origin-qualified selection/favorites,
visible scope, corrupt/storage-write recovery, stale preview conflict, cancellation,
retry and guarded undo. A later edit makes undo fail explicitly without overwriting
that later value. Saved view preferences are per local operator/server/account;
legacy global profile sort is migrated only into the local preference scope.

Dead-path review removed unused LockHeld, serialize-only team_origin default,
project_profile_count and DEFAULT_PORT plus the superseded App matching function;
test-only helpers remain test-only. Platform-specific live paths stay preserved.
Native test initially confused ascending/descending saved sort across scale runs;
the verifier now explicitly chooses the asserted sort rather than guessing order.
Three new SQLite fixture directories exposed async pool handles surviving Drop;
new tests close their pool before temporary-directory teardown. The initial failed
run paths remain identified pending host-supported cleanup; tests do not hide them.

Renewed user cleanup authorization led to one checked native PowerShell deletion
attempt for the prior exact disposable targets. Host policy rejected execution
again. No alternative shell/tool retry, relocation or ignore entry is used to
manufacture cleanliness; real installed core and rollback data remain protected.

### PM05 broad-suite blocker: an unsynchronized process environment test

The broad agent suite failed double_launch_tests after its first launch was
cancelled: the next attempt unexpectedly returned "no core binary found" instead
of waiting on the fixture proxy. The core search test
`a_core_path_that_does_not_exist_does_not_block_the_search` changed and removed
FURY_CORE without the existing ENV mutex, concurrently with double_launch_tests
which correctly held it. The unsynchronized test now takes that same mutex;
the production core lookup and launch guards are unchanged. Full verification
is rerun because the tested input/causal condition changed, not to erase a failure.

### PM05 cleanup lifecycle follow-up

Closing the SQLite pool alone reduced some failed-run leftovers to a single DB
file but did not always win the Windows worker-handle release race. TempDir's
native destructor now retries only known sharing/access/directory-not-empty
errors within 275ms; unknown errors stay non-panicking. A real briefly held file
regression and repeated focused metadata tests pass without new directories;
then the full agent suite passes 317/2 ignored. No prior policy-rejected path was
retried by this helper: it owns only newly constructed test TempDir instances.

### PM03.3 — Explicit supplier extraction and cancellation ordering

User supplied two API templates. This resolves endpoint discovery, not actual
response/allowlist/expiry verification. Network calls are explicit, through the
saved front only, with exact host/path/port validation, no redirect, 512KiB/100
rows and an eight-second request budget. Config/text remain in the existing
local vault per operator/provider; the shared parser, preview and save path are
reused. Source IDs pin the imported endpoint; no background rotation is added.

The unavailable-front runtime regression initially returned src.httpError: the
local relay emits HTTP 502 for a failed hop. Loopback now exposes its existing
observation and extraction reports src.network from that original connection,
without another probe or fallback. A fast-stop-before-registration regression
failed src.network vs src.cancelled; bounded scoped cancellation markers now
fence a stop that overtakes the route lock. Both preserve the prior snapshot.

The native flow exposed check-queue Stop wording reused for extraction. Source
specific labels now describe stopping the actual fetch. API mode does not write
or re-encrypt the unrelated paste draft, and reopen reads encrypted previews
without supplier traffic. The legacy verification helper also shadowed its
expected IPC error code with GetLastError; it now checks the original code.

The final native pass also caught re-selecting the already restored supplier
clearing its local metadata; the selection is now idempotent. Native assertions
wait for the existing debounced parser, and final screenshots capture loaded
previews. Final installed open/close/restart, executable identity and unchanged
five-table/OS-proxy digests pass; no live provider request was used.


### PM09 — Synchronizer lifecycle, layout and explicit per-window text

One bounded queue per member owns each existing mirror action; old dispatch is not
kept. Start is explicitly consented, local-only, duplicate/size bounded; an
already-open profile without CDP is left running and refused. Member generation
protects reconnection from old pumps. CDP results count completion, not enqueue;
queue overflow is bounded and surfaced; pause/stop drains or invalidates pending
work and disconnects controllers without closing browser windows.

Per-window text is preflighted through the existing CDP editability boundary,
requires a paused group and unique CSS selector, masks fields, holds text in
window memory only, never submits, uses revision/epoch checks and an idempotent
5-minute receipt. Uncertain acknowledgments require human review, not auto replay.
Window layout uses logical monitor work area and a preview; result fields are
read back independently. Actual Chromium Browser.getWindowBounds includes the
extra windowState field. Its earlier strict four-field deserialization produced
a realistic failure; the final code compares only documented Bounds fields.

Source and user flow both verified through local Chrome, native Tauri and the
installed app. No user profile launched, sync group belongs only to the disposable
FURY_HOME. Final install preserved every prior table and OS proxy value.

The synchronizer's 90 obsolete legacy translations and old current/global banner
were replaced in-place. Current selected-page status remains the sole interface.

### PM06.1 — Bounded local HTTP API ingress

The opt-in loopback HTTP server previously spawned one handler per accepted
connection and had no deadline while reading request headers/body. A stalled
local client could retain a task indefinitely and concurrent connections had
no application-level cap. Red loopback tests observed no over-capacity response
within 500 ms and no slow-request response within 4 seconds.

The API now holds one of 32 permits through each handler's dispatch, returns a
structured 503 `busy` when full, and returns 408 `request_timeout` if headers/body
do not arrive within 3 seconds. The deadline ends before route dispatch so a
valid profile start is never cancelled by the read timeout. Routes, token format,
authorization, database schema and installed user data are unchanged. The API v1
contract is recorded in `PRODUCT_MATURITY.md` §19; scoped-token/CRUD/pagination/
idempotency implementation and installation acceptance remain open.

### PM03.4 — Pool-only exclusivity, profile-pinned runtime lease

The user confirmed pool auto-assignment is exclusive within the pool; the old
manual profile-to-proxy sharing behavior remains unchanged. A leased proxy stays
fixed to that profile for its running lifetime and releases on normal stop/exit.
Provider extraction remains an explicit user action. Endpoint/API-source/session
template are distinct; no session expiry or generated provider ID is inferred.
If a restart cannot prove the browser closed, retain the lease as
`recovery_required` instead of silently giving the endpoint to another profile.

### Cargo workspace metadata cleanup

Release checks warned that `[workspace.package].rust-version` and `repository`
were unused. A manifest search found no member inheriting either field, so only
those two root entries were removed; `cargo metadata --no-deps` and the agent
release check both pass. Separate dead-code warnings in launcher/Widevine/tunnel
remain outside this cleanup; they need target and caller review before removal.

## 2026-11-28 — PM03.4 installed acceptance and warning cleanup

Pool auto-assignment is exclusive within a pool while manual proxy sharing stays
unchanged. Release and installed-binary integration runs verified disjoint real
Chromium leases, exhaustion, stop release, restart recovery and native profile/
bulk/recovery UI. The NSIS update preserved the existing five business tables;
real provider traffic was not used. A targeted warning review found `Tunnel.peer`
had no caller and removed it; Dock/Widevine members remain for macOS and are now
marked platform-specific rather than deleted. The old HTTP test scratch roots
remain task-owned but their native removal was rejected before execution; no
alternate tool or move is used.

## 2026-11-28 — PM06.2 local API v1 delivery boundary

The local API keeps the opt-in loopback listener and legacy start/stop aliases,
but now exposes only the implemented v1 resources: status/personas, profile and
proxy CRUD, profile lifecycle, proxy import preview/commit, check/rotate and a
separate credential read endpoint. New tokens are hashed, scoped, expiring and
revocable; the legacy file token remains full-access until the user explicitly
rotates or revokes it. Lists use allowlisted keyset pagination (default 50,
maximum 200), writes use 24-hour token-bound idempotency keys, and PATCH/DELETE
use full-resource ETags with mandatory `If-Match`. HTTP errors are RFC 9457
Problem Details with a request id and stable code, never an IPC message,
provider response or secret. Ordinary resource reads recursively redact proxy
credentials; only `proxies:credentials:read` can use the explicit credential
endpoint. Final acceptance used the ordinary installed Settings → Local API UI:
enable loopback listener, create/copy a temporary read-only token, call status
and paged lists, verify secret redaction/scope/Origin/Problem Details, revoke and
observe immediate 401, disable the listener, then close/reopen and read back the
disabled 35000 default. Final NSIS exit was 0 and installed agent SHA256 matches
the release. The user database passed integrity_check; all five prior business
table hashes match. Task token/idempotency rows and its one temporary listener
setting were removed, restoring the database to its previous setting state.
Final pagination applies allowlisted filters, cursor comparison and
`LIMIT limit+1` inside SQLite; proxy annotations are batch-read for the returned
window. Existing desktop IPC list behavior remains unchanged.
Resource ETags use HMAC-SHA256 over the complete resource with an ephemeral
process-local random key. This prevents bare-hash password guessing while
preserving conflicts on secret-only changes. Restart rotates the epoch and
clients refresh their snapshot before writing. The redacted-projection attempt
was corrected before delivery because it lost secret-change conflicts.


## 2026-11-28 — Local API interaction and farm fixture lifecycle

Native UI testing caught full-width checkbox inputs in the API screen. The
regression now asserts control dimensions and adjacent labels; the fix scopes
checkbox dimensions to the existing API component. Settings protect unsaved
listener drafts and uncopied one-time tokens, refresh/revoke preserve drafts,
and the one-time token receives focus. No replacement API or token store was added.

The farm test helper previously returned a bare Farms after creating a UUID
TEMP directory. It now returns one fixture owning the schedule and the existing
TempDir; production scheduling is unchanged. Regression covers normal exit,
panic unwind, failed setup and repeated cleanup. Historical farm fixtures are
separate from the lifecycle fix: their guarded native removal was rejected
before execution, so they remain pending host-policy release without a tool
switch or move workaround.


## 2026-11-28 — PM03.5 follow only one fixed system entry

The user explicitly approved Windows fixed-entry following, not PAC evaluation.
PAC/multiple/partly unsupported/off/read failures stop new network operations;
active relays are never rebound and no implicit direct fallback is introduced.
The original persisted manual endpoint remains the explicit fallback choice, not
an automatically used route. Follow preference is opt-in and encrypted in the
existing setting; old configurations default to false. Manual credentials are
cleared, never transferred to a discovered endpoint. A profile launch or check
resolves one concrete snapshot, shared by transport, protocol cache and saved
observation. The inventory can still be read when following is paused.

A native regression exposed a draft-mode boundary: an invalid, now-disabled
manual port could be sent when selecting follow and prevent saving. Follow
submits the last saved manual endpoint as inactive fallback while resolving
only the system entry for traffic; it neither persists the abandoned invalid
draft nor treats the saved endpoint as an automatic recovery route. Normal
manual save/test continue to validate the draft exactly as before.


## 2026-11-28 — Native verifier cleanup waits for WebView flush

An installed API verification passed UI/backend/SQLite but failed scratch cleanup
on WebView's DIPS file with WinError 32. The common fixture's previous 15 x 200 ms
retry budget stopped before delayed consumers released their file handles. A
focused regression reproduced exhaustion at 15 attempts with release at attempt
19. The existing helper now bounds waiting at 50 attempts (under ten seconds);
persistent failures still raise rather than being counted as a pass. Three
regressions pass, including a real Windows exclusive database handle held for
four seconds, failed-body/repeated cleanup, and visible bounded exhaustion.
Installed API validation then passed twice including fixture reclamation. This
changes test teardown only; no app/schema/process-kill implementation was added.
The one failed-run directory remains separately protected because the native
cleanup command was rejected before execution. No alternate deletion was tried.


## 2026-11-28 — PM04 evidence boundaries and measured compatibility

The user approved existing IP-checker-only default health checks, with explicit
optional DNS/STUN/IPv6 endpoints and unknown rather than green when evidence is
absent. Collection uses a background tab of the actual running browser and its
existing relay; no current business page is read or navigated. Plain launches
keep CDP closed. Health-mode launch requires explicit UI acknowledgement and
uses the normal team lock/deny_cdp rule. Every team history/run access rechecks
the server's current View and Launch+ExportCookies permissions; actual isolated
PostgreSQL tests cover foreign/no-grant/limited/withdrawn/deleted access.

A report retains only allowlisted comparisons, parsed IPs/timezones/context
names and timestamps, not raw probes or provider bodies. Expected fields come
from the effective launch config, not a newer saved profile. Probe languages
are comma-joined while configs hold arrays; intentional desktop real-monitor
mode omits dimension pins. Differential tests found and fixed both false
mismatches, plus equivalent JSON 1 vs 1.0. Missing fields remain unknown.

Inspection and actual browser tests confirm that core patch 0071 may synthesize
WebRTC candidates. Candidate/exit consistency is explicitly not real STUN or
media connectivity evidence. A loopback STUN returns no public evidence and
stays unknown; an explicit local fixture hostname exercises the browser-exposed
candidate path without contacting a public STUN server. DNS evidence requires
this run's hostname nonce and matching request_id/resolvers; IPv6 needs an
explicit or observed expected-address baseline. No unconfigured service runs.

Settings carry an opaque revision with serialized compare-and-save; reports
retain that revision so settings changes invalidate their current-session label.
Jobs are exclusive per environment, bounded to three, cancellation-scoped by
run ID, and recover as interrupted rather than auto-replaying after restart.
New test Store pools must close before TempDir drops: Windows worker handles
outlive a bare Store drop. Explicit worker shutdown now prevents further test
scratch accumulation. The first 13 health test roots remain a separately
recorded native-removal policy rejection; no alternate deletion was used.

## 2026-11-28 — PM04 closeout regression boundaries

DNS host templates are validated by substituting two different nonces and
requiring different parsed hosts. A literal `fury-health-nonce` hostname and a
nonce only in the URL path both failed the added regression before this fix.
New-target CDP readiness now tolerates only the known transient context-destroyed
or missing-context errors within the existing eight-second bound. A protocol
fixture reproduced the prior terminal error; it also verifies other CDP errors
remain terminal and owned-tab cleanup runs. The actual probe is never replayed.

The native settings-save regression confirmed a report could retain its current
label until reopening. Saving now updates the accepted revision immediately;
the same component fences status responses begun before that save. The native
test changes settings through ordinary controls, checks the old report becomes
historical without reopening, then obtains a fresh current report.

Tauri restores its build executable's bundle-type marker after creating NSIS.
The installed desktop and build differed only at `__TAURI_BUNDLE_TYPE_VAR_`:
`UNK` versus `NSS`, exactly three bytes. Its packaged identity check permits only
that documented single marker substitution and requires all other bytes equal;
the installed sidecar must match SHA-256 exactly. No executable was patched by
the verifier. This avoids mistaking a packaging marker for an old installation.

Native team transport testing exercised real signup/key generation, source
extraction, sealed team import, profile binding/lock/launch, browser health and
encrypted cookie-bundle upload. The first subsequent actual-user readback found
the fixture login screen: Windows Known Folders ignore APPDATA/LOCALAPPDATA
environment overrides. Those overrides had never isolated Tauri settings or its
window-state plugin. The known fixture connection metadata was removed and local
mode restored, retaining the original machine ID and unrelated preferences.

An explicit FURY_HOME now selects `FURY_HOME/desktop` for both existing Settings
and the existing window-state plugin; ordinary installs retain their original
directory. The native fixture drops the ineffective APPDATA directories and
requires real settings/window-state hashes unchanged plus both isolated outputs
present. No second settings implementation/store or fixture-only mock was added.

Final installed health and team runs passed that isolation guard. All eleven
actual-user SQLite table digests and the system-proxy/core hashes match the
pre-install baseline; ordinary UI reads the original one profile and 21 proxies.
The native matrix also checks every health label is at least 12px and 4.5:1;
low-contrast small source labels and duplicate summary labels were replaced.
The obsolete 139-line standalone team PowerShell verifier was deleted after its
owner/foreign list/edit/delete/credential/proxy controls were migrated to the
existing disposable PostgreSQL verifier; actual existing-bundle and active-lock
foreign denial are paired with native owner success. Multi-member handoff and
independent-machine restore still retain their separate original acceptance.


## 2026-11-28 — PM07 task-center delivery and final acceptance

The existing farm scheduler is the only durable dispatcher. Claims precede effects;
run IDs fence late reports; a process-held OS file lease prevents a second daemon
from dispatching the same queue. Interrupted work is paused for human review, never
automatically replayed. Selected retries retain prior history and exclude successes.
Cancellation remains in progress until task-owned browser/relay cleanup completes.
The old WarmDialog, duplicate banners and unused native wrappers were removed.

Final unchanged-source regressions: agent 380 passed/2 existing ignored, desktop 46
passed. Real Chromium batch, occupied-window protection, cancellation, restart and
failed-only retry pass. Native ordinary-control flows, contrast, keyboard, two themes
and widths pass. Team task execution uses real keys/lock/browser/bundle transport;
no-grant, view-only and revoked visibility/control pass on disposable PostgreSQL.
Two verifier assumptions were corrected without relaxing the product: logout revokes
all owner sessions, so the independent owner client logs in anew; focus restoration
must name the editor control focused before opening the discard confirmation.

NSIS installed with exit 0. Installed desktop and build differ only in the expected
Tauri BUNDLE_TYPE_VAR_UNK/NSS marker; the sidecar is byte-identical. The rollback pair
and current installed application both read the original data. All eleven SQLite
tables match the pre-update database snapshot, integrity is ok, and farm/settings/
core and Windows proxy settings remain unchanged. No provider extraction was called.
New native/runtime fixtures are reclaimed; previously policy-rejected historical
scratch remains protected, not treated as reclaimed. PM07 closes; the original PM10,
PM08 and remaining platform/enterprise/recovery acceptances remain separate.


## 2026-11-28 — PM10.1 fail-preserving core installation

The old installer accepted any versioned Windows PE renamed chrome.exe. A real
System32/notepad.exe fixture reproduced `installed 10.0.26100.8737` and replaced
the working tree. The new regression failed before the repair. Candidate major
and essential Windows resources are now checked before replacement. This stays
the single existing installer, protected by an OS file lease. A failed second
rename restores the old path; success keeps one predecessor. An interrupted gap
is repaired before examining a candidate, including one later found invalid.

The existing TempDir owns explicitly created install/decoder scopes in production
and refuses pre-existing data. Bad xz/tar and real Windows lock failures exercise
cleanup/recovery; no parallel cleaner was added. Final cargo check and 388 agent
tests pass with two existing ignores. Real archive installs retained identical
predecessor hashes; wrong-major and matching-version/incomplete candidates kept
the installed tree/release. Both current and previous browsers ran two-hop health.
The task runtime and final installed native UI still pass. NSIS exit 0; all eleven
real user tables and farm/settings/core/OS proxy invariants match the baseline.

The verified genuine 157.0.8103.39 archive/tree is a reusable cache; it and the
installed 158.0.8127.89 ran simultaneously with matching CDP versions. This proves
resources only. Profile version pins, managed downloads, UA/Client-Hints version
matching and profile-data upgrade recovery remain PM10.2-.4, not silently closed.

## 2026-11-28 — PM10 recovery must restore data and engine as one outcome

The explicit keep action removes an old profile tree before clearing its journal.
A process exit between these operations leaves a committed journal with no backup.
The old restore path accepted that state, updated only the old engine pin and
reported success while retaining newer-version data. The failing regression is
preserved in `dist-win/cores-recovery-red.log` (1 failed: missing backup returned
success). Restore now requires an actual backup, or an existing original tree
with evidence of an already-started recovery. Missing source trees also preserve
any displaced tree instead of deleting its last remaining bytes. The regression
passes inside the final 396-agent suite, and the real IPC fixture rejects
`core.backupMissing` without changing the Cookie database or the current pin.
Explicit keep can finish the interrupted acceptance. The native editor displays
incomplete recovery as such and disables acceptance while restoration is pending.

Managed versions reuse the single installer/downloader and the existing rekey
browser lifecycle. A version change first launches only a copied profile with
networking blocked. Its exact pre-switch directory is the rollback, not an
archive produced after opening new Chromium. OS file leases protect active
versions; saved profiles, Trash and retained rollback pins all protect uninstall.
No user engine is automatically upgraded, and a missing team pin never falls
back to another installed version. Final installed acceptance stays in STATE.


## 2026-11-29 — PM11 native Linux foundations and evidence separation

Ubuntu24.04/WSLg is available locally. The first Cargo command used a new
registry and stalled; reuse of the existing Windows crates.io cache avoided a
second dependency tree. Missing platform crates were fetched only with their
existing Cargo.lock SHA-256, without changing package versions. Setting
CARGO_HOME alone selected /usr/bin/rustc1.75 despite Cargo1.92; the native stable
Rust1.92 bin directory must be explicit. APT independently used an obsolete
unreachable proxy; per-command Acquire::http/https::Proxy=DIRECT installed the
required GTK3/WebKit4.1/SecretService/build packages. Original APT and Windows
proxy configuration was not overwritten. Cache root is the single native
~/.cache/fury-cargo-target; no second source checkout was created.

Linux core_version previously always returned None; linux-version-red.log shows
that failing assertion. The existing Unix installer probe now has 2-second and
16KiB output bounds, owns its process group and shares its result with a
file-identity-bounded Linux cache. Repeated status reads do not spawn another
probe, and replaced binaries invalidate cached versions. Linux default selection
rejects missing evidence rather than inventing the build's 158 identity. Tests
with version fixtures, changed files, oversized output and a hung child pass;
these prove the mechanism, not a genuine Linux Chromium delivery.

The first Linux suite had 395pass/2fail/2ignored: two HTTP tests tried to save
credentials against the host keychain. Agent's unit-only store creation now uses
its existing open_for_tests/fixed Vault. Production construction is unchanged.
The repeated suite has397agent/22platform/142shared pass, with2existing ignores;
the added default-without-version regression separately passes. Windows'396-agent
suite and the actual installed named-pipe proxy-import regression still pass.

The shared verifier now adapts only its transport (Windows named pipes or private
Unix sockets); existing import/source assertions are reused. One assertion still
expected the old English word Reassign after PM03's stable delete error changed.
It now checks the original error code and independently reads both unchanged
proxy and profile binding; stale removed-proxy saves also preserve the unbound
profile. No product guard was removed. Native Linux runtime uses a private DBus,
real owned Secret Service PID and disposable XDG roots; settings seal/reopen,
actual chained imports/checks/source error/cancellation/restart and cleanup pass.
The native agent is a real x86_64 ELF; it is not a browser. Desktop GTK and native
Chromium graph/headless/install/rollback acceptances remain separate in STATE.


## 2026-11-29 — Native Linux manager smoke and fatal-consumer cleanup

The GTK shell checks and46native unit tests pass. A plain cargo build would load
the development URL; that owned build was stopped and replaced with the existing
tauri/custom-protocol feature so runtime evidence comes from embedded assets.
WSLg X11 is the actual graphical target. A separate Xvfb could not create its
shared socket listeners, so no shared display permissions were changed. AT-SPI
initial-document replacement required bounded fresh reads, not injected controls.
Root-only X11 lookup selected a hidden GTK leader instead of the reparented real
window: its Gdk capture caused BadMatch. Recursive PID/geometry matching now finds
the actual client, and capture is guarded by an X error trap. Settings/Done,
real screenshot and normal owned WM_DELETE_WINDOW exit0 pass twice.

One fatal verifier process left a native Agent behind; its exact private namespace
was observed and reclaimed. The outer fixture now handles even fatal consumers by
checking UID, both private HOME/XDG markers and the process start identity before
bounded TERM/KILL. A real Linux regression leaves an unrelated process alive and
makes the second cleanup a no-op. No Windows policy-rejected cleanup target was
retried. Success, earlier ordinary failure, fatal failure and repeated success
have separate evidence; new GUI/keyring/API scratch is reclaimed. Native manager
proof is not a genuine Linux Chromium, headless-browser or installer acceptance.


## 2026-11-29 — PM11 Chromium依赖必须与CIPD暂存同卷

真实官方158源码同步的CIPD安装报invalid cross-device link：gclient根的.cipd
与ext4源码目录设备不同。将本次产生的6650字节缓存保留移入唯一源码卷并建立
相对链接后设备号相同；新增早期检查的回归先失败后通过，6项构建脚本测试通过。
镜像是可复用依赖/构建缓存，不是额外Fury工作树；挂载与仅当前WSL可用的Windows
固定代理桥由同一任务进程拥有，finally卸载/关闭，不改系统代理、v2ray或防火墙。
同卷与脚本测试不是GN/内核交付证据，PM11原浏览器验收保持开放。


## 2026-11-29 — Retained host-rejected fixture cleanup inventory

The historical cleanup wait has not been deleted, relinked or moved. Exact paths,
byte counts, fixture ownership, native removal rejection and producer fixes were
transferred intact from STATE to the linked project decisions to keep STATE under
its limit. The original host/operator remains the release owner; no alternate
removal route is attempted. Removed Widevine source and all application rollback
core releases are distinct from these unresolved TEMP candidates.

## Owned cleanup wait (host/operator release: permitted native removal)
- The workspace former `WidevineCdm/` import (4 files/22,972,850 bytes) is removed
  after target validation inside the repository. Installed core and rollback were preserved.
- `%TEMP%/fury-front-proxy-{iybedsym,836xzdwp}`: 4 files/68,236 bytes.
- `%TEMP%/fury-profile-metadata-01a21d44-da8c-7b22-9f26-{1540b620dc1b,15568fcd345c,156ee9febf7d}`, `fury-profile-metadata-01a21d69-5c5e-74b2-9c24-d77925392b48`, `fury-profile-metadata-01a21d6d-fa63-74d3-9344-e8f699facba7`, `fury-profile-metadata-01a21d6d-fa76-75d2-b0fd-adf88cdeb527`: 12 files/756,448 bytes.
- `%TEMP%/fury-http-api-capacity-{01a21e55-9965-7350-bab2-99a0eb614feb,01a21e57-5e64-7c82-9db2-0eec4cd93e4e,01a21e58-e609-7913-937c-f8ca1361bf9e,01a21e59-3c00-7102-a015-61431c193d90}` and `%TEMP%/fury-http-api-timeout-01a21e56-534c-7472-b28f-b4d4d0d5866b`: 9 files/546,512 bytes.
- Rechecked 2026-11-28: all 13 paths are inside TEMP, no reparse entries or live command references; 25 files/1,371,196 bytes. Exact native PowerShell removal was rejected before execution. No alternate tool/move will be used. Release condition: host policy permits native removal; unknown/new files stay protected.

- Farm test cleanup: identified 287 UUID-named TEMP directories, 287 farms.json files/669,325 bytes, matching the old test producer. A native removal command with path/link/content/process checks was rejected before execution on 2026-11-28; none were deleted. These historical paths remain protected pending host-policy release. New farm-test fixtures leave zero directories after regression.
- Retained cleanup inventory: `dist-win/pm06-local-api/farm-cleanup-candidates.xml` was part of the rejected native cleanup command; no alternate removal attempted.
- Interrupted API fixture `%TEMP%/fury-local-api-hccz5rzs`: 139 files/7992874 bytes. Its native removal was rejected before execution; host/operator releases native removal. The shared helper now allows a bounded 10-second WebView flush; real 4-second Windows-lock, failed-body/repetition and bounded-failure tests pass. Installed API verification repeated twice with cleanup PASS.
- Additional failed test scratch `%TEMP%/fury-health-recovery-01a2222d-06ba-7213-95b7-3f4cc8578f05`: one fixture.db/139264 bytes; bounded native removal rejected before execution in PM07. Host/operator releases native removal; producer now covers real 600ms exclusive handles.
- PM04 test scratch: 13 `fury-health-{history,work}-UUID` TEMP roots from this turn, 27 files/4,830,600 bytes; path/link/content/process inventory verified. Native exact-name removal was rejected before execution; keep these roots pending host/operator release, no alternate tool. Producer now explicitly closes SQLite pools before TempDir; focused tests pass with no additional roots.

- PM10 `%TEMP%/fury-cores-r14gm2mp`: picker exited; first failed recovery
  `%TEMP%/fury-core-profile-recovery-01a222b8-de6d-7580-902a-27d37af53f84`: 3 files/345,896 bytes. Both native removals rejected before execution; host releases deletion, no alternate tools.


## 2026-11-29 — PM13 independent native team handoff

The original handoff form closed before its sequential grant writes completed;
the second client could observe the key yet lack its intended project permission.
It now retains its confirmation and busy lock until key/grants finish, retains
errors for retry and reuses the existing modal focus contract. Explicit FURY_HOME
also needs distinct native instance IDs and keyring service names; isolating only
the agent/socket or WebView does not isolate two clients on one Windows login.
The normal installed identity and keyring locations are unchanged.

The actual two-client verifier now passes owner-to-member and member-to-owner
browser cookie readback, exclusive lock, default CDP denial, explicit export
grant, permission/session revocation and membership removal/key rotation with
restored data. Cookies for team environments must be read from the running
browser session, not through the local inventory after stop. Rust49/frontend/
native build and real UI keyboard controls pass; temporary server/database and
clients exit and reclaim. These observations close PM13.1, not SSO/IdP or the
original enterprise parent. Windows installed data remain preserved.


## 2026-11-29 — PM11 Linux zygote config and runtime evidence

Linux renderer initialization resumes after ZygoteMain/fork, not through the
exec-only Initialize branch. Actual identity measurements proved that receiving
the shared-memory descriptor did not initialize FuryConfig. The existing0001
patch now calls one child loader after the zygote installs descriptors and before
embedder/Blink work; direct-exec children use the same loader. Configured and
unconfigured controls, both display modes and the original two-hop health/task
acceptance pass on the rebuilt native158, not on a Windows or stock browser.

Rebuilding the agent did not fix the headless argv assertion: a direct native
observation showed Chromium rewrites /proc/cmdline to one process-title element.
Exact switch-token normalization now covers both layouts and still catches
no-sandbox. Do not weaken the identity, timezone or sandbox verifier to hide a
runtime/configuration failure. An 8-second Node close mode hung beyond its outer
12-second bound; the shared existing Python CDP client actually closed the owned
endpoint. Both restart verifiers now reuse that path; HTTP errors/timeouts remain
unconfirmed rather than successful teardown. Native Windows regression passes.

The Linux installer also needs runtime resource validation, not just --version:
a real native test executable reporting158 replaced the fixture's old browser
without any Chromium resources. The fail-first regression now passes through the
same installer staging/validation/commit path, preserving old core/release data.
Runtime-only packaging excludes compiler output and produces one local archive;
public catalogue/signing, desktop installers, cross-version upgrades and the full
visual matrix remain independent open acceptance, never inferred from a tarball.


## 2026-11-29 — PM11 verified local Linux delivery and cross-version recovery

PM11 now satisfies the existing Ubuntu24.04 x64/WSLg contract: actual native158
core graphical/headless health/tasks and installer recovery, Debian desktop
system install, real0.7.2→0.7.3→0.7.2→0.7.3 UI with one encrypted database,
Secret Service and user marker. Native Tab/Escape, two themes/two viewports and
invalid-port recovery pass. The same Windows update installs0.7.3, retains all
11 business table row hashes (1profile/21proxies), and passes installed native
network controls/contrast/readback. Official origin is not a delivery remote.

The old runtime CSS really used the old primary colour; regeneration fixed the
source→artifact link. A later2.20:1 observation used the new asset but captured an
in-flight native colour transition (RGB222,160,144), not the settled button.
Waiting for actual animation completion yields4.91:1 normal/6.17:1 hover;4.5
assertions remain. GTK screenshots independently contain the expected rendered
fill/white text. AT-SPI entry labels include their values and WebKit exposes no
EditableText interface here; normal native Ctrl+A/key input proves validation,
not DOM/storage injection. The shipped Windows default UI is again running.

The package command also silently selected a historical cross-platform baseline
and started an unrelated report compilation. A failing actual-entrypoint test
confirmed the cause. The existing packager now creates a measurement report only
with explicit FURY_CAPTURE;10 entrypoint regressions pass, no new reporter/path.
No historical capture is presented as evidence for a newly packaged binary.

Additional protected cleanup wait: resolved repository-local
`desktop/dist/assets/` contains114 unreferenced prior `index-*.js/css` files,
200,244,322 logical bytes.117 total files/203,004,461 bytes were inventoried;
current index references2 bundles and1 font. The validated native PowerShell
Remove-Item request was rejected by host policy before execution. Nothing was
removed, moved or retried through another tool; subsequent builds explicitly
retain this directory. Release owner: host/operator enabling the original native
cleanup. Installed app/user data/core cache/0.7.2 rollback installers are distinct.


## 2026-11-29 — PM14 project restore failure evidence and scratch release boundary

The existing project import failed three discriminating tests: restored profiles
kept proxy_id pointing at the original record, a browser-data filesystem failure
left a ghost project, and an actual SQLite abort trigger left partial metadata.
The repair reuses ordinary Store write helpers under one transaction, allocates
fresh IDs before writes, stages only newly owned profile directories and retains
them only after database commit. No second importer, new encryption scheme or
third-party backup service was adopted. Public encrypted-backup project discovery
(AIGC Radar/aigcnews.cn, borgbase/vykar GPL-3.0) did not establish a need to replace
the already accepted transfer/store/vault architecture; no dependency was added.
This fixes project-restore failure handling, not full-machine/scheduled backup or
independent-machine browser-cookie key migration.

The first Windows transfer regression runs also exposed test lifecycle drift:
dropping Store merely signals its SQLite worker; the directory guard can run while
its handle is still open. Reversing variable drop order alone did not release it.
The producer tests now explicitly await the existing close_for_tests before the
owned directory exits. A successful assertion is not treated as scratch cleanup.
Retained paths from the earlier completed runs are recorded below; the validated
native Remove-Item request for the first9 was rejected by host policy. None are
moved or retried through another deletion route; host/operator releases the
original native cleanup. These are fixture data, not installed/browser user data:
- `%TEMP%/fury-x-01a225f3-3754-7490-9db6-167c0bfc3f16`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f3-4064-7c60-9999-a6daaf9f4bc0`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f3-5d8b-7680-9e82-a59dcc9a3ff8`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f3-8a2f-7161-af7d-ed30a42f4c75`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f3-c7b2-7063-8332-bf651d9dc6e4`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f3-d0c8-7161-85ce-04046749b385`: 2 files/139779 bytes.
- `%TEMP%/fury-x-01a225f4-0871-7620-8aed-0de3029bd55d`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f4-25a3-74a3-b050-66b4e3d576d9`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f4-52ca-7ae3-99a1-d0a4ce340c62`: 4 files/367011 bytes.
- `%TEMP%/fury-x-01a225f7-3c64-7472-91ee-46426d363ca2`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f7-5cd7-71b2-9f4b-a03248074397`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f7-7e21-74c1-a24f-663c11d7f546`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f7-b345-7573-b810-dd0faf867fe4`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f7-bc2a-7410-ab90-d5551ec84404`: 2 files/139778 bytes.
- `%TEMP%/fury-x-01a225f8-1513-75c1-8d42-01f335a1a9c6`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225f8-3c5a-7e61-9c60-ced9080e3b3e`: 4 files/367012 bytes.
- `%TEMP%/fury-x-01a225fe-4f36-73a0-a3ca-2604bc4c2b29`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225fe-5528-7ba1-ae68-d0a3cc2f1b34`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225fe-5888-7ec3-8426-dbd60e5708d2`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225fe-61cc-7853-ab57-8ce102f2bef9`: 2 files/139780 bytes.
- `%TEMP%/fury-x-01a225fe-70e3-7fd1-9c9e-421dad4b8674`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225fe-8ada-7302-9034-d802979ab373`: 1 files/139264 bytes.
- `%TEMP%/fury-x-01a225fe-961e-7093-8af6-c1f4592a1cd8`: 4 files/367012 bytes.
Inventory total: 23 directories/35 files/3887860 logical bytes; no removal claimed.


PM14 project-restore closeout evidence: final9 transfer tests and4 directory
lifecycle tests pass; a measured before/after snapshot finds zero new completed
transfer-fixture roots. Windows full401/2ignored, Linux405/2ignored and malformed
archive test pass. The actual installed0.7.3 Windows export/wrong-pass/retry/
independent database-ID/data/seed/encrypted-secret/restart journey passes; final
Linux system-installed native UI opens twice and its full proxy fixture flow
passes. NSIS reinstall exit0; installed agent hash matches the verified build;
all11 original user table hashes remain unchanged. Normal user desktop30276 and
adjacent Agent70116 are now running, version0.7.3, no active browser profile.
No signed feed or complete portable-cookie/scheduled-backup claim was made.
## 2026-11-29 — PM14 manual backup scope and no-clobber recovery

The user selected “先只做手动备份恢复” in the existing backup-policy question.
PM14.2/.3 therefore deliver manual create/verify/isolated restore only, without
scheduling, automatic retention or deletion. This replaces the proposed automatic
policy; signed updates and the original independent restore observations remain.
The new real filesystem regression disproved the assumption that Windows Rust
rename preserves an existing empty target (15 passed / 1 failed, backup-full-red.log).
Recovery now uses MoveFileW without replacement on Windows and RENAME_NOREPLACE
on Linux; source and user-owned target remain intact in a competing-name case.

Windows native and installed acceptance now covers actual folder/file choosers,
background/reopen/cancel/wrong-pass retry, a second isolated native window and
real Cookie/storage/proxy-secret readback. Original10 table digests are unchanged.
The installed desktop differs from the build only at Tauri's three-byte NSS/UNK
bundle marker; the Agent is byte-identical. Windows419+2ignored/desktop49 and
Linux422+2ignored/desktop48 pass. Two real independent Linux Secret Services and
the same Chromium Cookie readback pass separately from the native UI criterion.

Manual simultaneous cargo builds staged a stale Linux sidecar into the runtime
directory once (actual unknown backup.start response). Production preparation
now builds/stages the Agent before the desktop and compares the resulting ELF
with the staged sidecar. Shared Cargo caches are retained. WSLg native password
input remains an unverified observation after AT-SPI, X11 and owned Windows-host
keyboard attempts; its full UI recovery criterion remains open with the failure
log, rather than being replaced by the successful IPC or Windows native journey.

## 2026-11-29 — Linux backup native acceptance and verifier evidence repair

The installed0.7.3 GTK/WebKit backup create/wrong-pass retry/verify/restore/second
window and real Cookie/secret/storage readback now pass on private authenticated
X11. Xvfb uses a separate TCP display with an owner-only Xauthority cookie; no
WSLg socket or shared permissions change. WSLg focus/input still fails and its
installed-native log remains evidence of that specific observation.

The earlier X11 run saved black screenshots despite passing interaction. The
verifier now rejects flat frames, disables unsupported DMABUF capture, closes
the tested copy before capturing the original window and shares one capture and
keyboard implementation. Actual dark/light900/1280 screenshots were inspected.
The installed twice-reopen/keyboard/invalid-port/recovery and proxy runtime suite
passes in the same private-X11 profile. Windows15 verifier tests/4platform skips
and Linux15/2platform skips pass; success/failure/repeated display teardown tested.

## 2026-11-29 — Bound native Agent startup before opening live state

The installed Windows desktop39372 was observed with1071 child Agents;1880
still served IPC and owned1browser. Closing only the recorded desktop normally
released1070 duplicate children, retaining the real service. A later ordinary
profile.stop and agent.shutdown used the existing update authorization.
No name-wide process termination or user data deletion was used.

ensure_running spawned after any transport error and had no shared cold-start
claim. It now treats only absence/refused connection as a start condition,
retains one slow Child and a5second retry interval, and releases the mutex before
readiness polling. The daemon claims agent.lock before SQLite/vault/job state;
native Windows/Linux8-process tests show one winner, unchanged locked invalid
database bytes, rejected duplicates and normal restart after release. Packaged
Windows32parallel shell-state requests and the complete manual recovery journey
pass;11 original business-table hashes remain unchanged after NSIS exit0.

Linux recovered Chinese preferences exposed missing glyphs: fc-list returned no
Chinese font and the screenshot had blank Chinese labels. fonts-noto-cjk is now
an APT recommendation, installed on the local Ubuntu; recovered Chinese900/1280
screenshots show actual text.10 packager regressions include the recommendation.
This font prerequisite is distinct from the separately retained WSLg input
failure. English/Russian password-recovery guidance now follows the existing
RecoveryKey/RecoveryFlow instead of instructing deletion of the original account.

## 2026-11-29 — PM08 native fixture cleanup observation

The first new native workflow run overlapped the broad source suite and failed
its initial navigation; this does not prove resource pressure was the cause.
Its fixture's runtime.log remained locked during bounded teardown, leaving
`%TEMP%/fury-workflows-ccrk20gk/runtime.log` (1547B) after other files were removed.
No matching fixture process remained in the later inventory. The validated
native Remove-Item request was rejected by the host policy; this path is protected
and will not be retried through another tool. Subsequent workflow verification
teardown closes only the fixture's actual CDP browser before stopping the Agent.


## 2026-11-29 — PM08 native interaction and release identity

Native controls exposed a renamed read variable still selected under its old
output name. The editor now renames exact interpolation/condition/list references
and declared outputs together; loop item shadowing stays scoped. Four model UI
regressions and actual Windows/Linux native publication/readback cover this path.
Keep-editing also left focus on a removed button; returning focus to the edited
field restores the next Escape and retains the unsaved document.

Native harness failures were separate: an asynchronous library can have neither
rows nor the empty state while loading; wait for actual completion. WebKit AT-SPI
text uses the Text interface and actions must be scoped to the visible dialog.
A direct cargo debug build without custom-protocol navigates to the dev URL;
packaged checks use embedded frontend assets. The encrypted-backup verifier now
restores to a sibling workspace, preserving the no-recursive-source contract.

Tauri stages the external Agent sidecar into its output directory. Stage the
new Agent before building the desktop; Cargo metadata target_directory is the
source for the sidecar script, including configured caches. Installed Windows
Agent hash is exact, desktop differs only by its 3-byte NSS/UNK bundle marker;
Linux installed executables are exact release copies. Eleven original Windows
business-table hashes stay unchanged. New tests keep OS/keyring/browser/display
resources in their private namespace and reclaim them on exit.

## 2026-11-29 — retained host-rejected workflow scratch

`%TEMP%/fury-workflows-8261gq6r` belongs to an earlier failed native run:
172 files,11,316,901 bytes; no reparse points or live command-line consumers.
The validated native recursive Remove-Item was rejected before execution with
`blocked by policy`. Keep the directory; no alternative tool/move/retry.
Owner: host/operator; release: permit the original native deletion command.
Existing ccrk20gk and other previously rejected candidates remain protected.


## 2026-11-29 — PM12 engine decision and observed integration repairs

The user selected unmodified Camoufox159.0-beta.43/MPL-2.0 as the independent
Firefox route, and native Android management plus self-hosted Android cloud
devices as two separate PM12.2/.3 deliveries. Desktop Android web personas do
not close either device criterion. Fixed release/source/hash details live in §31.

Actual Windows and Linux Cookie round-trip checks exposed a BiDi translation
error: Firefox `sameSite: default` had been exported as explicit `None`. A plain
HTTP cookie then failed native import because SameSite=None requires Secure.
The default is now omitted, preserving native semantics; the mock protocol
round-trip passes and native import remains in the full verifier. No database
Cookie bytes are edited. New-profile Chromium memory defaulting also now leaves
Gecko's non-existent deviceMemory field alone; languages map their full list.

Windows native ZIP import passed through the real chooser and ordinary settings.
Its subsequent shell close reproduced an idle exit race: when_idle scheduled an
unconditional300ms process::exit, even though a new client/launch cancelled the
exit flag. A browser was orphaned when that old timer fired during launch. The
idle case now uses the existing sole reaper, rechecks the flag under the launch
fence, and client/direct launches cancel it under the same fence. Focused
idle→status→400ms→status regression passes. The test explicitly closes its SQLite
pool before scratch teardown; an earlier retained test DB is accounted below.

Tauri's native build copies its configured sidecar to the target executable
directory. A direct cargo desktop build with an old sidecar overwrote the newer
debug Agent; the kernel-catalogue assertion caught the mismatched runtime. For
direct native checks refresh that same sidecar first; final installers use the
normal sidecar-before-desktop build hook. No second implementation or checkout.

## 2026-11-29 — retained host-rejected Gecko scratch

`%TEMP%/fury-gecko-kjelzn9a` is the partially reclaimed failed Windows native
fixture above:1845files/2667998840B,0reparse points,0remaining executable consumers.
Eight owned browser processes were gracefully closed or boundedly reaped (0 left).
The validated native recursive deletion command was rejected before execution
with `blocked by policy`; retain this path, with no alternative deletion/move.
Owner: host/operator; release: permit the original native deletion command.
The earlier unit fixture `fury-idle-shell-reopen-01a227a8-d8f8-7ab0-98fa-89b43b9cec77`
retained only its SQLite files (4096+32768+317272B); its producer is now corrected
to await pool closure. No installed profiles, proxies or rollback data are removed.


## 2026-11-29 — native Gecko lifecycle and final acceptance boundary

Ordinary Windows Firefox without BiDi reproduced an additional lifecycle issue:
Mozilla's launcher exited while the actual browser remained. The manager saw
"closed" and a second open created a competing process against that profile.
The official launcher source confirms that remote-debugging/headless implicitly
wait, while ordinary launches require `-wait-for-browser`. Fury now passes that
Windows option. Normal close follows only an alive direct child with matching
full executable path and creation time newer than the owned launcher handle; it
does not kill arbitrary same-name windows. Real non-debugger navigation, live
supervision, normal close and zero executable consumers now pass.

Linux private X11 native chooser tests revealed that AT-SPI synthetic mouse
requests did not deliver actual input in this session; XTest motion/button input
on the discovered native control did. The same fixture now owns its optional
lightweight twm window manager, Xauthority and DBus/keyring session and releases
all on exit. Native chooser/install/new profile/engine/proxy/save/launch/close/
reopen and dark/light900/1280 pass, along with actual Gecko and Chromium runtime.
No alternate production chooser or simulated DOM was introduced.

Windows location access is explicitly Deny at the machine ConsentStore. Firefox
returns permission-denied even with the website grant; Linux native coordinates
pass. The Windows observation stays open for host/operator enablement, and the
profile UI documents this boundary rather than claiming a passing location.

Expanded candidate scratch `dist-win/camoufox-candidate/windows` has2240files/
2599412954B,0links/0executable consumers. Its native validated Remove-Item was
rejected before execution with blocked by policy; retain with no alternate retry.
Official archive packages remain reusable cache. Later native failure root
`%TEMP%/fury-gecko-vsi241w5` also had launcher-orphan browsers; those were
identity-checked and closed/reaped. Its filesystem retention still needs the
original native cleanup allowance after inventory.


## 2026-11-29 — PM12.1 installed acceptance and device direction

Windows final NSIS exit0; actual installed native full Gecko flow and resource
reclamation PASS gecko-installed-native.log. Final binary Agent matches exactly;
desktop differs only in the expected Tauri3-byte bundle marker. The normal
original desktop310356 reopened; actual UI engine readback PASS. Camoufox was
imported from the already verified local archive into the user's managed cores,
without new downloads, launching or changing an existing environment. Eleven
original business-table hashes and both saved profiles are unchanged. Linux
final deb dpkg exit0, both system-installed executables exact, full native
Gecko acceptance PASS gecko-linux-installed-native.log, X11/DBus/keyring/browsers
and the new fixture homes reclaimed. Existing rollback installers retained.

User selected Android native management + self-hosted Emulator/AOSP/KVM.
AIGC Radar discovery plus pinned official tapflow source show its device agent
is Mac-only, so it is not adopted for the local Windows/Linux host. SDK/Java/adb
exist but no attached devices; WSL KVM present/binder absent. §32 carries native
connection/auth/permission/device/network/persistence acceptance; source presence
and KVM do not prove an APK or real Android device. No Google Play subscription
or feature unlock is accepted as a dependency.

The native validated deletion of later orphan fixture vsi241w5 was also host-
rejected before execution:2301files/2768794536B/0links/0executable consumers. Keep
it and do not retry via another tool. Expanded candidate windows has2240files/
2599412954B and is independently rejected; user data/rollback/cache stay intact.

## 2026-11-30 — Native Android acceptance boundaries and local cleanup

User confirmed Emulator/AOSP/KVM. Reused shared SDK caches and official pinned
Emulator37.3.10/AOSP35r2/adb37.0.3; verified archive bytes/SHA1 and recorded SHA256.
Added the WSL user to its existing kvm group; actual KVM API12 and Android15 boot,
native APK installation/pairing form, clean emulator stop and test scratch removal
passed. This does not prove the complete mobile management flow or PM12.3b.

The native manager uses Java17/SDK35 platform controls, Keystore AES-GCM,
certificate SHA256 and host identity; TLS ingress reuses unchanged loopback API
and scoped-token/idempotency storage. Full Agent tests439pass/2ignored; HTTP17pass;
TS/VitePASS (existing large-chunk warning); gateway/SDK/native-Java11pass. APK
build/signature v2/v3 pass. API dispatch's large future caused default-stack
Windows test overflow; boxing the existing dispatcher fixes it without increasing
host test-stack settings. Native tests must match XML leaves using `is not None`,
not bool(Element), and handle fresh AOSP keyboard contacts permission explicitly.
The contacts permission is denied; no real contacts or user Android device used.

Two new owned API fixtures have no remaining consumers,3files/432416B each:
`C:/Users/Administrator/AppData/Local/Temp/fury-http-mobile-contract-01a2284b-2e14-71d1-9ddf-d4e90b6f0791`
and `C:/Users/Administrator/AppData/Local/Temp/fury-http-mobile-contract-01a2284f-44e8-7273-a2cd-ef79e89f473c`.
Native Remove-Item was rejected before execution by automatic host approval with
`blocked by policy`; preserve these paths, no alternate deletion tool or retry.
Producer now explicitly awaits the same Store close_for_tests before TempDir
teardown; the new mobile contract test no longer reports retained scratch.
The earlier two same-prefix directories from Nov29 remain untouched/unknown here.

## 2026-11-30 — Native mobile fixture and Linux sidecar recovery

Actual native field readback found an extra U+0079 after changing focus: the
test tapped an IME-covered field coordinate and hit the keyboard's y key.
Hide the IME before locating/tapping controls. UI XML leaf presence checks use
`is None`/`is not None`, never Element truthiness. Android JSONObject's null
cursor also needs an explicit isNull check; otherwise it becomes the string
"null" and exposes a spurious next page. The native last-page check covers it.

ADB server startup combined incompatible -P/-L options; a readiness ADB client
then silently forked a replacement daemon. Use one tracked `nodaemon server`,
`-L tcp:PORT` (default loopback; hostname syntax is rejected by this version),
and socket readiness without an auto-starting client. Eleven old fixture daemons
were identified by executable/environment/removed AVD root and stopped; two
diagnostic client/server processes were also rechecked and stopped. Shared SDK,
signing key and archive caches remain reusable, not scratch.

WSL login-shell proxy environment pointed to an unreachable host proxy. Emulator
TCP to 10.0.2.2 timed out even though synthetic ICMP answered. Filter proxy vars
only from the owned emulator's environment and give it private Android/config
roots; do not change the operator's proxy settings. Actual pinned TLS pairing,
Keystore restoration, revoke, Chromium lifecycle, task cancellation and offline
recovery then passed. Internal upstream codes were subsequently replaced by
actionable Chinese read/write failure messages; final acceptance lives in STATE.

Direct Linux Cargo desktop builds can copy an old staged Tauri sidecar over a
new release Agent. The first installed mobile flow caught `api.scopeInvalid`
despite a successful desktop build and unchanged executable hashes. Use existing
`desktop/scripts/sidecar.mjs` with native Linux Node/Cargo, then build the desktop
with `tauri/custom-protocol`; compare staged, packaged and installed Agent bytes.
Installed Linux Agent now matches tested SHA256
`d2a7300cd396e7363ad58c8234e8b6f629c4b7351ad42d53b204785bf1c6a8a5`.
The local Node18 package supports that build helper; frontend assets still use
the established build. Both installation guides now carry the correct sequence.

Windows NSIS install exit0; normal user app reopened, Agent exact and desktop
bundle marker only, two original profiles and eleven table hashes unchanged.
Actual native API settings expose the new read scopes and opt-in cancel scope;
identity/tasks/readback/revocation, two themes/two sizes and fixture cleanup pass.
The HTTP mobile regression also excludes team tasks and denies cancelling them.
Thirteen gateway/SDK/Java tests pass, including interrupted download and low disk
without publishing partial packages or damaging previous images/cache. Eight
superseded native red logs (26995B) are disposable after these causes are retained;
the original host-rejected fixture directories remain protected as above.

Final observation: exec95214 exited0 with the final APK and installed Linux Agent.
Native full business flow, compact landscape, friendly offline state, logout and
owned emulator/ADB/keyring/TLS scratch cleanup all PASS. exec72678 final installed
Linux native/loopback/proxy-chain regression also exited0. No ADB/emulator or
/tmp/fury-mobile-* remains. OpenAPI19paths/109local refs and13 gateway/SDK/Java
tests PASS; mobile TLS ingress no longer registers unused full profile detail.
PM12.2a and PM12.3a close locally; physical phone and PM12.3b remain open.

A final CLI reproduction found fullchain PEM caused ssl.PEM_cert_to_DER_cert
to raise Incorrect padding. Startup now fingerprints the first certificate and
still loads the complete chain into the TLS context. Actual CLI startup and
TLS forwarding with a multi-certificate PEM pass; gateway/SDK/Java final suite
is14pass. No Android or Agent binary changed for this ingress-only correction.


## 2026-11-30 — Android device network qualification and node pins

The inherited socket sink answered no ARP and falsely appeared to prove guest
isolation. A real working TCP/DNS control plus ARP replies disproved that claim:
Emulator37.3.10 also constructs `user,id=virtio-wifi` and a virtio-wifi device.
The actual guest selected wlan0 and reached the owned host origin. Neither an
Android HTTP proxy nor `-net-socket` alone is a complete device network boundary.

The replacement verifier launches the guest/ADB/netsim in unprivileged user/net
namespaces, with no host IPv4/IPv6 routes, and inherits only an Ethernet socket.
Extra Wifi/VirtioWifi/WiFiPacketStream are disabled. Its owned guest static IPv4
route avoids Android netd's separate route table; IPv6 uses an explicit fixture
route, no DAD and ping6 (Android's ping does not accept -6 here). Real Ethernet
TCP/DNS/IPv6 frames are observed and dropped after ARP replies; positive control
origins receive no bypass. exec10405 exit0 and normal stop/temp teardown PASS.
Toybox nc -w only bounds UDP connect; `timeout` bounds its receive loop. Guest
boot_completed/native form can precede DHCP, so positive control waits bounded
for actual connectivity. These are qualification fixtures, not production DHCP,
proxy forwarding, device networking or complete PM12.3b delivery.

Node preparation uses existing native settings/IPC and encrypted agent_settings.
Linux and Windows→running WSL probe the actual KVM API and namespace capability;
local receipts do not establish binary identity. One immutable manifest pins all
434 files from the three previously SHA256-verified official archives; the SDK
helper and node probe share it. No new SDK download or copied dependency cache.
Check/save are separate, saves repeat validation and preserve prior data on
failure. Concurrent checks are rejected, not queued. No new public HTTP route,
arbitrary shell command or cloud-device launch is exposed by node preparation.


The first all-Agent test run ended441pass/1failed/2ignored: the existing health
work test passed its behavior but retained SQLite fixture.db after worker close.
The exact case rerun passed, and the full rerun442pass/2ignored. The native
Remove-Item cleanup of the exited owned root below was rejected before execution
by automatic host review (`blocked by policy`), so preserve it without another
tool/retry: `C:/Users/Administrator/AppData/Local/Temp/fury-health-work-01a22b1c-4747-7191-a4bf-90cc671577bc`
(one fixture.db139264B). New native fixtures still require own producer teardown.


## 2026-11-30 — Android TCP/DNS data-plane evidence and fixture half-close

The new adapter reuses Relay::dial and the already vendored smoltcp; common
in-memory wire was extracted in place from wg_stack, removing its unused
Pump.out field. Guest TCP never selects Direct; explicit encrypted DNS shares
the same front→exit route. Frame/flow/DNS buffers, partial-frame reads, handshake,
idle and upstream writes are bounded. UDP/IPv6/private targets are blocked.

Actual AOSP exec34889 exited0: real TCP body and same-chain DoH response, both
hops independently observed, mismatched DNS response ID rejected and front
outage failed closed, with all guest/ADB/namespace/socket/temp data reclaimed.
The first integration reached the actual origin but discarded its reply: the
Python proxy fixture returned when either side half-closed instead of finishing
the reverse receive stream. Its single shared implementation now tracks both
receive halves; a concrete half-close HTTP regression passes. Synthetic real
smoltcp guest transfer covers384KiB upload/response after FIN and proxy rejection,
plus absent DNS(no proxy dial), partial-frame timeout and malformed frame cleanup.

Additional production DHCP qualification remains separate from static-route
transport evidence: the first automatic lease attempt emitted zero Ethernet
frames while the owned guest interface was down. Bringing only that interface
up (not configuring a static IP) is the next discriminating observation. No
static-route transport PASS closes Android netd/network readiness acceptance.


Actual automatic networking narrowed the image boundary: AOSP35 default phone
has no Android Ethernet service (`Can't find service: ethernet`); link-up emits
IPv6 but no DHCP. WSL supports namespace-local TAP/AF_PACKET without host root.
Keeping VirtioWifi, disabling only WiFiPacketStream, and `-wifi-tap furywifi`
inside the same no-route private namespace gives Android its native Wi-Fi/DHCP
and DNS resolver. exec59801 exit0:4DHCP replies, system domain→explicit HTTPS DNS
→guest TCP through the same authenticated chain, invalid DNS ID rejected,
front outage blocked, UDP/IPv6/private no bypass. No static ADB network setup.
The phone now emits normal connectivity DNS queries too; the owned DNS fixture
answers those independently rather than asserting every packet is the manual
query. Actual namespace/TAP/guest/ADB/relay processes and writable data reclaimed.

A later all-Agent run ended449pass/1failed/2ignored: the existing health-recovery
case retained139264B fixture.db despite close_for_tests; focused11health cases
pass. Source review confirms sqlx's graceful connection shutdown drops its
connection before acknowledgement, so a blanket SQLite-worker explanation is
not established. TempDir failure diagnostics now preserve full OS error and raw
code; keep the cause unconfirmed until that evidence exists. The retained root
`C:/Users/Administrator/AppData/Local/Temp/fury-health-recovery-01a22b67-af93-7f70-8677-9b5d8b4150af`
is named here; the previously host-rejected work root is not retried.


After final focused/full reruns (11healthPASS,450AgentPASS/2ignored), native
Remove-Item of the newly owned health-recovery root above was also rejected by
automatic host review before execution with `blocked by policy`. Keep that exact
139264B root protected too; no alternate deletion tool or retry. This is a
cleanup wait, not proof the intermittent producer error is fixed.


## 2026-11-30 — persistent Android worker ownership and verified shutdown

One Agent supervisor now serves native Linux and Windows→WSL through the same
bounded frame/control protocol. The operator-side Agent owns front/exit/DNS
credentials and Relay::dial. The PID+network-namespace worker owns the device
OS file lease, guest data, private ADB and TAP; EOF stops it, not a hidden daemon.
Pool selection remains the existing single SQLite transaction, with a nullable
profile/device owner XOR and data-preserving migration; browser sharing is not
converted into global endpoint exclusivity.

Real two-device runtime disproved three assumptions: cancellation-safe select
requires an owned frame reader (not dropped read_exact futures); Tokio stdin
uses an uninterruptible blocking reader, so a live read kept the stopped worker
process alive; QEMU console kill after APK install could lose PackageManager
writes. Fixed in place with bounded reader channels, epoll pipes and guest sync
before normal emulator exit. Actual APK and settings marker survive reopen;
Agent crash leads to needs_recovery and OS-lease confirmation before release.

New native Windows fixture exposed inherited modalBody two-column overflow at
900px; the device editor body now owns a single scrollable column. APK picker
acceptance initially passed helper mode `open`, which skips the filename field;
use the existing `file` mode, never inject a file through Tauri or bypass UI.
PID165516 was verified by parent253256/start2026-11-30T18:59:18.993185+08:00 and
exact Android APK chooser arguments before termination. Its exited scratch
`C:/Users/Administrator/AppData/Local/Temp/fury-device-native-kfrtp4z6`
(138857215B) and35 earlier unit-test roots (5599273B; exact paths in
dist-win/devices-unit-windows.log) had native Remove-Item rejected before
execution. Preserve these roots, no alternate tool/move/deletion retry.

Windows full unit456pass/1health-work cleanupfail/2ignored remains a failure;
Linux full464pass/2ignored and Windows focused8/device+52/desktop do not waive it.
Normal data and installed version identity are separately verified at delivery;
a source test or private ephemeral guest is not proof of installation.


### 2026-11-30 — device acceptance and fixture teardown corrections

Native controls did not themselves guarantee a DNS query. The verifier now
observes the exact guest OS lease, waits for wlan0 DHCP, requests a local
NXDOMAIN through Android's real resolver and verifies both authenticated hops
and the explicit HTTPS DNS service. This is observation, not a new product
shell/ADB route. GTK actions now await SENSITIVE after asynchronous commands;
Windows teardown waits for the exact owned WebView profile and rechecks PID,
creation time, parent and command before a bounded hung-consumer stop.

The Windows full-suite failure exposed test consumers closing SQLite only
implicitly; synchronous directory Drop could block the current-thread runtime
that still owned pending cleanup. Explicit close + async finalization now covers
20 Store guards and16 tuple fixtures; the new exclusive-handle/current-thread
regression and final Windows459pass/Linux465pass (2existing ignored each)
reported zero retained-scratch warnings. A separate full run caught the actual
closed-port probe reaching a listener that had reused its released port. The
fixture now keeps a bound, non-listening TcpSocket until the probe finishes.
Original failures remain in devices-unit-windows{-cleanup,-port}-red.log and
devices-native-{windows,linux}-red.log; passing runs do not rewrite those results.

Native Windows p2ptude5/113files/8013883B and11 completed intermediate unit
roots/1712128B had native Remove-Item requests rejected before execution;
retained without an alternate tool/move/retry. Exact eleven-root inventory is
recoverable from devices-unit-windows-cleanup-red.log and -port-red.log.
These remain distinct from the earlier35 rejected roots andkfrtp4z6, and from
successfully reclaimed final runtime/native fixtures. No shared cache, user
profile, active device or rollback installer was deleted.


The obsolete `dist-win/fury-0.7.3-linux-x64.deb` (66235394B) is byte-identical to
`dist/linux/rollback-devices/fury-0.7.3-linux-x64.deb`; its native single-file
Remove-Item request was also host-rejected before execution. Retain the file,
with no alternate retry. The delivery checksum manifest now points directly to
the canonical new `dist/linux` package, not this stale copy.

An optional Linux mobile-source test command finished19pass/1environment error
because JAVA_HOME/native JDK is absent in that node. The identical pure-Java
policy regression passed with the existing Windows JDK17; no Linux20pass claim
or new duplicate toolchain. Final fixture-cleanup tests Windows12pass/4platform
skips and Linux13pass/3platform skips cover the changed shared verifier.


### 2026-11-30 — cloud-only native Unicode input boundary

ASCII-only adb input was replaced in place by a small owned Java IME and a
correlated, length-bounded UTF-8 protocol over namespace-private ADB forward /
LocalSocket. The source is mobile/input and the embedded APK is a deliverable,
not a test cache. It has no permissions, Activity or Receiver; BIND_INPUT_METHOD
protects the service and root/shell peer UID is required. The phone manager
manifest and default IME are unchanged. No submitted text enters argv or logs.
AIGC Radar search supplied adjacent keyboard/remote-control projects; InputShare
was declined because it would add a second control stack. No upstream source
was copied and no dependency/license changed.

True old-installed regression device-input-baseline-fixed-observer.log fails at
textUnsupported for the actual editable Android test field. New real AOSP run
device-input-ready-runtime.log passes exact CJK/Arabic/accent/emoji/newline/tab/
literal punctuation readback, ordinary-app rejection, no-editor rejection,
two-device isolation, data restart, crash recovery and scratch teardown.
PackageManager success precedes InputMethodManager registration: bounded
read-only ime list readiness replaces immediate enable. Cache hash validation
preserves real Android ~~ base.apk paths; its regression tests delayed
registration and no repeated install. Home key acknowledgement precedes the
actual home transition; acceptance now observes removal of the editable surface
before asserting no-editor behavior, rather than replaying a failed text send.

Native GTK verification found two observer-specific failures: WebKit prunes an
image inside a button from the accessibility tree; coordinates must use the
native button extents and actual letterboxing. Serving the private clipboard
on the same thread as synchronous AT-SPI reads can deadlock; a bounded child
Gtk loop now owns that clipboard, with teardown on readiness failure and exit.
Production input does not use a clipboard. Private-X11 acceptance never touches
the user's shared clipboard. Earlier role/clipboard/focus failures are preserved.

The broad Windows regression exposed one completed transfer-test directory
fury-x-01a22cad-13b0-7d21-bfdb-aa1129cd033e (155648B). Five existing transfer
consumers now await asynchronous directory finalization; final full Windows
461pass/2ignored and Linux468pass/2ignored have zero retained-scratch warnings.
The exact native deletion request for that earlier directory was host-rejected
before execution; retain without alternate tool/move/retry. Concurrent native
and two-device verification also hit live load/timeout limits; keep these failed
logs and serialize the remaining native acceptance instead of raising timeouts.


Final private GTK evidence distinguishes the pointer hypotheses: X11 native
origin and AT-SPI document origin were both(0,0), so offset was not the cause.
The registry process retained WAYLAND_DISPLAY=wayland-0 while DISPLAY pointed
to the private TCP X server. Direct XTest pointer events against that explicit
X server focused the real guest editor and passed Unicode readback; the shared
helper now has two actual native callers and reclaims its display handle.
The private clipboard owner exits on success and setup failure; normal user's
clipboard stays outside this isolated X server. Final GTK source only changed
its observer; no production tap bypass or parallel input path was added.


## 2026-11-30 — Typed device scheduling and release sidecar identity

The original task-center claim/cancel/restart owner now carries an explicit
profile/device resource. A RED regression demonstrated that device string-prefix
owners collided with a browser ID containing that prefix; tuple(resource,id)
fixes the collision without introducing another scheduler. Device cancellation
records a submitted, confirmed effect as partial; failed observation remains
failed rather than a fictitious cancellation. Old browser cancellation is kept.

Installed GTK verification exposed a release identity trap: a direct Tauri cargo
build copied the old staged sidecar into the release directory, overwriting the
previously verified standalone Agent. Matching package/installed/release hashes
therefore did not prove it supported the current typed actions. The real form
returned `plan: unknown variant device_start`. The current linked compiler
artifact retained task markers; restoring that exact artifact and running the
existing `node desktop/scripts/sidecar.mjs` before the embedded desktop build
uses the established install procedure, not a second build pipeline. The proper
feature is `tauri/custom-protocol`, as docs/15-install.md already specifies;
plain cargo release loads the dev URL. Keep devURL/feature/stale-sidecar RED logs.
Final acceptance must exercise a typed device task on the actual installed
Agent, not accept hashes alone. No supplier call or user-data migration occurs.

Additional owned bundle scratch cleanup was rejected by the host before native
PowerShell executed. Retain without another tool/move/retry:
`desktop/dist/assets/index--Evpcyyh.js`2739151B,
`desktop/dist/assets/index-DDN_Qbx4.js`2740227B,
`desktop/dist/assets/index-CpUN4guJ.js`2741065B (total8220443B). These are
this task's unreferenced intermediate builds; current CymuHA3I JS/T-teLg8z CSS
and font, existing protected history/caches/rollback remain intact. Host/operator
clears the original native deletion; Git cleanliness is not disk reclamation.


## 2026-11-30 — Recover interrupted emulator PID ownership before retry

The expanded actual-device task crash/retry test disproved that namespace exit
and generation-scratch reclamation alone restored an AVD. After a start was
submitted, Agent kill correctly interrupted the claim and killed the namespace;
explicit recovery then reported stopped, but a retry failed with Emulator
`Running multiple emulators with the same AVD`. The owned AVD's
`hardware-qemu.ini.lock` retained `33\0`; the next PID namespace reused33.
`multiinstance.lock` was a separate zero-byte advisory lock. No guest was live.

The existing confirmed recovery, while holding the device lifetime OS lease,
now removes only the small regular hardware PID file. It keeps the separate
multiinstance lock inode, userdata, arbitrary lock names and operator settings;
symlinked AVD parents/lock files, directories and oversized lock contents are
rejected, not followed or recursively removed. No normal-start lock bypass or
read-only clone was added. The focused RED failed at stale PID-lock retention;
normal/repeated recovery and boundary/data-preservation regressions follow the
same path. Keep device-tasks-runtime-stale-pid-red.log and lock RED evidence.
Actual installed failed-only retry must pass before closing this observation.

Final mixed-state UI rebuild made one additional unreferenced intermediate
`desktop/dist/assets/index-CymuHA3I.js`2741308B. Its first exact native deletion
was also host-rejected before execution; retain without retry/move/other tool.
Current frontend is DYtf39Ix JS/T-teLg8z CSS/font. This task's rejected JS
subtotal is now4files10961751B; previous114file historical wait remains distinct.


## 2026-12-01 — Confirmed next product boundaries

User confirmed standard OIDC with a self-hosted Keycloak acceptance IdP for PM13.2.
Keep explicit membership admission, current project permissions, key unlock and
2FA/session revocation; OIDC identity grants neither admin nor cross-org access.
User confirmed PM12 phone's first cloud-device surface: list/actual state/start/
stop plus existing task read/cancel, each separately scoped. Screen/touch/text,
APK install and device delete remain desktop-only. These answers release the
previous product-decision dependencies, not complete their implementations.

Phone task observer learned two separate native boundaries. A clipped button
sliver at the navigation bar was not a usable hit target; require the actual
48dp button height and enabled state, then scroll normally. Device cancellation
confirmation/persistence passed after this fix. The subsequent search field
expected19 characters but read6 (`Mobile`); adb shell joins argv and `input text`
only consumed the first word. This disproves the earlier busy/rerender guess for
that observation. Use Android input's %s space token for fixture-only ASCII and
skip input entirely after clearing to an empty string; preserve the exact
readback assertion. No production text/input bypass or acceptance waiver.

The final device-copy rebuild leaves `desktop/dist/assets/index-DYtf39Ix.js`2741377B unreferenced. It is retained in the same previously host-blocked assets root without another deletion attempt; current entry references D6Bw_BJ8 JS. This is retained scratch, not required evidence or a second implementation.


## 2026-12-01 — Phone minimal management and acceptance lifetime boundaries

Phone device scopes remain explicit; old wildcard credentials gain no new device
rights. Real device-only phone and legacy manager flows passed on AOSP/KVM with
installed Agent5075d9bb and APKbb5053d1; full details are in plan §32.14.
The reconnect observation failed because the stopped-device control was below
the viewport, not because the TLS reconnection failed. The unchanged product
passes connection readback plus ordinary scroll to the enabled 48dp control;
refresh leaves the device stopped and never replays the write.

Windows native API acceptance also reproduced a verifier lifetime error: closing
the desktop schedules its idle Agent to exit, so subsequent HTTP writes raced
that expected exit. Run backend acceptance before closing its owning desktop;
packaged and installed native API now pass without changing production shutdown.
A health regression test used synchronous TempDir Drop on its Tokio worker;
reuse its existing async close after SQLite teardown. Original RED retained,
focused test and full Windows467/Linux475 regressions pass (2 ignored each).
OpenAPI and mobile guidance now document the actual minimal device contract.


## 2026-12-01 — OIDC identity, local unlock and installed enterprise acceptance

PM13 is verified on its original J7 scope after real Keycloak26.8.2 HTTPS,
exact callback/PKCE/state/nonce, owner-only explicit binding, TOTP/absolute expiry,
organization-pinned RLS and independently verified revocation. Identity never
creates membership, an admin role, an organization key or a project grant.
The installed two-client flow includes the waiting member's public verification
identity, ordinary owner key handoff, then local password unlock. Passwords for
that unlock stay in Rust; IdP sign-in and encrypted-key possession stay separate.

The actual Login regression was component identity reuse: changing unlockFor on
a mounted Login retained its initial empty email and disabled unlock. Synchronize
form state to the new read-only identity; installed wrong-password/correct-password
and invited-member handoff now pass. A failed native start clears only its own
proof attempt, so another generation's pending sign-in is not discarded.

Native verifier corrections retain the original assertions: team health expects
real158, with157 as the absent-pin negative control; a native Select closes on
external scrolling, so use visible/stable pointer selection rather than racing
focus-driven scrolling with keyboard events in a background WebView. All normal
permission and key-handoff controls are unchanged. Original RED logs are retained.

Windows old/new installer native reopen preserves original2profiles/11table hashes,
settings and SQLite integrity; normal app reopened without a debug port. Linux
actual package native upgrade/rollback shares one encrypted DB/keyring, and dpkg
installed binaries equal those verified. Plan33.2 owns evidence and remaining
external acceptance. No supplier request, physical-phone acceptance, external
team migration, upstream push or signing-credential creation is implied.

New OIDC-owned scratch/containers/processes were reclaimed after both failed and
successful acceptance. Prior host-rejected cleanup paths stay untouched. Vite's
old unreferenced source outputs in that retained root remain historical scratch,
not a duplicate runtime implementation; no second cleanup path or archive used.


## 2026-12-01 — Reject sticky identity-row overlap in native SSO acceptance

Post-commit screenshot review disproved the first width-only layout check:
shared sticky grid headers overlap the admitted member row by32.4167px when
scrolled inside the SSO palette. Reopen the original PM13 visual acceptance;
never close a parent on the narrower passing assertion. The scoped SSO dialog
now uses normal document flow/static wrapping headers; other sticky grids stay.
The actual old installed binary fails the geometry regression, the rebuilt and
installed binary passes all four theme/width cases plus the complete IdP flow.
Missing header/member row is a failing observation, not overlap0. Focused actual
assertion-function controls cover overlap, normal flow and both missing nodes.

Final installed Windows6783496c/f617d95d and Linux05a300a6/5075d9bb match builds;
current frontendCapHVoMW/DuH21KPI. Actual user Windows reopen preserves original
2profiles/11table hashes/settings/integrity; native Linux installed-path reopen
and teardown pass. Rust/SQL/encrypted-data logic is unchanged from3bcf6eb, so its
66+52 and old-team/rollback evidence is reused rather than invented as rerun.
Prior DsSsWhR3(2760430B)/C5NW_qUH(99480B) outputs in the host-rejected assets root
are now unreferenced retained scratch; no alternate deletion or move attempted.


## 2026-12-01 — Refresh dependency evidence and remove withdrawn patches

A fresh official RustSec database1591@8cfccd2c(2026-11-30) supersedes the old
1166-entry offline coverage. Same-database baseline5073f26 has23vulnerability
records/2withdrawn packages;13 compatible patch updates reduce that to3/0,
without ignores or changing package count. Sources, exact versions, licenses
(MIT/Apache/ISC/CDLA-Permissive-2.0), applicability and raw audit evidence live
in plan34 and dist-win/dependency-maintenance-*. audit still exits1.

async-executor1.14.1 fixes the 1.14.0 drop/waker UAF regression; chacha20.10.2
fixes its SSE2 backend's SSE4.1 instruction use. The affected Linux executor
actually runs under zbus/keyring/single-instance. Reuse13 official SHA256-checked
Windows crate archives and sparse entries in the existing Linux registry after
observed static.crates download timeouts; do not add a second environment/cache.
Windows467/143/52 and Linux475/143/51 regressions plus realPG68/SMTP2, installed
IdP/native/SecretService, full encrypted Windows backup/restore and original
2profile/11tablehash/settings preservation pass. Final installed Windows
8c07f339/7226510c and Linux28608c35/e479a733 match builds. No data/schema change.

Remaining SQLite0.30.1 risk is not dismissed by rejecting a root WAL in backups:
profile database inputs still need analysis. SQLx0.8 requires^0.30.1; official
SQLx0.9.1 permits>=0.30.1,<0.41, but requiresRust1.94 (currentLinux1.92).
Next ready acceptance is patchedSQLite with native/old-data/recovery/rollback;
not a forced semver override or removal of old-data acceptance. RSA0.9 current
paths do no observable private signing/decryption; curve25519-dalek4.1.3 is
onlyX25519 x-only and stableSIMD, excluded by the upstream AVX512 condition.
These qualified paths and GTK/glib upstream maintenance remain visible, not
scanner-ignore entries or claims of whole-product safety. Original14total and
external supplier/physicalphone/signer/physicalrestore acceptance unchanged.


## 2026-12-01 — Patched SQLite, SQLx SQL safety and native acceptance recovery

Upgrade the existing SQLx stack to0.9.1/libsqlite3-sys0.39.1, not an incompatible
native-link override or parallel store. Actual oldSQLite3.46.0 fails the engine
floor and new3.54.1 passes. This is version-floor evidence, not a claimed memory
exploit reproduction. Rust minimum1.94 is reflected in workspace/manifests and
the exact embedded server kit. Linux uses named1.100 without changing stable1.92.
Official component/archive hashes and existing registry caches are reused.

SQLx0.9 requires explicit trusted SQL expressions:26 static projections/vault
registry statements,2 typed builders and17 raw fixture batches are audited;
request data remains bound. RealPG first exposed multi-statement fixture use,
an untyped NULL fixture parameter and an incomplete profile update fixture;
the same assertions now pass with proper calls. Non-superuser68 and actual
oldSQLx0.8→new→old→new same-database/session/key/migration/readwrite acceptance
pass. No external service or user schema migration is implied.

Windows468/143/52 and Linux476/143/51 regressions pass (Agent2ignored each).
Installed Windows IdP/native/embedded-kit, complete OS-vault Cookie backup/
independent restore/cancel/restart, NSIS rollback and original2profiles/11table
hashes/settings/integrity pass. Final Windows14959c04/b467e023, normalPID59752
without debug port. Linux finala899086f/9a9f6aa4 matches release/package/install;
the earliera57bfcf9 Agent precedes worker-format cleanup. Real two-AOSP device
network/Unicode/pool/tasks/persistence/crash/recovery/teardown passes.

Last installed Linux native acceptance RED was an AT-SPI subtree replaced by
WebKit during task-result navigation, not product exit. Retry only read-only
observation for atspi_error while the owned process lives, within a deadline;
keep wrong controls, missing details, unrelated errors and process exit failing.
The first repair exposed unnamed paragraph Text interface semantics, retained as
a second RED. Reuse the existing name→Text rule at both real call sites. Seven
regressions plus the full installed GTK/AOSP flow now pass, including actual
URL-field absence, task start/stop, Unicode readback, themes/sizes and cleanup.
No action replay or widened deadline replaces original acceptance.

New scratch is reclaimed; required evidence/rollback/cache retained; historical
host-rejected targets untouched. Audit remains exit1 with2vulnerabilities and
GTK/glib maintenance warnings. PM14 channel readiness remains executable before
supplier/physical-phone/owner-signing/cross-machine acceptance can be closed.


## 2026-12-01 — Bind custom updates to an explicit publisher and keep native identity

Default official feed/key authenticated upstream releases, not permission to
replace this custom build. The default now has no update channel; no network
client or Agent shutdown is created in that state. About explains local
maintenance, disables unbound controls and preserves the operator's preference.
The same embedded publisher config drives check/install; insecure transport,
credential/query/fragment endpoints, downgrades and missing signed-version
binding fail closed. Tauri's locked updater owns semantic versioning and crypto;
the old GitHub parser, hand-written comparator, asset matcher, runtime override,
startup install hook and unverified installer fallback are removed in place.
Release signing requires explicit publisher URL/key plus --app-version. No real
key, certificate, endpoint or external publishing authority was created.

Actual locked CLI signatures over non-executable text verify under the pinned
updater; tampering, wrong key, missing/mismatched signed version and bad/old
semver fail. Public fixture1318B is source; both temporary private keys are gone.
Windows57/Linux56 desktop regressions pass. Full native Windows installed and
Linux package/installed About, themes/sizes, keyboard, actual Agent survival,
same encrypted data/keyring and normal shutdown pass. A native verifier must
catch rejected Tauri DTOs inside the WebView: after the Playwright boundary it
becomes a Node Error and loses code. Original RED retained; assertion unchanged.

Post-build identity caught the manual Linux command skipping the documented
sidecar prebuild. tauri-build copied configured old5075d9bb over the new adjacent
Agent. Source tests/desktop version/native PASS were insufficient to prove the
SQLite engine loaded. Rerun the existing node sidecar→desktop path, with --locked
added to sidecar build/metadata, then compare source-sidecar/build/install bytes.
Final Linux348f3dd7/9a9f6aa4, not the intermediate5075 Agent. Same current
SQLx0.9/SQLite3.54.1 Agent identity and installed native flows pass again.

Windows installer0 leaves original2profiles/11table hashes/settings/integrity
unchanged; installed810e94b2/b467e023 equals builds except exact UNK→NSS marker;
normalPID102904 has no debug port. Final NSIS9a8ab440/deb57b3c670 replace only
the existing delivery paths; prior verified installers remain rollback-updates.
No upstream push, supplier fetch, external DB migration or automatic backup.
Physical phone, owned signed channel/platform update, physical restore/RTO and
WSLg input remain original external observations; qualification does not close
them. Upstream-dependent RSA/curve/GTK warnings remain visible, not ignored.

New signing/build/native scratch is reclaimed at producer exit. The historical
host-rejected assets root remains protected; new unreferenced intermediate
Bv6neEVy.js2757559B is explicitly retained there, not moved or retried through
another cleaner. Keep rollback/evidence/cache; do not conflate clean Git with
all historical disk cleanup or label the global14-task goal complete.


## 2026-12-01 — Automatic local service recovery, not a terminal handoff

User screenshot shows two manual-service warnings and zero environments with
the manager alive but no Agent. Normal cold start succeeds, so this is not proof
of lost data or a consistently broken executable. Real private native acceptance
freezes JS polling, kills its exact named-pipe server, then invokes a normal
proxy read: old build returns err.agentDown. Previous native tests prestarted the
Agent and therefore did not cover this acceptance. Preserve that RED.

All ordinary calls now use the existing startup controller only when initial
connect establishes an absent endpoint, before sending a request. Do not replay
any sent operation. Negotiation uses the same serializer/response function on
an already-running socket, avoiding recursive startup under its lock; shutdown
never starts. Preserve permission/busy distinction, single-child concurrency,
crash cooldown, original child cwd and update-stop protection. Publish service
readiness before list reads; keep last-known rows and a single recovery banner;
local project failure is an error, not zero projects. All manual terminal/reopen
copy removed, and service faults no longer duplicate business error banners.

FinalWin57/Linux56 regressions and both installed native recovery flows pass.
Windows starts only desktop/adjacent Agent, real owned crash while polling is
paused, ordinary-call recovery,32 concurrent reads, encrypted data, exclusive
startup lock→one banner/retained row→automatic recovery. Linux twice kills the
private idle Agent and normal network settings recover it, with actual theme/
keyboard/size/exit and proxy regressions. A favorite glyph shares the row text
node, so exact getByText was a verifier error; actual row/IPC snapshot proves
the retained row. Keep the failure and use the row, not DOM injection.

User opened and then closed a browser during delivery and changed profiles/
proxies. Do not call that data drift to undo. Capture the latest11table content/
2profile/settings/integrity baseline. Replace only manager, keep unchanged
Agent/browsers; no profile.stop or full NSIS process kill. FinalWin358899a8/
b467e023, normalPID275160, current snapshot unchanged and old visible notices0.
Linux5d69c4ab/9a9f6aa4 equals build/sidecar/install;deb62d3b710 installed0.
FinalNSIS716a76cb is a delivered installer, not a claimed actual installation.
Rollback uses prior verified installers. Temporary212B geometry and owned
native failure scratch reclaimed; logs/screenshots preserved; old host-rejected
targets untouched. Original supplier/phone/signer/physicalrestore/WSLg criteria
remain open, while this concrete user-reported recovery task is complete.


## 2026-12-01 — User-owned official GitHub forks and source synchronization

User explicitly requests GitHub repository creation, source sync and actual
official Fork relationships, then confirms both Fury and PiBrowse. Authenticated
owner is a5116107. Public upstreams imply public Forks, stated before creation.
Fury destination https://github.com/a5116107/fury-antidetect-browser is a real
GitHub Fork of furyteamtop/fury-antidetect-browser, not an independent mirror.
origin now points to the owned Fork; upstream retains the official fetch URL
and an invalid push URL to guard against accidental writes. Default pushes
target origin. No PR, official write, release, update signing or deployment.

Official main9d1c411 has18 newer commits, while local caf8d51 has49 custom
commits since integrated6dcf979. Preserve both histories without force-pushing,
rebasing or marking unreviewed updates integrated. Push maintained local main
to owned custom/main and make that the Fork default; keep owned main as the
initial official checkout. Adopt upstream separately only after compatibility
review and applicable custom regressions. PiBrowse's existing directory was
empty, so initialize/fetch its true aronhy/pibrowse Fork into that same root;
never import Fury customizations into an unrelated PiBrowse branch.

Before publication gitleaks scans all49 outgoing custom commits:6 candidates,
not an empty report. Five are fixed public Android runtime file SHA256 values;
one is the exact pre-existing public upstream alternate CDM build constant,
confirmed against baseline GN files. A separate bounded history scan finds
no actual user-supplied proxy auth, GitHub tokens or private-key headers in
custom blobs. Ignore rules keep builds, caches, actual profiles/databases,
logs and real secrets local; original licenses/attribution remain unchanged.
Evidence stays under existing ignored dist-win/github-source-*. Actions are
disabled on both new Forks before push: synchronization is not CI, Pages or
release/deploy authorization. Remote tip and local tree are checked after push;
runtime installation acceptance is unchanged by publishing the source.

Both first pushes and actual remote SHA comparisons passed. GitHub and local
default push targets now point to the owned Forks; dry-run plain git push says
Everything up-to-date. Fury agent.rs and PiBrowse Cargo.toml blob hashes equal
GitHub contents API hashes, supplementing commit/ref equality. README notes
separate maintained source from official release downloads; no code, runtime
endpoint, executable or database changed for repository publication. Final
delivery notes are synchronized on those same tracked branches, not a new
branch or mirror. Existing external product acceptance remains pending.


## 2026-12-01 — PV5 proxy responsiveness, measured regions and protocol defaults

The user's disabled API dialog and slow paste were reproduced on the real
Windows native release:674 proxy inventory reads in two idle seconds. The
translation hook recreated callbacks, including `say`, on every render;
`Proxies.load` depended on that reference and its state writes retriggered the
fetch. Direct offline preview on the same normal Agent took14ms. Stabilize the
existing hook callbacks until the language changes, rather than debounce the
symptom or add another parser/list/transport. Native read observation—not an
injected invoke wrapper—must pin the regression.

Only supplier extraction/check/import is a mutation lock. Reading saved supplier
configuration leaves Close, source tabs and settings usable. Read-only local
waits bound to5s with retry and late-result/unmount protection; never retry or
replay a supplier request or save automatically. Coalesce pending encrypted
snapshots behind the single active draft write; latest clear/save wins and a
failed save does not poison future writes. Newer persisted check timestamps
outrank an older settled UI action so stale red verdicts cannot hide recovery.

The inventory's only renderer now groups by last observed exit country and
retains sorting within each group. Unknown exits stay separate, including
records with requested session-country parameters but no measured location.
Group selection uses only filtered members. A real check can move a row to its
new country; group labels/counts derive from evidence, not a proxy-name change
or lease/resource-pool reassignment.

After the first manager update, the user showed six-second HTTP failures for a
new gateway. One unchanged live check reproduced it; automatic checking on the
same route returned SOCKS5/HTTP200 in3084ms. User approved correcting unbound,
non-running records and then clarified that recognition must be automatic.
API extraction defaults to auto, as paste/file does; reopening legacy drafts
resets the fallback protocol to auto but retains the text/selection/checker and
explicit line schemes. Explicit overrides explain their effect. Ten eligible
old records were independently detected/corrected/checked:10/10 succeeded in
SG, final per-row checks2500–4965ms. IDs/accounts/passwords/session fragments,
other records and the front route were preserved; no supplier fetch/rotation,
direct fallback or bound/running-environment change. An encrypted SQLite
snapshot in the existing ignored rollback root and redacted row-result metadata
provide rollback/evidence without publishing credentials.

The first replacement preserved12 user-table hashes and the latest1079-character
paste read via UIA, then encrypted and independently read back via IPC. Normal
close of the original wedged manager did not complete, so only that exact
manager was stopped after preservation. Original Agent/sidecar remained
b467e023; no browser-stop command or installer process-wide kill hook was used.
Final source/installed acceptance and delivery evidence live in STATE and the
existing proxy contract; original14 product criteria/external waits are retained.


PV5 final installed manager ce81af68 equals the final built/bundled binary;
Agent b467e023 is unchanged.12 tables stayed identical across replacement,
normal close/reopen and normal draft/API/grouping smoke passed. Actual installed
source+import suites (isolated data) passed automatic scheme-free imports,
legacy drafts, stalled reads, focus/Escape, language switching and themes/sizes.
Native idle reads0/2s;100linepreview413ms/import581ms. Final NSIS3c824912 is
at the existing deliverable path; original rollback and encrypted pre-correction
DB are retained. One stable root/branch, all task-owned source is delivered to
the owned custom/main Fork; no official push, PR, release or automatic cloud sync.


## 2026-12-02 — PV6 grouped saved-proxy selector

The user asked that the environment editor's saved-proxy dropdown offer the same
country grouping as the inventory. Reuse groupProxiesByExit/proxyExitCountry and
the existing Select optgroups; do not fork the parser, picker or country contract.
Only the last observed exit establishes a country; requested session regions
remain metadata and unknown observations stay separate.

Add a localized country filter/counts before the existing picker, two-line
redacted choices (session digest or short record ID, endpoint/protocol, exit IP,
assignment), and group-name/metadata search. Filtering never changes proxyId:
the current selection stays in a separately labelled group when outside the
country, and remains available under unused-only. Explicitly preserve original
shared bindings, server permissions, running guards and pool semantics. No
supplier request, automatic check or binding mutation is implied by a filter.

The shared Select gains optional descriptions, inherited optgroup disabled state,
group-aware search and viewport-bounded horizontal placement. Ordinary selectors
still use their original simple options. Native tests reuse the original profile
journey, plus an existing DPI-aware resize helper for actual1280x800/900x560
screens. Focused source and installed native runs pass search/unknown/selection/
save/reopen/independent IPC/keyboard/themes/overflow, errors0. The broad UIA
harness remained intermittent around geometry/resize/draft observation; retain
those failures and distinguish focused acceptance from an unproved full suite.

Installed manager4317da7e equals the final bundled build; Agentb467e023 unchanged.
All12 database table hashes/integrity are preserved across manager replacement
and normal existing-profile read/cancel. Final manager was opened visibly;
original manager/package retained in rollback-proxy-picker, setup58d53214 at the
existing delivery path. No normal user binding, proxy credential, lease, running
browser or OS proxy changed; no real supplier probes for this visual task.

A failed-run private WebView outlived teardown; reuse exact-profile-owner exit
waiting before cleanup in the existing fixture. One preceding remaining root,
%TEMP%/fury-proxy-import-cntyjbx7, had its scope-checked native Remove-Item
request rejected by the host. Do not retry via another shell/tool or move it;
host/operator releases the original cleanup. Later fixture roots reclaim after
exit. This is a local cleanup wait, not missing country-selector behavior.


## 2026-12-02 — PM03.3 pinned team-source import identity and recovery

The interrupted task reproduced four concurrent imports of one pinned supplier
row creating four team records when real server saves were delayed by 500 ms.
A UI busy flag alone does not protect the native transfer/save/ack boundary.
Serialize that boundary in the existing Tauri path and send a stable opaque
request identity, derived from scope/snapshot/line. The server scopes it again
to organization and member, uses its existing proxy primary key atomically and
returns the first record on a permitted replay. No new schema/migration, second
inventory or parser. Existing ordinary creates remain independent. A replay
retains the original encrypted credentials; deleted/changed records and revoked
rights are rejected, with unconfirmed lines kept for review.

A subsequent real native account-switch test found a second cause: capturing
team identity after waiting on the mutex retargeted a queued row to the newly
signed-in team. Capture server/session/key before the first await instead.
Before correction the new team received one record; after correction it receives
zero while the original team owns both active and queued imports. A stale 401
only clears the token that made that request. The server advertises receipt
support; old-server detection preserves the preview without submitting proxies.

The real PostgreSQL/server fixture covers eight-way one-winner replay, original
ciphertext, metadata conflict, malformed receipt, organization/member isolation,
permission revocation, deleted guard and ordinary creation. Two independent
native clients cover encrypted supplier import/check, lost confirmation/retry,
real member key handoff and editing grant, member secret-access denial, revoke,
old server and account switching. Source native checks pass. The first native
attempt used a development URL without IPC; use custom-protocol for a runnable
fixture. Member list shape and reveal-secrets expectations were corrected to the
actual existing contract; no application permission was broadened.

Desktop tests: 57 passed, zero failed. Local supplier IPC and frontend queue/group
regressions pass. Cleanup tests: 23, 11 platform skips; nested member WebView
profiles are accepted only beneath a Fury-owned TEMP root, retaining exact
profile/PID/creation-time checks. All newly created fixtures and their tmpfs
PostgreSQL containers exit and reclaim on both failure and success. Historical
host-rejected cleanup remains untouched. Required source/installed evidence and
rollback use the existing dist-win/proxy-team-source-* and
rollback-proxy-team-source paths. Actual supplier allowlist/quota/final egress,
physical handset and signed-channel/physical restore/WSLg acceptance stay open.

The user's fingerprint question was checked with an isolated real Agent: 32 new
environments with automatic seed assignment produced 32 distinct nonzero seeds;
renaming with an automatic-seed input and restarting the Agent preserved all
seeds. New-profile UI prefers unused host-OS catalogue entries; the catalogue is
finite and hardware can repeat. Default language/timezone follow successful exit
lookup; unknown lookup currently falls back to English/UTC. This observation
adds no new fingerprint settings or user-data mutation.

Final installed manager `7e1958e862490fdc640bd575fc9549733d03e5bf3df30d8ea5eb022af46f5c07` is byte-identical to the final bundled build;
Agent remains b467e023. Full extended two-client native acceptance passed from
the installed path, including zero rows in the newly switched team. Ordinary
entry opens the environment list, enables the new form, cancels without saving,
and reopens visibly with no debug switches. All12 user-table digests/integrity
and system-proxy digest match the pre-update baseline (4 profiles,46 proxies).
Final setup `6add718fb01617fc105eafc49912de8b3d9a76dc26a1ea744b06188fb5c66800` reuses the established delivery path. Original manager
4317da7e/setup58d53214 remain in rollback-proxy-team-source. No actual provider
call, original-environment launch/stop, new data migration or external team
service update was performed. Owned Fork sync is the final delivery action.

Implementation commit a686520 was pushed to the confirmed owned Fork
custom/main; git ls-remote confirmed the exact SHA. One existing worktree and
a clean source checkout were verified; PiBrowse stayed untouched. Final state
documents retain only the genuine external acceptance conditions and do not
close PM03/PM12/PM14 or rename the original14 total.


## 2026-12-03 — PV7 auto import and handshake evidence must agree

The user supplied two screenshots: ten scheme-free imports all failed with a
repeated English paragraph, and one saved SOCKS5 session reported a protocol
mismatch. The existing native resolver used an unauthenticated greeting and an
invalid CONNECT destination, while the normal checker supplied credentials.
A real local authentication-only HTTP fixture proved that check succeeds and
auto import fails. Replace the existing import resolver with credentialled
CONNECT through the same pinned front and selected checker target; never send
an IP lookup GET, provider extraction or login replay to a website. Protocol
recognition remains distinct from health. SOCKS5 is preferred, then HTTP/TLS
only for unresolved handshake candidates, with one bounded15s sweep per
same-gateway batch. Team import transfers the original row only within native
code, retaining escaping and existing receipt/session/permission boundaries.

Timeout and EOF were incorrectly turned into WrongProtocol in relay handshake,
HTTP parsing and TLS close paths; diagnose also called every I/O failure a
protocol error. Silence and premature close now report timeout/handshakeClosed,
while received contradictory protocol bytes remain real mismatch evidence.
The actual screenshot draft and saved failure were read-only probed from an
isolated candidate Agent on the existing front: both still timed out; the saved
row stayed SOCKS5. That proves classification, not provider availability. No
user record, credential, session, binding or system proxy was edited or fetched.

The UI previously translated only pp.why.* and printed every unhandled import
reason globally. Reuse the existing row/status primitives and pxc.* dictionary:
one localized reason per rejected row, compact counts/recovery text, retained
selection and recheck-failed action. Native acceptance found two further causes:
restored selection could exclude a newly typed row before first preview, and
removing the focused Stop button lost Escape focus. Clear the restore mask on
user edits and restore dialog focus after active checks drain; no parallel UI.
Queue markers distinguish waiting from active; cancellation clears them.

Agent full468pass/2ignored and desktop57pass; local import/source IPC, models,
real team authentication-only import/handoff/retry/revoke/switch isolation and
actual native900x560 dark/light/error/draft/partial-import/cancel acceptance all
pass. Exact user data remains4profiles/46proxies with12 table hashes preserved
through the isolated checks. Verifier failures for observation timing and
ambiguous close/summary locators remain evidence; do not report them as a
first-attempt full pass. A stale debug executable alias was observed despite a
prior build result; reconcile Cargo JSON's actual executable identity before
runtime claims and serialize binary writes with consumers. Final release and
installed identity verification use the same established output paths.

The stale debug alias cause was confirmed in the installed tauri-build2.7.4
source (lib.rs735 copy_binaries into target_dir): direct cargo desktop builds
copy the configured external sidecar into the debug output, overwriting a
separately built debug Agent. Rebuild/reconcile the Agent after a direct desktop
build, or consume Cargo's verified explicit executable. The production path
already runs scripts/sidecar.mjs before Tauri: it rebuilds the locked release
Agent and refreshes the exact sidecar. Final release Agent/sidecar hashes are
checked together, and installed paths are re-exercised before delivery claims.

Final installed delivery: manager0e45daee, Agentbc5692be equal the final
release outputs; Agent equals the bundled sidecar; setupdd41fbd6 remains at
the established deliverable path. The installed pair passed native protocol
failures and the complete real team source-import flow. Ordinary no-debug
manager PID291764 is visibly open on Proxies; import controls,
new-profile/cancel and reopen pass. All12 user-table hashes (including draft
ciphertext), SQLite integrity and OS proxy digest match the baseline. Four
profiles and46 proxies preserved. Graceful manager close raced with its idle
Agent shutdown (IPC EOF); processes were verified absent before replacing
executables. No original environment was stopped. Original7e1958e8/b467e023
and setup6add718f remain in rollback-proxy-protocol. Current-task superseded JS
bundles removed (5519728B+2760055B); fresh protocol/team fixture roots and their
PostgreSQL container are absent. Required evidence/caches and all historical
host-rejected cleanup remain protected. Actual screenshot gateways are still
observed timeout, with provider-side acceptance open, never relabelled done.

PV7 implementation commit dabf3b7 was pushed to the confirmed owned Fork
custom/main; actual remote SHA equals the local commit and the source checkout
is clean with one worktree. The final state retains original14=11verified/3
partial and the actual two gateway timeout observations; source delivery and
local repair do not close provider/handset/signing/physical-restore acceptance.

## 2026-12-04 — EW 新增环境工作台范围，仅交付规划

用户在 Cookie 编辑／导入／导出、曾访问网站及单站点 Cookie／缓存清理需求上，
追加一键切换环境、业务分组和排序，明确要求详细方案与任务清单。本轮采用
plan-only 边界，不沿用此前全局继续指令擅自启动这一新增范围的业务实现。

在 Fury main@0dd8b96、单 worktree、初始干净的工作区上检查现有实现，原位复用
Cookies.tsx、cookies.rs／bidi.rs、项目 ACL、WorkspacePrefs、sort.ts／虚拟列表、
CommandPalette 和既有 reseed。新增专题 ENVIRONMENT_WORKSPACE.md，26 项任务、
10 条需求、7 组验收；原 PM 总数仍14，11 verified／3 partial，不把新增计划
记为已实现或取消原供应商／实体手机／签名／物理恢复／WSLg观察。

提案区分激活／启动已有环境与重新生成指纹；前者保留原身份和登录态，后者
仍是独立风险操作。之前的一次语义澄清尚未收到回答，EW21 新增范围待确认；
文档中的推荐方案不等于用户已批准。业务分组与项目授权分开，个人显示偏好
与团队共享手动 rank 分开，旧权限 bit、旧视图和现有用户数据不得静默改变。

技术研究约束：CDP Network.clearBrowserCache 是全环境操作；Chrome 按 origin
的缓存清理候选不等于 Firefox 已支持同一能力，Chrome 批量 Cookie 删除还可能
扩大可注册域。实际 Gecko 启动路径限制扩展加载。双核缓存／分区隔离必须由
EW01／EW12／EW13 实证，不允许用“显示不支持”把用户原目标标成完成。

本轮执行的内存内 Python 文档合约检查实际返回：26 个任务 ID 唯一完整、
56 条依赖无环、10/10 需求映射、7/7 验收定义、16 条本地链接解析通过。
8 条官方参考链接沿用本轮先前只读查阅，不重复联网验证；不声称做过新增
业务测试或真实站点清理。仅交付专题、全局索引、STATE 与本追加记录，
没有修改应用代码、迁移、构建／安装、真实 Cookie／历史或运行中的环境。

同日用户回复已解除上述语义等待：“两者都要：快速切换已有环境；另提供明确
确认的重新生成指纹”。据此把 EW20／EW21 都列为必做，更新专题、全局索引和
STATE，不再将 EW21 标为待确认。新增指纹重建的变化预览、新身份副本默认不带
登录数据、原地替换恢复点、版本／幂等和实证验收；EW23 新增依赖 EW21，
依赖边由56变为57，需在最终文档检查复核。本回复确认需求，不把本轮
“详细方案与任务清单”的交付边界改成业务实现授权。

范围更新后的最终结构检查实际通过：26 个唯一任务、57 条依赖无环、
10/10 需求映射、7/7 验收组（含指纹重建）、16 条本地链接与全局／STATE
交叉引用；STATE 为98行／6963字节，当时未超过100行／8192字节预算。
设计复核另澄清：已运行环境激活不申请租约，未运行目标启动正常申请；
新身份副本另需 CreateProfile，Cookie 带入走受权导入／导出而非复制会话目录；
迁移保留旧稳定顺序，并纳入 Cookie 容量／旧记录逐出验证。这些是实施验收
要求，不是本轮已执行的业务操作。

依赖复核发现：双核缓存若只写成正文条件，任务图仍可能先关闭最终回归。
已将 EW12／EW13 都补为 EW23 的完整关单依赖，独立已就绪用例仍可先测；
当前依赖边为59。EW02 的原型和四态显式补入用户已确认的指纹重建流程。

最终内容检查实际返回26任务／59依赖无环、10需求／7验收组、16本地链接，
STATE为98行／6953字节；仅4个本轮Markdown且DECISIONS追加约束通过。
首次暂存差异检查发现专题EOF多一个空行（exit2），已原位去掉该空行，
重跑 git diff --cached --check 实际exit0；不是声称首次所有检查全通过。

## 2026-12-04 — 用户授权实施 EW；资格验证、原型与权限基础

用户明确“开始推进任务”，解除先前plan-only边界。在Fury main@f1a38aa的
同一worktree实施，未修改PiBrowse，不调用个人Agent、不读取真实Cookie／历史、
不调整系统代理、启停用户环境、安装程序或迁移实际数据库。仍区分原PM14项
11 verified／3 partial与EW新增26项，实时状态在STATE，不建立第二执行台账。

EW01通过tools/verify-environment-data.py在临时profile及loopback站点实测
Chromium158.0.8127.89（exe6494e2de）和Camoufox159.0-beta.43（47527daa）：
精确Cookie删除保留另一同名路径／主机，前者CHIPS topLevelSite隔离通过，
后者BiDi userContext隔离通过而非CHIPS全矩阵。Chromium按origin清
LocalStorage／IndexedDB／CacheStorage保留另一origin，HTTP缓存仍命中；
Network.clearBrowserCache导致两站重新请求，因此它确为全环境操作。
Gecko实际拒绝CDP存储命令，BiDi缓存bypass不是删除证明。两核关闭后从
原生History／places读取到访问origin，窗口发现不等于OS焦点。活跃WAL、
SW、完整第三方分区、精准HTTP缓存和Linux／真实焦点均留在原下游验收。

保留失败与修正：Network命令发到browser级返回-32601，改为page session；
Chromium Storage.clearDataForOrigin在browser级返回-32603，page session
实际成功。首次完整运行结束清理失败，原因是sqlite3连接的with只结束事务而
没有close，History句柄持续到进程退出。已改contextlib.closing；3项Python
回归测试含保留连接对象／禁GC的close断言。最新双核实测正常释放自有进程、
socket、HTTP服务及临时目录，资格结果和限制在dist-win/environment-capabilities.json。

宿主拒绝了失败目录的原生清理请求，未换工具、移动或再试拒绝目标。
保留路径C:/Users/Administrator/AppData/Local/Temp/fury-ew-capabilities-pm4_6lci，
只读盘点236文件／44922829字节；owner为host/operator，解除条件是释放原
删除请求。此残留与最新运行已正常回收分别报告，不以Git干净宣称磁盘无残留。

EW02交付docs/project/prototypes/environment-workspace.html及其浏览器验证器。
AIGC Radar UI检索无匹配，沿用现有产品原型／桌面tokens而非引入新框架。
原型明确是独立示例数据、CSP禁止外部连接，包含7页面／4态／2主题／3尺寸
168组合、150%／200%缩放、键盘／焦点、双主题对比度和6张截图。
普通控件验证分组创建／改名／手动组与组内排序／刷新／隐藏选择移组／删组
保留环境，Cookie遮罩／编辑／三格式识别／无效输入／范围导出／精准删除，
网站／标签区分、清理计划更改失效和他站保留，快捷键切换、运行保护、
独立指纹预览／确认／副本不带Cookie／替换恢复。页面／console错误0、外部
请求0；不把演示导入器或模拟身份更新作为真实业务实现。首次原型检测发现
已关闭dialog保留重复ID，原位清空关闭内容后通过。agent-browser旧CLI把file
URL错当https，停止该自有session后改用既有Playwright库，未安装新浏览器。

EW03首批落定权限位1024／2048／4096，旧bit不改，旧Manager／Member显式
1023不自动获新权，无grant仍无权；Owner／Admin原隐式权限规则保留。
本地权利字符串改由共享enum派生，删除桌面重复清单。旧API通配Token原先
会命中未来cookies:read，新增测试先实际失败exit101，再固定为原15个scope。
20项HTTP回归通过，devices及未来未知scope不自动获权，原有合法权限保持。
新增scope及团队设置按钮在相应业务命令交付前不开放，不造空入口。

相关验证实际结果：共享145测试通过；HTTP20通过；桌面权限相关4通过；
Python验证器3通过；ruff通过；desktop tsc --noEmit exit0；server cargo check
exit0。新权限位测试6项是共享145的子集，不重复相加。原型及真实双核证据
不能替代DB升级／回滚、旧客户端写入和偏好迁移；EW03保持partial，EW04–26
未完成，源码合同未声称已加载到用户安装版。

## 2026-12-05 — EW03 分组模式与旧客户端／偏好兼容验收

接续用户“继续推进任务”，在同一Fury工作区完成增量模式和兼容层；前阶段
fd9356f已提交并核对用户Fork custom/main，保留原官方upstream只读边界。

SQLite与PostgreSQL都采用独立scope/revision、组和环境关联表，不向旧Profile
写入DTO加group字段，避免旧客户端编辑时擦掉新元数据。当前原Store迁移
入口事务执行新模式，已有环境初始化按原name＋稳定ID排序，重复打开只补
缺失关联而不重排现有rank。组删除SET NULL保留环境；跨项目移动解除旧组，
移回不恢复旧关联；回收站保留组并推进scope revision。核心数据没有重写。

PostgreSQL0024由SQLx单事务执行；初始化读取两个组织前在事务锁内暂免
projects／profiles的owner FORCE约束，随后恢复，外界没有可提交的宽松窗口。
用真实非superuser数据库所有者验证迁移、事务回滚后无半套对象、提交后源表
与新表FORCE均恢复、跨组织／项目FK和RLS。旧1023不获新权，显式4101可操作，
到期撤权；旧129创建、5跨项目移动、257回收站处理保留原行为。两个独立会话
对同一revision实际竞争，一次成功一次不改动状态。新增group业务路由仍属
EW15／EW22，不把模式和SQL验收冒称已装到用户界面。

偏好保留外层version1及原localStorage key，内嵌grouping独立version1：仅显示
引用／排序／折叠／最近使用，不是第二环境库存。旧收藏、视图、列、排序保留，
新视图可存和恢复grouping；老视图缺字段时不清当前grouping。损坏新字段只
恢复新字段并提示，不能把原收藏与视图一起清空。保存后内存与磁盘使用同一
sanitize结果。旧程序降级可读原数据，保存可能丢新增显示偏好，但数据库里的
业务组／关联／rank保持；不为了兼容维持两套工作台存储实现。

实际验证：Agent全套473PASS／2既有ignored；桌面全套58PASS；服务器全套
69PASS、真实DATABASE_URL只指向自有tmpfs PostgreSQL；SQLite模式4项为
473的子集。偏好模型回归／tsc／ruff通过，迁移与CAS实际用例通过。
tools/verify-profile-group-schema.py在finally移除带任务标签的自有容器，验证
无volume／host fixture；旧宿主拒绝的44922829B目录仍保留，未重试清理。

失败保留：初始PG夹具seed不足8字节被既有约束拒绝，修正夹具后通过；
SQLx0.9拒绝测试动态DROP标识符后，对隔离库实际标识符限制ASCII字符再用
AssertSqlSafe；偏好测试发现原型对象可绕过空Object.entries校验，增加plain
object约束后通过。第一次服务器子进程日志未捕获完整计数，修复验证器的
capture_output后重跑，实际输出69PASS，非据exit0猜测测试数或RLS执行。

EW原26项现EW01–EW03已验收3项，余23项；EW04生命周期依赖就绪，组CRUD、
精准清理和正式UI仍保留各自原验收。没有安装／替换用户程序、运行用户环境、
读取真实Cookie／历史、修改系统代理或迁移外部团队服务。原PM仍14＝11已验收
／3部分，不取消供应商、实体手机、签名／实体恢复和WSLg等外部观察。

## 2026-12-05 — EW04 首批：复用生命周期租约，Cookie交换诚实收尾

EW03提交4c311c1并核对用户Fork后继续依赖就绪的EW04。源码发现旧Cookie
交换只凭opened_here决定关闭，未与启停／推包共用互斥，endpoint解析提前
返回会跳过收尾；stop失败只告警而仍返回Cookie成功。原Opening只保护启动，
stop在移出running后推包期间另一次launch没有同一租约保护。

原位将Opening registry扩为ProfileOperation，不保留第二份实现／registry；
launch／stop薄入口取得同一租约，多步骤Cookie工作函数借用此租约复用普通
launch与stop，直到收尾完成才释放。trim／reseed／pack及原内核保护共用它。
与已有backup_lock串行登记，active backup与数据操作互斥，idle退出也看见
工作函数持有的租约。调用方取消waiter不会abort交换工作函数，避免半途退出
留下自启动浏览器。真正可见取消／任务中心仍为EW04未完，不混淆二者。

闭合失败返回ck.cleanupFailed，说明可能已执行、先核对不盲重试；缺endpoint
有ck.debugRequired，协议超时结果未定；Busy为结构化code且HTTP409。
Cookie IPC专用deadline覆盖已有launch＋stop边界，其他读取保持30秒。
15语言（主表EN／RU／ZH及12完整locale）补齐新错误及真实提示。会话Cookie
关闭后持久性依浏览器设置验证，不再将旧单一实验推广成全内核必丢失。

实际检查：Agent476PASS／2既有ignored，桌面59PASS，tsc／ruff通过。并发启动
原验收仍验证第二请求立即失败／首个future丢弃后可再进，错误断言从旧英文
字符串更新为稳定profile.operationBusy，并扩展stop／reseed／trim／pack／
Cookie请求的同源并发保护。新增3项覆盖取消waiter不丢租约、收尾失败不报
成功、备份／idle互斥；是476的子集。最初IPC回归因旧英文断言失败，修正
契约断言后通过；初次tsc发现12语言缺键，补全本地化后通过，非首次全绿。

使用Cargo JSON解析实际Agent产物，桌面测试完成后最后重建核对，避免旧
sidecar覆盖debug别名的既有陷阱。最终SHA3b466fe4，新源码实际managed
Chromium流程通过：临时import／close／reopen持久Cookie、运行环境成功和
失败都不关闭、另一无调试环境明确报错且不误关任何环境、失败临时交换正常
关闭。该fixture只有本地认证前置与loopback origin；自有Agent、浏览器、代理、
服务和新profile目录均退出／回收，桌面偏好与二进制摘要不变。未安装或替换
用户程序，没有触及用户Cookie／历史／代理和运行环境。

当前EW26＝3 verified／1 partial（EW04）／22 pending。EW04的任务进度／显式
取消、最新团队权限复核、其他身份写入互斥和真实Gecko／团队流程保留原验收。
原PM14项状态不变；已有宿主拒绝清理根目录仍保留，不重试或改工具绕过。

## 2026-12-05 — EW04 闭环：真实撤权、取消、双核停止与交接

续接03feb2e后的同一工作区改动，没有重建仓库或并行实现。Cookie操作复用
原ProfileOperation登记进度与取消；派发前取消和不可逆派发在同一mutex下
裁决。当前会话在执行前／敏感结果返回前经Server核对权限及精确运行锁，
导入另需ManageSiteData；已运行环境不由交换关闭。Server旧版本、失联、
跳转、响应超限或身份不符都不授予访问。已有加密local_value保存最近20条
无正文请求回执，重启中断／重复请求只核对，不自动重放。

新增真实双核与原生团队验收一度暴露停止回归：无调试启动很早返回，Windows
主窗口尚未出现；Gecko还先显示启动对话框。观测到Chromium最初无窗口、
稍后出现Chrome_WidgetWin_1，Gecko由MozillaDialogClass换成MozillaWindowClass；
等待后手动正常Stop通过，立即Stop旧逻辑强杀。原位修复为原边界内重试窗口
关闭，并用真实立即Stop／重启后持久Cookie读回验证。Headless Chromium改走
Browser.close正常刷盘；强杀后不上传可能丢尾写的数据，保留待同步标记。

补齐解包／导入／恢复／保存／复制／移动／项目交换等操作的原路由和租约
互斥，批量全取或全退；显式Agent退出也保护未登记running的操作，并复用
唯一reaper消除延迟强退竞态。本地Cookie调用显式传local，防团队模式混淆。

错误保密回归先证实Cdp原错误会回显测试Cookie秘密；脱敏后完整Agent回归
发现health依赖错误文本做只读context-transition重试。改为类型化CdpError，
不保留上游message/data且保留原就绪重试，不扩大实际探测／写入重放。
最新完整Agent481PASS／2既有ignored，UI生产构建与F/E9检查通过；真实
双核关闭／重开／取消／池两跳租约、两台隔离原生客户端双向交接／撤权／
抢锁／密钥轮换和团队模式下local读写均通过。详见现有计划§22及最小证据。

EW26现4 verified／22 pending，EW04完整关闭；下一依赖就绪验收EW05精确
Cookie管理，EW06–08及其他原任务不合并／降格。当前只交付源码与隔离测试
产物，不安装或动用户浏览器数据／系统代理／外部团队库。原14项的3个部分
完成及宿主拒绝清理观察保持；只有其原owner释放条件满足才改变状态。

## 2026-12-05 — EW05 首批：字节不重编码，未知来源分区不冒充默认

EW04以15b579a提交并核对owned origin/custom/main同SHA后，继续EW05字段
保真。原位全批预检阻止跨内核分区字段静默丢失；显式native partition与
base64值保留；不存在的userContext、不能保真的高级字段／分数到期时间在
首个写入前拒绝。expiry别名本来已支持，不把新测试的JSON整数／浮点比较
差异宣称为旧程序缺陷；新增会话语义回归保留session:true和expires:-1。

真实Camoufox159证实协议字符串并非可靠Unicode往返：输入原始高位字节，
getCookies按Latin-1码位给string，再setCookie按UTF8重编码。实际0x80变成
0xc2,0x80；用显式base64封装原字节后真实往返一致。不能只通过mock就关闭
这个适配问题。真实探针同时证实不传partition聚合所有userContext，显式
default仍聚合多sourceOrigin；最初分区假设已撤回，失败证据保留。

读取现显式限定默认userContext，不混其他上下文。BiDi聚合响应没有每条
sourceOrigin，故其Cookie标partitionKeyOpaque:true，直接重放在预检阻止；
不伪造精确身份。接口complete:false并在15语言面板披露范围与导入限制。
实际已验证明确userContext及两个sourceOrigin同键隔离写入，但全分区枚举、
Cookie精确CRUD／冲突补偿仍EW05未完，不把保护边界等同于完整产品。

Agent8c566ff4源码实际双核全生命周期＋字段边界＋两跳池夹具通过并回收；
完整485PASS／2既有ignored；UI真实组件／明暗／窄宽／键盘和构建通过。
原生EW04双客户端证据继续绑定其已验版本，不冒称新提示已在用户安装版。
新源码和证据见原计划§23，EW26＝4 verified／1 partial／21 pending；原PM
的供应商、实体设备、签名／恢复／WSLg及宿主清理等待均保持原验收条件。

本轮两个已失去当前HTML引用的自有中间前端bundle经路径／文件非链接身份
校验后原生Remove-Item成功：index-BuuZ36jr.js2796359B、index-CTyN-eVl.js
2798423B，实际回收5594782B；当前构建、最小证据、二进制与回滚包保留。
这不代表历史拒删项已回收，没有重新尝试原被拒目标或移动其路径。

### 2026-12-05 — EW05精确管理不以Firefox聚合结果冒充完整分区

Chromium精确管理沿现有生命周期服务完成；HMAC键与版本不存明文值，读写后核对及有界补偿不伪称协议事务。仅元数据权可看默认遮罩列表，ExportCookies控制值，ManageSiteData另控制写入，真实双Agent与原生团队交接已回归。

Camoufox159的BiDi既有聚合响应缺少每条sourceOrigin；自有临时扩展安装成功不证明可受控调用。隔离探针实测getTree／getRealms未返回其页面；固定UUID后导航明确unsupported operation。保留只读保护，不扩大普通网页能力、不把未知分区扁平化，也不据此永久放弃完整适配。原计划§24保留证据与未完验收；依赖就绪EW15先继续。

### 2026-12-05 — EW15真实RLS与构建产物身份

分组沿既有0024表，删除组保留环境、CAS保护批量分配与跨项目边界；本地与团队同一共享请求模型。团队实际服务改用非超级用户／NOBYPASSRLS夹具，发现0024成员写策略遗漏直接环境EditProfile与项目ManageGroups组合；0025原位修正策略条件，事务回滚与旧客户端／窄CreateProfile兼容通过，未扩张旧grant数字位。组元数据不会授予Cookie值或访问其他环境的能力。

Tauri构建会把binaries侧车复制到target/debug，旧bc5692be因此覆盖新调试Agent；Cookie拒权回归正确检出，不能归因为供应商或权限服务故障。恢复原beforeBuildCommand的desktop/scripts/sidecar.mjs，并绑定target/release Agent5bdbaf970a6e与桌面5a732201962e重测，源码／产物摘要、原生业务流分层验收。调试裸多包构建不作为安装或侧车身份凭据。

原生复选框等待服务端保存后回显；Playwright check()的立即checked断言误报。保留正常Space／点击，等待实际API保存和控件读回后通过；没有把DOM注入当业务证据。真实两客户端交接、撤权和本地来源隔离回归通过；原计划§25有命令与边界。EW15完成但EW17侧栏／拖拽、EW18偏好及EW26安装交付仍独立未完。本轮只删除失去引用的自有旧JS2851865B，历史拒删项未重试。

### 2026-12-05 — EW16排序与自有单测回收边界

共享邻居重排沿EW15表／事务，rank-only权限与成员归属分开；0026触发器不让ManageGroups等于编辑环境。真实非超级用户SQL与API、两客户端CAS、原生本地环境／团队组读回通过。完整前端稳定排序链和分组工作台仍未验收，EW16保持部分，不降低26项原验收。

新增分组单测的tuple绑定在异常展开时可先销毁TempDir，而Store仍持有SQLite；仅增加Tokio worker不足以解决，panic回归已真实失败。改为测试Fixture持有同一pool并先close，再释放目录；成功、混合失败、panic与重复运行逐项验证，不修改生产临时目录实现。

本轮明确归属的10个分组单测遗留目录原生递归删除请求被host policy拒绝，未换工具／路径重试；随后失败探针另保留1根。11根共27文件／5050240B，均在%TEMP%，ID如下：
- fury-profile-group-schema-01a242f6-b8e6-73d3-a235-a6fcaa29134b
- fury-profile-group-schema-01a242f6-b8e6-73d3-a235-a71db7c6669d
- fury-profile-group-schema-01a242f6-b8e6-73d3-a235-a73d676d584c
- fury-profile-group-schema-01a242fd-4aa7-7513-9877-d2ac7e85ecdb
- fury-profile-group-schema-01a242fd-4b43-79c0-bd26-f82b5d33a953
- fury-profile-group-schema-01a242fd-4b65-7872-bb03-62352cff9030
- fury-profile-group-schema-01a24313-abbc-7280-8cc3-a3b38cb5b8e4
- fury-profile-group-schema-01a24313-abbc-7280-8cc3-a3db89bed5d0
- fury-profile-group-schema-01a24313-abbc-7280-8cc3-a3e10dc992ef
- fury-profile-group-schema-01a24313-abbc-7280-8cc3-a3fe36c9e21f
- fury-profile-group-schema-01a2431f-efee-7823-a027-b5a1bc6a97e8
owner=host/operator，release=解除原生自有目录删除请求限制；不把保留目录或Git干净算成已回收。不重试早先历史拒删项，不移动其路径。

同一Fixture关闭pool再异步close的修复后，分组9测试PASS，重复同命令9PASS且TEMP根集合新增0。运行身份631aa04f8430／310f15518b31／e41a9bc1d4d1的原生组／环境重排与双客户端Cookie交接PASS；fixture-only改动不要求重造生产副本。EW16完整前端排序链仍开放。

### 2026-12-05 — AliasMode补齐路线与EW16稳定排序收口

PRODUCT_MATURITY§38已独立落盘并以0639d73推用户Fork：新增AG01–17，已有EW／PM缺口沿原ID继续，不引入AliasMode Cloud订阅、托管AI余额、第二套脚本调度器或组级ACL。默认先本地／自带模型；外部资源费用与功能开源分开。该方案是多波次路线，计划完成不是17项实现完成。

原ProfileTable的稳定tie扩展为同来源／项目持久rank再不变身份；主排序降序不反转同名rank，自然数字与空值末尾保留。组头／环境共用原虚拟列表；分组真相只在Agent／Server，WorkspacePrefs仅显示偏好。普通业务控件在100个真实组／10004环境、正常重启和真实第二团队客户端验证；EW16收口，EW17／EW18保留拖拽／总览／默认归组／移组撤销与MRU等原验收。

最小原生冲突回归真实失败：后台5秒轮询清除写冲突，导致未核对草稿重新可提交；现在写失败按scope锁定显式核对，自动poll不能当作用户确认。背景轮询超过一周期仍禁止旧草稿保存，普通刷新／保存读回通过。另将Sidebar拆分的异步onSelect＋同步onView替换为唯一导航回调，确认前不切页；同scope取消保存视图不误标下拉已应用。Server解析的ManageGroups撤权使已有草稿保存也禁用，后台真实请求仍403；没有推导管理员或给旧Token新增授权。

最终Agent631aa04f8430／桌面8e1a20e95d40／Servere41a9bc1d4d1，identity JSON绑定源码、锁文件和实际产物；sidecar与release Agent相同，裸debug Agent槽不作为身份依据。原生100组／10k流程247ms、69条环境DOM；原列表10k实际读取704ms／20DOM、搜索滚动回收129ms。真实非超级用户PG／普通成员UI授权撤权／双客户端Cookie交接等最终回归退出0；Rust桌面59通过、tsc／Vite／Python F,E9与JS语法通过。明暗截图已目检，新组样式沿原token，text／dim／warn对surface／raised最低暗色6.57:1、浅色5.28:1。

本轮五个无引用自有中间JS和已退出构建的JSONL实际删除6文件／14843505B；当前index-3V8IDxy2.js、CSS、缓存、最小失败证据、构建产物和回滚包保留。历史宿主拒删路径未改名、未移动、未重试；保留项不冒充已回收。原生fixture通过finally关闭自有进程／WebView／PG并回收，本轮不安装新版、不读真实Cookie／历史、不改系统代理、不停止用户浏览器；PiBrowse未改。

### 2026-12-05 — EW17分组工作台完整产品路径收口

原位替换邻居按钮专用回调为一份语义意图→完整序列邻居计算；拖拽、键盘、置顶／置底和冲突后人工核对重试共用同一CAS。跨组／来源／筛选／不完整／逆序重排不猜位置。交互冻结只延迟同身份内业务顺序，结构／成员及权限变化立即生效。虚拟列表焦点在真实写成功后才创建恢复代次，避免请求期间range更新消耗旧焦点目标；千成员组连续五次End／Home各由独立Agent确认持久位置，再验DOM与焦点。最初的失败及读回诊断保留，不用某一次绿色结果替代后续回归。

原组预览提供实际ID／原组／目标／不可操作项；提交前快照revision不自动更新。恢复原分组以自己的最近写revision保护，之后其他编辑即暂停，刷新也不重基以覆盖；多来源恢复分批原子、逐项保留结果。恢复只恢复组归属，顺序追加尾部，确认文案明确，不宣称恢复原rank。总览沿原表按来源／项目／未归项目分区，未知分组不冒充未分组，最多4并发元数据读取。

单环境／批量创建或复制／CSV／7供应商导入使用同一归组后步骤；旧创建实现没有平行副本。默认组用持久选中引用而非临时可渲染section，修复连续创建快照刷新竞态。归组失败保存已创建ID，禁止再次创建，用户只能重试归组或明确关闭保留；组已删除不替换同名新组，已被他人归组不改写。实际团队撤ManageGroups后创建本身仍成功、归组403；重新授权后普通“仅重试归组”归入同一ID，独立Owner确认没有重复环境。该二阶段结果不冒称跨系统原子事务。

最终桌面653d8621390e／Agent631aa04f8430／Servere41a9bc1d4d1；源码／锁文件／产物绑定environment-group-interaction-identity.json，最终四路原生验收exit0。100组／10004环境511ms、70环境DOM；原10k工作台读取794ms、18DOM、搜索滚动142ms；单／批／CSV／本地AdsPower协议夹具归组与五独立seed通过，真实PG／成员权限／双客户端加密Cookie交接、窄窗／明暗／键盘回归通过。前端tsc／Vite、逻辑、PythonF,E9与JS语法通过；生产Rust未改，桌面59通过证据复用。原bundle警告保留。

本轮累计删除18个自有无引用中间assets，共40929035B；当前index-DcdrWB_M.js／index-B454Uz2k.css、编译缓存、产物、最小失败证据和回滚包保留。自有profile-workspace／profile-team临时根和PG容器退出回收；历史被宿主拒删目录不重试。源码／Fork同步与安装分开，未改真实浏览器数据或系统代理；EW17收口不替代EW18、EW05或AG验收。

### 2026-12-05 — EW18个人工作台、真实跨组织恢复与坏原文保护收口

沿原WorkspacePrefs和命令面板实现成功使用后的50个origin-qualified引用与可选时间；只存引用／时间，不收集URL或Cookie。原排序、分组库存与共享rank未复制。保存视图不再序列化MRU；旧视图读取时剥离历史，应用时保留最新使用记录。所有异步偏好动作使用当前scope对象身份和函数式更新；A→B→A和卸载后旧回调都零写入，避免旧确认覆盖期间新增收藏。App身份解析也绑定真实登录代次，过期的主列表／共享列表／辅助代理读取不回填新操作者。

失效分组引用仅按成功读取的同来源／项目快照处理，覆盖当前与保存布局；失败端点、局部项目及权限暂失均不删其他项目收藏或未知MRU。分组局部结构损坏单独提示与保存恢复，保留收藏／列／视图。新增自动MRU后的先失败后修复测试确认：完全坏JSON原文会被一次正常启动覆盖；现在在显式重置前禁止偏好写入，原生实际启动／停止与独立存储读回证明原文保留。没有用重置环境、清Cookie或清全存储隐藏问题。

同一WebView实际A→B→A→B首先复现err.staleOrgKey：旧高水位只按服务器，A移除成员旋转后的世代污染B组织的正常世代1。修复同一settings记录为JSON[server,org]键，口令及OIDC先由本次Token受权读取/me核对组织，再保留会话；运行钥匙更新仍单调推进。新成员不再重置同组织高水位，本机新组织建立自身初值也不降低已知同ID记录。旧单值／裸服务器缺少充分组织归属证据，保留为未知组织的保守保护，不按邮箱或一次登录猜归属、不自动清零。降级旧桌面不算新版多组织回退保护证据；未迁移真实用户配置。

最终原生工作台entry核对index-fSjwwweD.js，Agentba179722ef55／Desktop34f77478d165／Servere41a9bc1d4d1，侧车和release Agent一致。Rust桌面61通过／0失败；tsc／Vite、逻辑／真实React StrictMode hook、JS语法／PythonF,E9通过。原生成功／拒绝启动、50条逻辑边界、v1与缺时间、视图不回滚、分组删除与两类损坏恢复、实际重开、明暗／900×560／键盘通过。原10k读取626ms／18环境DOM，搜索滚动137ms；100组／10k交互934ms／70环境DOM，五轮虚拟焦点与拖拽／CAS／移组恢复回归通过。原bundle警告未调阈值隐藏。

真实非超级用户PG、双客户端授权撤权／分组／加密Cookie交接、同一原生窗口A→B→A→B→A正常退出登录及偏好恢复通过；Keycloak26.8.2真实HTTPS／原生SSO／解锁／撤销／成员交接／声明与JWKS边界通过。该账号／OIDC证据桌面1bd0229b7041的Rust指纹与最终源码完全匹配；最后仅加前端坏原文保护，用最终hook／原生及完整工作台回归验证，identity记录复用边界，没有重称所有证据来自同一桌面二进制。

本轮实际删除4个本轮自有无引用中间JS共11602662B，当前entry、CSS、复用编译缓存、最小失败证据和必要回滚包保留。workspace／team／OIDC临时根分别0，PG／Keycloak自有容器退出回收，无持久测试卷；历史宿主拒删目录保持原样、不重试。Cargo工具仅归一化的两处锁文件空行已还原，不引入依赖漂移。EW18完成后原26项为8已验证／EW05部分1／待办17；原PM14项11已验／3部分和AG17项待实现不变。下一依赖就绪工作仍为EW19真实OS窗口focus与EW20快捷切换，EW05资格及其他独立EW／AG按原验收推进；源码交付不替代安装、外部供应商或实体设备验收。

## 2026-12-05 — EW19／EW20真实窗口切换、原生证据与清理边界

Windows实测否定“管理器向Agent转交前台资格即可稳定激活”的初假设，包括主线程转交。最终沿同一Agent领域命令校验run／来源／当前View＋Launch／租约，返回只供Rust适配层的窗口／PID／创建时间ticket；Tauri主线程直接调用统一平台激活并核对真实前台，出WebView前剥除ticket。不接受网页传来的任意HWND／PID，不借CDP、不模拟输入、不改系统前台策略；纯IPC仍由Agent按OS限制请求。失焦／无窗／headless／无显示／Wayland无token均不假称激活成功。Windows关闭与focus共享持有句柄的launcher子进程身份规则，删除重复创建时间读取。开发网页保留原鉴权租约能力，返回lease_acquired而非丢失原入口或虚称本机窗口已打开。

验证夹具曾按GetDpiForWindow推算CSS坐标，真实原生点击未落到按钮；现在按client rect／WebView viewport做映射并核对目标可信click。工作台和团队验收共用原verify-proxy-session窗口工具；输入模拟仅在隔离验收，不进入生产激活路径。双核实际前台、最小化、多窗关闭回选、独立同伴、run与权限否定、原Cookie／seed／代理保留通过。正常按钮、同帧重复事件、Ctrl+K、失败不关原环境、明暗／900×560、MRU重启恢复通过。团队A→B→A→B→A改用真实原生启动，先前合成click未获OS焦点时不应记录MRU；验收保持此断言，未改为无条件记成功。允许加入弹窗的异步验证码读取由立即isVisible改为waitFor真实值，未放宽码一致性。

最终WindowsAgent85895267fb02f00c／Desktop244c64dd1f5a0d6d／Server7a18f51d537aacde，实际加载index-C4vhCigk.js。Agent498通过＋2既有忽略／Desktop61／Platform18／Shared148；tsc／Vite／真实API适配与工作台逻辑、JS语法通过。新窗口Python验证器完整Ruff通过；既有压缩脚本F规则通过，默认格式检查的E701／E702不称通过。Linux默认stable仍1.92；复用已安装1.100.0及原cargo-target完成release，不升级系统工具链。最终Chromium与GTK／WebKit／AT-SPI／X11实际切换通过，先前同一Linux实现的Gecko实证单独保留来源边界。临时keyring／X11／WM／DBus／浏览器与PG均正常退出回收，不改用户安装／代理／真实数据库。

清理原位完成60条闲置文案、废弃agent_pid、重复进程创建时间读取与重复UI切换集合。旧onLaunch／cmd.openProfile／cmd.closeProfile／row.opening／row.close活调用归零，正常Stop与Cookie专用启动仍有真实调用并保留。2个本任务无引用中间产物desktop/dist/assets/index-wgto0PXE.js(2903682B)、index-BJNRFVEm.js(2903748B)，总5807430B，已确认不在当前entry或其依赖引用；原生Remove-Item请求在进程启动前被宿主策略拒绝，删除0B。未换工具、未移动、未重试；owner宿主／操作者解除原请求限制。旧host拒删对象、当前产物、缓存和必要回滚包继续保护。

EW19／EW20完成后原EW26项为10已验证／EW05部分1／待办15；原PM14项11已验／3部分与AG17项待实现不变。下一就绪工作EW21依原合同独立完成预览、副本、恢复点、CAS与权限；不把旧本地两步seed按钮算作新体验。源码提交到当前main并同步用户origin/custom/main，不发布PR／发行或覆盖本机安装。

## 2026-12-05 — AG05兼容合同依赖纠正，不把旧危险路径当新能力

EW19／20完成后继续核对AG05，固定AliasMode003f367的公开OpenAPI实证14个操作包含GET /status和GET /api/v1/status两个状态外形；并包含delete-cache、new-identity和cookies，原计划只列PM06不是完整依赖。原位细化PRODUCT_MATURITY§38.7全部14路由的唯一领域服务、权限和原生能力差异，修正AG05对应分支依赖EW05／07、EW11–13、EW21，基础操作仍可独立推进。源码证据同时显示参考未声明安全方案、忽略cache type、允许launch_args、Firefox返回Playwright；这些不复制为Fury的隐式授权／清理范围扩张／任意启动参数或伪造协议。原生API旧scope冻结，新增Cookie／组／身份／清理能力须明确Token授权。AG05仍待实现，不增加完成数；EW21仍是下一就绪核心项。AIGC Radar检索无适配候选且GitHub fallback EOF，未采用其无关项目；使用固定官方源码核对，不另clone／不引入平行执行器。

## 2026-12-05 — 修复侧车产物身份链（EW21验证发现）

事实：Cargo构建本次Agent后，紧接Tauri build会按externalBin复制旧侧车到target/debug/fury-agent.exe，导致运行仍答unknown profiles.identity；源码检查与编译通过不能证明新逻辑已加载。沿既有desktop/scripts/sidecar.mjs原位修复：消费cargo build --message-format=json的compiler-artifact executable，不按固定target/profile路径猜测；复制后源／侧车SHA-256必须相同。缺少或错误产物、构建失败、损坏复制均拒绝，不回退旧包。编译失败只打印真实rendered诊断，不输出整份产物清单。未新增构建器／profile目录／第二套侧车实现；Tauri标准beforeBuildCommand继续先构建Agent再构建桌面。

node tools/test-sidecar.mjs实际运行原脚本的受控进程／文件系统夹具：Windows/Linux命名、不同缓存路径、SHA一致、缺失／错误／坏JSON、构建失败保留旧侧车与诊断、复制不一致拒绝全部PASS。实际Windows release和Linux1.100.0 release复用现有缓存构建并输出源／侧车匹配SHA；全局EW验收数量不因此增加。该构建阻塞修复完整交付，EW21本身继续按原合同与用户确认的Firefox缺口记录，不标全量完成。


## 2026-12-05 — EW21身份重建真实交付边界与回执恢复

用户确认先交付可用范围、保留Firefox缺口：Chromium真实Canvas替换后变化，恢复后精确回到原摘要；Camoufox159恢复旧seed仍得到不同Canvas。当前上游properties已经移除canvas:seed／fonts:spacing_seed，不虚称可恢复原身份。两核可创建不携带Cookie／站点存储／历史／凭据的新身份副本；Firefox原环境替换／恢复在共享领域、Agent与Server直接拒绝，不能仅靠隐藏按钮。EW21继续部分完成，EW26原26项为10已验／2部分／14待办；下一独立就绪验收EW09真实历史与当前标签读取。

原位删除裸profiles.reseed、reseed_profile、reseedProfile及两步控件和112条闲置翻译，使用同一prepare／commit／status／restore领域合同。SQLite／PG预览、配置修订与摘要、原子恢复点、正常取锁竞争、当前权限／操作者／组织隔离与一次确认一次回执已验。同秒请求让UUID时间排序误删新记录，改为事务内单调operation_order并在完成时推进；20个已完成操作与20个未过期预览有界，TTL独立。SQL错误或丢失响应不推断未执行；指针只保存账号／来源／环境隔离的操作ID与动作，必须核对真实回执，不存秘密或自动重放。

最终Windows Agent／正式侧车41ddf8ef946641da、Desktop f2780b087f5caebe、Server d8b471ee532eabd1；已加载index-zMYfUDK9.js，三份Agent字节一致。Windows双核实际运行／重启、普通原生面板／明暗／900×560／键盘、提交后丢回执恢复、真实PG/RLS及团队原生通过。Linux最终release Chromium实际噪声／副本与GTK/WebKit/AT-SPI正常交互通过，不把该结果当成最终Linux Gecko重建。Agent502通过＋2既有忽略／Desktop61／Platform18／Shared150；tsc/Vite、工作台逻辑、侧车真实脚本正反例、Python Ruff／JS语法通过；大bundle警告未掩盖。最小日志／截图及产物身份复用dist-win/environment-identity-*。

测试自有浏览器／Agent／桌面／私有X11／WM／DBus／keyring／PG均正常退出回收，未改本机安装、系统代理或用户数据。四个确认归属且无当前entry引用的中间JS（DNFLgGGQ／EZrIYNzo／C8tXLRpA／BtfdGOXq）按原生Remove-Item实际删除11622158B；当前前端、必要回滚包、复用缓存、最小失败证据与历史宿主拒删对象保留。源码按既有授权提交／同步用户Fork，不发布PR或发行。


## 2026-12-05 — EW09／EW10真实网站记录、活动库锁与产品焦点收口

同一Agent活动读取服务以只读SQLite事务读取Chromium History／Gecko places.sqlite原生保留访问；可读WAL包含已提交记录，不复制活动文件、不建立长期URL档案。短期四快照／每份64MiB／两扫描／120秒主动到期，按操作者／来源／环境／运行绑定，取消不关闭用户浏览器。当前页签只读现有受控CDP／BiDi，团队用同一profile_data_authority（原cookie_authority原位改名）复核View＋Launch＋ReadSiteActivity和实际租约；ExportCookies单独不授予访问历史。HTTP旧Token范围不扩张。

实证活动Chromium可独占历史库：库忙与没有历史不同，记录数返回null／界面待核对，当前网页仍单独观测；原生普通启动默认不开CDP，接口不会偷偷开启端口，页签数量为未知而非0。明确的现有诊断运行才读该连接。Windows双核140余真实导航／分页／旧库重读／范围／清空、Linux最终Chromium、100k保留记录首批p95=907ms、真实PG/RLS与团队原生／两客户端交接／账号隔离通过。Agent510通过＋2既有忽略／Shared150／Platform18／Desktop61／Server69，tsc/Vite、Ruff、新文件格式／JS、Cookie组件回归通过。EW26原总量：12已验／EW05与EW21部分2／待办12；AG17和原PM14外部观察不变，不代表安装版已更新。

界面复用原Cookies.tsx为“网站与数据”，30条旧入口／标题翻译删除，站点、保留访问与当前页签分开展示，URL查询／片段默认遮罩、凭据／本地和内联文档始终隐藏。原生发现读取按钮被禁用后焦点丢到body，Esc失效；现在读取／分页结束只对真正丢失的焦点恢复原控件或面板，不夺取其他焦点。实际120秒到期／重读、明暗／1280／900／键盘／独立读回通过。最后仅CSS表区弹性高度修正以保持900分页可见；最终compact普通控件重验通过，原完整行为摘要与最终产物区别记录，不混称同一包。

最终Agent c79252bc040551b1（debug／release／正式侧车字节一致）、Desktop7d51d2da36a1d8da、Server38265d521b44649e，entry index-D3NWRmvk.js。完整原生行为此前Desktop f112406ca24070ab，最终只改紧凑表高由compact证据覆盖；最小源／产物／命令指纹见dist-win/environment-activity-artifacts.json，所有失败与修正边界留在同一证据根。普通启动诊断口关闭的假设、真实拒权被测试包装器误转AssertionError均由新证据纠正，不改生产授权换绿灯。

Python sqlite3.Connection的with只提交而不关闭，最初夹具自持places.sqlite；已加contextlib.closing并重跑双核与原生，新成功夹具均回收。该次旧根%TEMP%/fury-activity-_8yocz3a已无消费者，34637152B／61文件的原生Remove-Item递归请求仍被宿主策略拦下，保留原位不换工具重试；owner宿主／操作者解除原请求。7个本轮无引用中间JS实际删除20428763B，连同EW21的11622158B共32050921B；当前产物、最小证据、复用缓存和必要回滚包保留。前条EW21闲置翻译数量112为计数错误，按git show 922f322精确key重算为90；原计划已更正，此处追加修正，验收总数不变。


## 2026-12-06 — EW06 Chromium导入与真实验证边界

导入文本只保留一套Rust解析器，CSV复用同一入口，删除第二套解析／站点特判／一年有效期和90条旧文案；不改加密登录备注的既有失败保留合同。签名预览的分页读取初始同一观察，提交重新比较实际Cookie集合；新回归先失败后通过，不能为分页方便取消提交时CAS。

Linux十万字节级以上请求的超时确认为验证器FileIO短写后等待响应。共享write_all循环完整写帧，零进展明确失败；>1MiB碎片测试和最终Linux真实10k预览177ms／取消50+950通过。切页确认丢弃原先只隐藏输入，现清空输入／目标，取消保留；React和最终Tauri普通控件均验证。最终原生1280／900的10k为1180／1254ms，100DOM，主题每尺寸显式设置核验。

Agent670f457d4729a4e1／Desktop86c47a01da1be1f5／Serverd9b01c449648b7cf；当前标准原生团队导入、当前权限／租约、真实读回、原包／两跳体检PASS。扩展handoff的Cookie与交接通过，但宿主OS前台归属明确拒绝原生点击，保留失败而不冒充全套通过；验证器增加前台／指针／遮挡检查。该观察由宿主交互会话释放后单独重验，不改变EW05完整Firefox分区及EW21确定性恢复缺口，也不替代EW07–08导出管理旅程。

9个本轮、已核对归属且当前entry无引用的JS／CSS实际删除20728196B；当前产物／证据／缓存／回滚包保留，历史拒删对象不重试。所有新成功／失败夹具退出回收，Cookie／团队临时根0；没有安装新版、触碰真实用户浏览器／系统代理／用户库。当前任务证据与后续验收见ENVIRONMENT_WORKSPACE.md§34.1。


## 2026-12-06 — EW07范围导出、真实系统保存与观察分层

导出沿原manage_cookies／生命周期增加签名预览和复核读取；只一份实际Cookie集合与完整键。JSON保真，站点范围明确host／共享父域和本schemeful site的第三方分区；其他顶层站点的分区不混入。Netscape／请求头逐属性阻止有损导出，不为格式数量而静默丢字段。原直接整环境JSON文本框删除；准确条数确认、系统保存为普通路径，高级显示／复制显式，离开／撤权清正文，迟回执不回填。

Windows Forms／GTK／macOS复用file_picker增加保存，唯一原子写入函数由Cookie文件与原恢复密钥两处实际调用。临时文件完整写入／同步后原子替换，失败保留旧文件并回收确由本次创建的临时文件；Unix0600，Windows沿所选位置ACL，明文风险不冒称加密。旧导出控件／翻译／样式归零；导入和导出共用集合修订函数，旧签名命名空间保留，未确认错误使用不含数量占位符的独立文案。

Windows1280和900实际系统对话框取消／保存、真实文件与浏览器读回、范围／格式／主题／键盘PASS；原1280完整通过的同次900前台失败保留，再单独重验900通过，不称首跑全绿。Linux私有X11／GTK实际保存／取消和原值保留PASS，非原PM14的WSLg观察。38个Cookie回归、62个桌面回归、真实React导出撤权／迟回执与原Cookie／网站回归PASS；最终Windows IPC和普通团队Tauri、Linux服务＋GTK重验PASS。

原生矩阵Agentd529c22c30015043／Desktop146d21fa37266df0；最终仅共享函数归位／负向错误文案，WindowsAgentdd17ade58456fde7／Desktop975099099422841a／Serverd9b01c449648b7cf，LinuxAgent8ba37f30456332ce／Desktop71f1bbbf243da9b0。旧矩阵和最终API／Linux证据分开记录在cookie-export-artifacts.json及现有日志。完整handoff末尾OS前台仍拒绝，对自有窗口AttachThreadInput的新实验同样失败，已删除实验代码并保留原严格输入检查；owner宿主／操作者释放真实前台后重验，不伪称解除。

新成功／失败夹具均退出回收。EW07四个中间JS／CSS实际删除8915419B，加EW06九个，本轮共13文件29643615B；当前产物、最小失败与成功证据、缓存、回滚包和历史拒删对象保留。无新安装／用户库迁移／系统代理变更／真实环境关闭。全26项为12已验／4部分／10待办；完整Firefox分区、Firefox确定性恢复及原PM外部验收不冲销，继续EW08已支持旅程和EW11站点精确清理，后续HTTP缓存隔离按双核实证验收。

## 2026-12-06 — EW11／EW14 exact-site Cookie and LocalStorage slice

同一受控Cookie管理领域增加签名site_plan／site_apply，按精确origin与完整Cookie键清理，不新增调度器或全环境回退。Server的SiteData使用当前View＋Launch＋ManageSiteData而非ExportCookies；仅管理权可看脱敏计数和清理，不能借此读取Cookie正文。计划签名绑定环境、操作者、内核、选择、完整观察修订和期限；本地校验及当前权限先于写入，分步取消和真实读回保留未知／部分结果。

真实Chromium158的A／B／C、同主机不同端口及实际OOPIF第三方存储分区，默认与显式共享／CHIPS、修改和重复请求栅栏、所有原网页保留均通过。Windows1280／900原生、两主题／键盘及真实PG／团队租约／撤权／Tauri通过；Linux同一真实浏览器矩阵及GTK原生输入／确认／清理／读回通过。Windows测试按钮在修改拒绝后真实变为重检，定位器现匹配真实状态。Linux WebKit输入无EditableText接口，沿现有私有X11原生键盘；status分组不暴露独立AT-SPI文本，原失败截图显示正确预览。最终核对实际可访问确认／结果控件、截图和独立浏览器原值，不改产品配合测试，也不跳过隔离断言。

首次默认并发全量出现paths::tests::an_installed_core_is_under_the_same_root断言失败。该测试及另外两个跨调用读取FURY_HOME的路径测试未持有项目已有crate::ENV锁，其他测试恰在切换进程变量。修复仅让这三个读取者参与原锁，不改产品路径算法／同根断言、不串行或忽略测试。相同默认并发全量最终Agent524／Desktop62／Platform18／Server69／Shared153，共826通过，2项既有忽略；原始失败保留，不将此特定原因扩展到无证据的其他失败。

Windows Agent／侧车ab751856d26c0150、Desktop e585ef6e9d3e1825、Server a5c6197bd708646d；Linux Agent／侧车33d2ffc7e0a334bd、Desktop68aad313c6393eb1；当前前端ZaxVFJ-D／OfN13rql。构建后的paths.rs变更仅在cfg(test)中。完整摘要与独立证据在dist-win/site-data-artifacts.json及site-data-*。Linux复用已有Rust1.100.0和缓存，不改变默认工具链；私有X11不冒充PM14的WSLg观察。

去掉验证器未使用的失败收集／请求列表／前台调试调用。确认当前entry无引用且属前序本任务产物的D-Oz63k1.js和CLPOF8h2.css实际原生删除3046666B；当前产物、复用缓存、必要回滚、最小成功／失败证据与历史宿主拒删对象保留。新测试进程与临时根已退出回收，未改已安装Fury、真实数据或系统代理。

本节关闭受支持Cookie／LocalStorage子任务，不关闭完整EW11／EW14。EW原26为12已验／7部分／7待办；EW08补记已支持管理旅程，Firefox完整分区／确定性重建、IndexedDB／CacheStorage生产集成、两核HTTP缓存、公共HTTP适配及整体交付仍沿原任务。PM原14仍11已验／3部分，AG原17仍17待办。源码按既有授权同步用户Fork，未发布PR／发行或执行真实安装。

## 2026-12-06 — EW11／14 IndexedDB and CacheStorage verified slice

Local专用storage接口与重复清理分支已原位替换为三种Storage／Kind，共用签名范围／当前权限／取消／读回。IndexedDB在真实第一方frame的隔离世界运行唯一内置只读脚本，稳定类型编码覆盖schema、键值、循环／二进制／Blob／Map／Set／Date／BigInt，未知／超限／忙不忽略；只读open碰到升级立即中止，超时／失败finally释放事务和数据库。CacheStorage协议分页含响应正文摘要，只清已确认的一个storage key和类型，明确不是HTTP网络缓存。产品新增两项默认未选，准确数据库／缓存组计数；失败写入即使读回为空仍待核对，非全绿。

只读计划改为分类型可取消后，复核发现读取后权限必须重新检查；已在领域末尾和IPC只读返回前补齐，增加最后读期间撤权测试。最终Agent527通过／2既有忽略；相同未变源码的Desktop62／Platform18／Server69／Shared153复用，总829通过，五包原始完整回归与最终Agent证据分别保留。

真实Windows和Linux158的A／B／C、同主机另一端口和实际OOPIF第三方分区已预置复杂数据库与离线响应。相同条数／长度的数据或正文变更拒绝旧计划；只清一种类型保留另一类型；清A后所有其他来源／分区原值保留。页面覆盖IDB不污染隔离读取、空预览零新建、删除和open竞态不建库、11MiB超限／升级阻塞／106响应分页／长预览取消与句柄释放均真实通过。Windows1280／900两主题／键盘、LinuxGTK原生输入／勾选／滚动／读回、真实PG团队管理权／撤权零写入／恢复权清理及Tauri回归通过。验证器初次误把peer既有第二个库当错误，现以真实清理前基线比较；GTK复合标签／滚动状态按实际控件修正，不改产品或跳过隔离。

团队初次深层自有测试目录中Blob写入UnknownError；改为较短ca/m和ca/o后同一复杂值、相同权限及原断言通过。只证明该夹具路径差异，不声称所有Windows长路径产品问题均修复；一次性后端诊断代码已删除。真实用户数据路径／系统设置未改。

最终Windows Agent／侧车6613a9cc5c5bd048、Desktopfdb8f456400a6f7a、Servera5c6197bd708646d；Linux Agent／侧车310dc3f565c7edeb、Desktop5bbb366f4985141e；前端DjaofxbA／OfN13rql。完整摘要与日志在dist-win/site-storage-artifacts.json及site-storage-*。旧Local专用符号归零，MBthbXdj与ZaxVFJ-D两JS原生删除5900472B；当前资源、复用缓存、必要回滚和失败证据保留。新测试根／进程已回收，历史宿主拒删对象不重试。

本节关闭Chromium双平台IndexedDB／CacheStorage产品子任务，不关闭Firefox、HTTP缓存或整体安装。EW原26仍12已验／7部分／7待办，PM原14仍11已验／3部分，AG原17仍17待办。源码沿main同步用户Fork custom/main，不发布PR／发行或更新真实安装。接续EW12精确HTTP缓存资格与集成。

## 2026-12-06 — EW12 HTTP-cache qualification exposes partition widening

沿原验证器新增--http-cache-qualify和私有X11同入口，只在自有夹具通过现有扩展安装／启动器加载MV3 worker，按实际ID连接，无网页消息入口。初始真实Windows／Linux158的A／B／C、兄弟子域、同主机不同端口测试通过，新renderer确认A增1、其他增0，不拿memory cache冒称磁盘命中。

加入实际OOPIF第三方上下文并确认非第一方storage key后，两平台都出现A增2而非合同要求增1，其他来源仍0。说明removeCache({origins:[A]})对URL精确，不对顶层站点分区精确；同一来源嵌在其他站点的缓存也被删。严格断言保留失败，未改预期成2、不删分区步骤，也未将候选扩展接入产品。先前较小矩阵PASS仅证明来源范围，不撤销加强后的隔离FAIL。

官方准确版本源码network_context.mojom:1190的ClearHttpCache仅时间＋ClearDataFilter，http_cache_data_remover.cc:43以origins／domains构建URL matcher，片段保存在site-http-cache-source.log；后续补充读取遇RemoteDisconnected即保留缺失，不声称完整源码均已读。真实浏览器证据及部分静态来源一致表明当前标准入口不满足原分区合同。

EW12改为资格部分完成，原EW26仍保留总数，现12已验／8部分／6待办；四类已交付站点存储能力不回退。用户待选保持严格隔离补现有内核接口，或显式选择同来源全部缓存分区；未答前原合同保留，维护者负责内核过滤／助手可信身份／真实回归。没有静默扩大删除、全环境回退、自动安装或假计数。验证器默认四类存储回归再跑通过，Ruff／语法／diff检查通过；失败资格也走原finally，双平台新根0，未复制或挂载236GB复用内核镜像。

## 2026-12-06 — EW13 first-party storage and graceful shutdown persistence

Firefox159的本地LocalStorage／IndexedDB已沿原签名清理领域实现，不扩大Cookie分区、团队或HTTP缓存能力。仅真实default userContext顶层页面，以origin＋页面代际＋完整内容核对，跨BiDi连接重新识别context；其他容器／第三方frame不参与删除。Windows／Linux真实A／B／C、不同端口、同源另一容器及第三方分区保留原值，清理、导航／内容变化拒绝、普通重开均通过。Windows1280／900明暗／键盘及LinuxGTK原生操作／独立读回通过。

同一IndexedDB脚本复用两核；原生结构化复制／类型标签／Map与Set原生遍历／字节数组原生Base64适配Firefox沙箱包装。实际File回归先以sc.unreadable失败，修复Blob／File类型分支后通过，DataView／File同长度变化均拒绝旧计划。自增对象仓库缺少完整key-generator信息时不清理；CacheStorage.open有创建竞态，尚未开放。空读零新建、11MiB拒绝、升级阻塞、预览取消、旧连接／句柄释放均有实测，不把资格脚本的直接缓存删除当成产品支持。

Linux正常重开出现清理后旧值恢复，原失败site-gecko-storage-linux-native-reopen.log保留。共享停止循环即使协议browser.close成功也立刻发送SIGHUP；Firefox被打断落盘，Windows未出现同一反例。只在协议关闭失败时保留原OS重试后，相同Linux闭环、实际GTK及Chromium双平台／Windows双核Cookie生命周期通过。没有增加固定延迟或直改浏览器文件；原10秒等待及终止告警保留。此原因以本次匹配内核／退出路径为边界，不把所有持久化问题归于信号。

最终真实PG／RLS／当前租约／权限撤销／Tauri及Chromium加密交接回归通过。候选Gecko团队用例真实得到core.teamUnsupported，移除不可达的成功分支，改为验证已安装真实内核仍在创建环境数据／浏览器前被限制；该观察不关闭AG01／AG02。Firefox完整Cookie分区、HTTP缓存和确定性身份恢复继续开放。

Windows Agent／侧车8bfd87de5452b6dc、Desktop a44e6b794a16edd7；Linux Agent／侧车8d41837ab60ab2df、Desktop4bf3f7c26dbe534b，前端DbNb6g9W／OfN13rql。完整source／artifact SHA和原始证据在dist-win/site-gecko-storage-artifacts.json。构建后仅IPC的cfg(test)资源收尾有变化，生产停止／存储源码不变，复用相符的实际用户流证据，不重建第二套环境。

本任务实际测试残留定位到5处固定PID目录、未等待SQLx关闭、忽略remove_dir_all错误的旧夹具。现复用既有TempDir、先关闭池、恢复FURY_HOME、异步清理且断言消失；IPC11项连续两次通过、最终Agent528通过／2项既有忽略，未变的另四包复用原完整回归，共830通过。核对退出PID118884／261892／85404后，15个仅含测试SQLite的旧根及无引用旧JS DjaofxbA已原生实际删除8530071字节；新5类根无残余。历史宿主拒删根、未知资源、复用缓存、当前产物和必要回滚保留，没有替代工具重试拒删对象。

EW13从待办转为部分，EW原26为12已验／9部分／5待办；PM原14为11已验／3部分，AG原17仍17待办。关掉的是本地第一方存储闭环、此次退出落盘缺陷及5处测试残留，不是所有Firefox／全局任务。当前安装、真实用户数据、系统代理和外部服务未改；按原授权提交并同步a5116107的custom/main，不创建PR或发行。

## 2026-12-06 — EW22 local workspace API with explicit Token ownership

复用原HTTP监听／Host与Origin防护／幂等／原生领域服务，接入分组、已运行focus、Cookie、活动与精确清理6类资源的9个method／path。Cookie／活动核心读取各仍1份，适配模块无SQL写入或独立浏览器执行器。原Tauri／IPC权限与团队租约不变；HTTP只作用于可核对的本地环境，不接收server参数或任意方法。8项显式scope不并入旧通配集合，默认3项只读不变；成员移动额外profiles:write，显式临时启动额外profiles:start。GET从不启动关闭环境，POST默认也不启动，临时操作只正常关闭自己创建的浏览器。

内部ApiAccess以Token摘要作为不同于桌面／团队的actor，不从JSON反序列化；原签名导入／导出／清理、活动快照与取消归属沿同一执行器绑定该actor。前置、写入边界、分步、读取返回重验Token到期／撤销／scope。正文与元数据分权，写操作不回正文；分组写入只返回请求影响的组／成员，不以仅写权泄漏其他组。实际忙读中撤销返回401，其他Token与桌面取消同UUID均无效；Token所有者取消成功，原数据库句柄可释放。

最终复核证实原Cookie列表游标没有actor绑定：相同环境不同context的聚焦测试失败，Linux HTTP复现跨Token200。原位将tags.context加入既有filter摘要后相同测试及Windows／Linux双核HTTP拒绝跨Token、原Token正常连续翻页通过。没有改Cookie身份键或复制读取路径。首次跨Token导出测试实际正确拒绝ce.changed，但HTTP仍映为422，已补409冲突映射；Firefox本Token完整导出原ce.lossy限制保持，测试按原来源合同证明拒绝，不删防护或冒称完整默认分区导出。

只读导出／活动／预览即使带Idempotency-Key也不写持久回执；不可逆命令／分组／focus沿既有Token＋key＋payload散列／进行中／冲突／回读。退出后直接检查真实api_idempotency表，Cookie值、导入源、完整URL及只读请求键均未落入响应存储；原加密写回执保留。真实API同源与不同站点存储／Cookie、精确读回、其他分区保留和普通关闭重开不因适配退化。

设置页原位按环境、网站／登录数据、代理、设备／任务分组，已选数量、各项默认关闭、正文／破坏写权明确。旧“完全权限”文案在中英文改为原API权限；Linux原生Token名称输入未被按名称找到，补显式无障碍名称后GTK真实输入／创建／独立SQLite和vault读回通过，未加测试专用输入。Windows1280／900双主题、Space键、创建／复制／隐藏／撤销、实际Token调用分组创建／重放／冲突／删除均通过，最终验证器核对已加载fVGvnX04而非只读源码。

Windows／Linux双核实际HTTP矩阵、两平台双核OS前台归属及最小化／重复切换、真实PG／当前租约／撤权／Tauri／加密交接回归通过。原Firefox团队启动仍提前core.teamUnsupported，未变成新API的后门能力。完整五包834通过／2既有忽略（Agent532／Desktop62／Platform18／Server69／Shared153），最终cursor修正后Agent532再通过；Ruff F、语法、Rustfmt、OpenAPI28path／204本地ref／10正反请求契约、文档链接／状态预算通过。

Windows Agent／侧车9d8d2e24081aabe4、Desktop d0f72eee84127794，Linux Agent／侧车a0d14c6f0388b3c6、Desktop feaa4347f35188dc；前端fVGvnX04／RE1YEHZr。dist-win/workspace-api-artifacts.json保存完整源／产物SHA、实际加载／用户流与必要失败证据。已确认当前无引用、归属本轮或上一交付片的4个JS／CSS实际原生删除8973963字节；新临时根／进程0。兼容缓存、必要回滚、当前产物及历史宿主拒删对象不动，没有通过另一工具重试拒删。

EW22的已支持领域API产品子任务完成，EW22整体保留部分：完整Firefox Cookie、精准网络缓存等原依赖仍开放；EW原26现12已验／10部分／4待办，PM原14仍11已验／3部分，AG原17仍17待办。原生9路由不冒称AdsPower14兼容入口，AG05的就绪基础适配与未满足领域依赖继续按原定义推进。没有更新实际用户安装、迁移真实数据库、改变系统代理、关闭用户浏览器或外部部署；源码依既有授权提交同步用户Fork，不创建PR或发行。

## 2026-12-06 — Original full native team handoff observation released

源码37a3a90已同步后，依据本轮两个内核／平台真实OS focus及常规团队原生正向证据，再执行一次原完整`verify-profile-metadata-team.py --cookie-lifecycle --desktop <最终Desktop> --handoff`。该次实际退出0，workspace-api-team-handoff.log含TEAM_NATIVE_HANDOFF、WORKSPACE_ACCOUNT_ORG_NATIVE及HEALTH_TEAM_TRANSPORT最终PASS。两原生客户端双向Cookie、独占锁、权限／会话撤销、密钥轮换后恢复、真实组权限控件及创建／移组／重排失败恢复、同WebView账号／组织A/B/A/B/A作用域隔离与恢复均通过。原前台／指针／DPI几何及实际点击检查保留，没有修改源码／验证器、跳过步骤或放松断言来制造通过，也未恢复旧AttachThreadInput实验。

旧原生前台子观察从等待改为该源／产物／宿主会话已验证；这不等于修补Windows全局前台策略，也不推断过去宿主失败的唯一原因。本轮只更新既有状态和验收记录，不重新构建相同源码，原历史失败保留。任务自有PG、进程和可写数据已退出回收，用户设置摘要不变。原EW26／PM14／AG17统计不因关闭此子观察再增加已完成数量；精确网络缓存、Firefox完整来源与身份恢复及实体／签名验收仍保持原条件。

## 2026-12-06 — AG05基础兼容接入复用领域，自动化权单独授予

沿PRODUCT_MATURITY§38.7/38.8实现基础8/14路由及原位连接体验，不复制执行器/组库存/凭据/缓存服务。兼容监听默认关闭且独立端口，共用原认证、请求限制、并发槽与持久幂等；旧字段保存保留新开关，双开启同端口明确报错。GET生命周期仍是写权限和显式key，原生/v1不从兼容监听开放。常规新自动化连接需profiles:automation，旧通配冻结；cdp=0不意味着可读取已有CDP/BiDi地址。真实验证先复现该地址泄露，再对正常响应/重放/active统一按权限剥离。start回执只绑定原run，不在已停止后重开；持久回执不存浏览器控制URL，Firefox不借兼容入口宣称Playwright。

最终双平台双核HTTP和真实协议、Windows完整原生控件通过；Linux选择器按AT-SPI真实role/Text/名称带值和组合框键盘提交修正，失败记录保留。连接检测只请求固定已保存loopback/status，no_proxy/禁重定向/限时限体积；输入Token仅内存且请求后清空，无效Token报错不绿。完整回归838通过/2既有忽略；最后HTTP29通过，原bundle警告不隐藏。

废弃Running.relay_port成员移除而不删除实际relay功能；新测试失败也先关闭原SQLite再传播panic。一个首次失败根212992B和一个自有过时JS2962018B的原生删除遭宿主拒绝，保留而不换工具重试，解除owner宿主/操作者；其余当前runtime scratch正常回收、原历史资源/可复用缓存/回滚保护不变。AG05完整验收仍缺原6路由，原EW/PM外部验收与其总量不变；提交同步自有origin/custom/main，不安装/迁移真实库/改系统代理/发PR或发行。

## 2026-12-06 — AG05最近使用只观测受权请求，不伪造从未使用

按PRODUCT_MATURITY§38.8.2补齐原连接管理的最近使用时间：原api_tokens增加nullable last_used_at，admitted-only并发CAS/60秒节流/时钟回退不覆盖，无路由/正文/浏览URL/Token明文日志，不创建请求追踪表。失败观测不改变受权请求结果；暂无记录包含旧版未知，界面不误称从未使用。迁移检查和新增列在原SQLite事务中，失败上报，不吞掉为成功；旧表/重复启动/只读失败保持原Token散列/权限，回退旧应用保留新列无需删库。

红测原metadata缺字段失败；旧HTTP scoped-token测试在panic遗留3文件523056B，现同一测试在catch_unwind后关闭SQLx再传播原错误。原生删除该首次根fury-http-api-scoped-token-01a24b7c-1576-7a12-a432-d7d3aa75edfa被宿主拒绝，保留原位不换工具重试，owner宿主/操作者解除原请求。此前被拒的212992B根/BVkj资产和随后被替换的Bol资产同样保持明确待清理，兼容缓存/回滚保护；后续实时fixture消费者及根均正常回收。

最终源码全套840通过（Agent538/Desktop62/Platform18/Server69/Shared153，2既有忽略）；两平台Chromium158/Camoufox159真实HTTP/协议/重开记录、最终Windows WebView/GTK普通控件刷新重开last-use、无效Token错误/秘密清空/明暗两尺寸通过。产物WinAgent5b4d45b5e966/LinuxAgentde522ebedb68、WinDesktop6f2098923309/LinuxDesktopefb9e8aea498，frontendDqegpJoc/CI6oyveR；最小证据及源码摘要在dist-win/compatibility-api-last-use-artifacts.json。原AG05六路由、EW26/PM14和实体/供应商/签名等外部验收继续保持；源码提交同步用户Fork，不更新真实安装、用户库/系统代理，不发PR/发行。


## 2026-12-06 — AG05 native batch Trash and restore-error recovery

POST /api/v1/user/delete继续原14操作合同：1–100唯一有效本地ID、profiles:write/幂等头、未知字段/查询/普通或转义重复JSON字段整请求拒绝；适配器复用当前ETag与原ProfileDelete，不直写库/目录、强停或purge。逐项deleted/locked/failed/results/state如实返回，code0不是全项成功。每项提交间共享ApiAccess重检撤销/过期/文件Token轮换；旧通配沿冻结白名单，不新增Cookie/组/自动化权限。旧工作台专用检查名原位替换为require_api_access，无平行权限实现。重放保持原回执，恢复环境不被旧key再次删除。

实际恢复失败发现原Trash按钮异常后busy未释放；改原组件try/catch/finally，15语言显示数据保留/重试/重开核对，不暴露意外SQL诊断，已知权限翻译保留。真SQLite触发器先红后绿；Windows实际WebView和Linux实际GTK键盘失败/再试/恢复读回与旧HTTP回放均PASS。GTK按真实Atspi.Table cell定位，不依赖不存在的TABLE_ROW祖先；普通按钮/原数据/权限断言未放宽。

Windows/Linux真实Chromium158和Camoufox159的409/200/404逐项结果、运行run/进程保留、独立数据库/文件/Trash恢复、撤销后剩余项保留、并发/重放/协议/秘密不入回执通过。完整workspace859PASS/2既有ignored，其中Agent543/Desktop62/Detect14/Platform18/Server69/Shared153；原五包845，现有Detect14不算新增测试。前端/语法/Ruff/sidecar/format/diffPASS。最终证明分层绑定compatibility-delete-artifacts.json与Windows/Linux runtime/native-product日志，不把编译或HTTP200单独当业务完成。

验证恢复了原构建合同而非增加实现：Linux默认stable1.92不满足锁定Rust1.94，改用已有1.100；桌面build会用暂存sidecar覆盖相邻Agent，必须先已有sidecar脚本并核对SHA；直接debug不带tauri/custom-protocol会开devURL。错误尝试保留，最终使用嵌入资产CtHkgb1k/CI6oyveR且Agent/侧车一致。

私有运行根/进程成功及失败均回收，源码无新TODO或遗弃实现。2新自有过时JS ukRQM9ae2963006B/CeiV13Pv2964642B总5927648B的原生Remove-Item在执行前被宿主blocked by policy；原位保留，不换工具/移动/重复删除。owner宿主/操作者解除原请求；历史拒删/真实用户/缓存/回滚保持。AG05原14接口已支持9，原5接口和其它父验收继续；PM14=11已验/3部分，EW26=12已验/10部分/4待办，AG17=0已验/1部分/16待办。只交源码/验证产物并同步自有Fork，不更新真实安装、不迁移真实库/改系统代理/外部部署/创建PR或发行。


## 2026-12-07 — AG05 atomic create/update and native account keyboard recovery

兼容POST user/create和user/update沿原14操作合同，profiles:write/幂等，update当前If-Match；credentials:write新授权默认关/旧通配拒绝，代理/归组各需原独立权限。普通与兼容保存原位共用Agent校验/锁及Store一事务helpers，无HTTP SQL或第二份凭据库存；用户名/邮箱写普通Account/Email行，原手工额外记录/未填字段保留，秘密vault封装，TOTP原归一化。私有请求摘要用同vault域分离HMAC，不存原正文/秘密/普通密码散列，重启回放不复活/重写。raw_sql用于反复DDL故障注入避免缓存CREATE/DROP触发器的陈旧执行，真实schema读回确认清除，不换成mock。

先红后绿实际SQLite代理/环境/邮箱故障、非法TOTP/组、回滚、无钥/错钥密文保留、严格body/别名/权限、并发同key、原API和分组/备份/团队回归。Win/Linux实际158/159HTTP创建/分组/登录/认证代理前置链、运行期改代理拒绝、停机换代理重新实际启动、明确直连、原指纹/旧代理保留、重启私有回执均PASS。最终原生设置普通键盘授权/创建Token，原账号页read/edit，接口密码-only写后重开读回同一记录，默认遮罩/回复无秘密。

实际保存登录卸载焦点控件后body成为activeElement导致Escape失败；红测证实后原Logins返回原编辑/添加按钮，保存及取消后普通键盘Escape均可关闭，最终两平台无测试搬焦点掩盖。视觉发现无host目录时自动抽Android；普通桌面新建已排手机，catalogue::pick_weighted_on原位排手机作为缺host回落，手动目录和pick_weighted不改、跨OS警告仍在；先红/后绿权重/稳定性/采样回归，Linux原生画像缺口未虚报完成。

全workspace865PASS/2既有ignored（548/62/14/18/69/154），前端/语法/Ruff/sidecar/format/diffPASS。最终Agent/侧车同哈希，内嵌桌面BE8NJzEP/CI6oyveR真实加载，证明与所有失败保存在compatibility-write-artifacts.json和四qualified日志。私有scratch/进程退出回收，新增CMNzkKsv.js2966444B原生删除在执行前被宿主拒绝；原位保留不换工具/移动/重试。owner宿主/操作者解除原请求；真实数据/已安装/系统代理/回滚/共享缓存保护。AG05原14现11就绪，另3接口仍待原领域，原PM/EW/AG计数不变；提交同步自有origin/custom/main，无PR/发行/外部部署。


## 2026-12-07 AG06 可信脚本与运行所有权

沿PRODUCT_MATURITY§38.9，将JS／Python作为原Graph可选script，不复制库／版本／
任务／取消／记录。代码按当前用户权限执行，非OS沙箱；本地Chromium先交付，
团队和Firefox资格未扩大。信任绑定完整Graph、source、真实解释器path／SHA／
version和递增revision，修改能力失效、旧claim不因重新信任复活。凭据显式输入
并整体隐藏该次日志／结果，原vault／任务密钥不注入；脚本自建HTTP客户端与
环境浏览器代理的区别已明确。Runtime不自动下载安装依赖。

真实QA修正：原Tauri sidecar覆盖新Agent导致身份漂移，验收先同步字节再构建
并核验三方；Node exit前显式flush，Python -I用-X utf8；连接Reader跨select取消
保留半帧；管道背压3秒上限和原时限／撤销轮询，worker先清树再给终态；浏览器
RPC输入断开后排空固定错误，不把EPIPE覆盖worker真实诊断。Win/Linux各100个
未读12KiB回复＋CPU循环取消／超时、detached树、真实Agent崩溃／重启无重放
通过。Undo最后一项使焦点丢到body已修正；900窗信任栏紧凑并保留实际代码。

871workspace测试／2既有ignore、两平台15workflow和真实RPA／native旅程证据
见dist-win/script-artifacts.json。原PM14/EW26计数保留；AG06单项完成不关闭
AG07文件交换／恢复、AG08完整触发和独立Firefox／外部验收。仅源码＋隔离验证，
无真实安装／用户库／系统代理或外部部署。

清理：私有测试根／进程生产者finally回收；背压红样本残留的3个已消失私有
namespace进程经TMPDIR／可执行路径／UID／starttick／cmdline摘要匹配后回收，
后续finally补齐同样的精确reap。兼容缓存／用户进程／回滚保护。原生删除被
宿主拒绝的新scratch为desktop/dist/assets下BFh_OBTA／zZiuyV7B／DsAkuZXX
共3文件6066427B；该已拒绝assets根不再重复请求，后续BngUXn5D／BlIYqjvB
共5953801B亦保留；tools/__pycache__/verify-scripts.cpython-311.pyc56233B和
agent/src/workflow/script/__pycache__/python.cpython-311.pyc4289B原生删除同样
被拒绝。无替代工具／搬移重试。拥有者宿主／操作员释放原请求；Git干净不代表
这些忽略产物已删除。中间uZbQGlRl.js2977297B与B5EaktWF.css113465B仍在
相同拒绝根，沿同一等待保留。


## 2026-12-07 AG07 文件交换不迁移本机信任

按PRODUCT_MATURITY§38.10原合同推进AG07.1／2。原Graph／加密Document新增
source文件名和SHA元信息，交换JSON严格只含便携内容；导入永远新草稿、
未信任且关闭凭据能力，不迁移ID／任务／凭据绑定／信任／解释器路径。
导出使用原OS chooser和private_file，选择路径后复核保存版本；并发更新不
写出过时定义，失败提示留在当前对话框，允许正常重试。源码导出明确不含
输入输出合同；无代码执行或环境启动副作用。AG07.3恢复仍是独立未完验收。

新真实文件流程发现：导入保存按钮失效导致焦点移至body，已将原Undo焦点
恢复复用于所有原编辑器命令；输出字段small帮助文字污染可访问名称，已
明确输入aria-label。Windows OpenFileDialog的filename是Edit1148，与旧
Cookie Save不同，且该控件不支持ValuePattern；测试用同一父进程／窗口
控件WM_SETTEXT＋独立WM_GETTEXT核验真实OS路径；Cookie同用该实际
控件路径读回。旧物理SendInput受宿主前台限制的失败保留，不将控制消息
核验描述为物理键盘证据；应用内编辑／Tab／Escape键盘另有实测。删除
失去调用的焦点／键盘注入helper，不留并行两套路径。
GTK chooser是独立同PID窗口，键盘helper新增可选title精确定位，原调用
默认不变；原生Gtk.Entry报告text角色而非WebKit entry。验收不是以
修改DOM代替真实文件选择、读取或写入。


AG07生成的6个过渡assets（CUNPBftK／s1xNbb9Z／BiXVrAX5／jBpOergx／
BWD9Wibd JS及CybPdUBw CSS）合计15026116B位于此前宿主已拒绝删除的同一
assets根，未重复请求或改工具搬移；源码不跟踪这些文件，当前入口不引用。
最终BlHBJ5lI／B0t10Ako为交付／验证产物，不把其删除。


Cookie扩展回归已用同一原生控件文件读回通过；没有放宽原Cookie数据／范围／
脱敏／无改动断言。删除helper无调用的物理SendInput部分后，同一辅助脚本
从79行缩至65行；所验证的是系统控件输入而非物理键击。GTK窗口选择补充
实际IsViewable过滤，关闭后的同PID大chooser也不应接收键盘，不能只靠
几何尺寸排除unmapped leader；原窗口PID／title／进程所有权检查保留。

## 2026-12-07 AG07.3 恢复点与原生回归修正

- 恢复缓冲沿原加密Library，最多20份；不静默过期删除、不形成正式流程、无自动信任或运行。文档与缓冲双CAS、保存原子消费、晚到更新报不存在；原流程改／删恢复为独立副本。恢复旧代码不改变已接受快照，仍服从原撤权规则。
- 原生Windows文件交换主流程通过后，`script-minimum-dark`关闭编辑器焦点断言变红：closeEditor的全库loading刷新销毁了原表格按钮，focus恢复后又被移除。已改为保留表格的静默数据刷新；保留原Escape／焦点断言，最终产物重验。
- Linux `--recovery-only`第一轮新建JS崩溃恢复实际成功，已有版本恢复卡在验收器：WebKit将原生summary暴露为UNKNOWN而非button。按实际可访问节点focus＋Enter展开；不修改产品语义、不用跳过历史或点击其他控件代替。
- 恢复配额错误仅提示清理会把用户困在编辑器；补用原对话框／列表／确认控件的管理面板，保护当前会话，关闭后重试。最终配额验收使用普通管理控件完成清理，不用后台API代替用户解除阻塞。
- Windows恢复重验曾在trace已complete后立即断言farm历史done而变红；runner先保存完成trace，再返回farm执行收尾，属于两个独立持久化阶段。验收器改为有界等待同一run的实际终态，仍要求done并核对已接受定义，不把trace成功直接当作任务已落终态。
- 自动恢复点不携带整库flows／versions回前端，只返回当前恢复点；慢写入时将排队的自动保存合并为最新内容。原库仍是单一加密原子值；不为优化再建明文或平行库。队列验证明确First／Middle／Latest只写First＋Latest，取消／提交仍有序。
- Linux恢复流程已实测四次强制退出及旧版本闭环；边界验收器还修正了实际英文错误文本匹配，并在另存成功后等待Close可用且定位焦点再按Escape，避免在保存锁仍生效或焦点尚在已退出确认框时发键。保留真正退出、输入和原流程不变的断言。
- AG07原父项完整恢复验收通过（PRODUCT_MATURITY §38.10.3）；计数从AG17=1／2／14变为2／1／14。原PM14=11／3、EW26=12／10／4保持不变。实际SQLite失败测试在私有库建触发器并finally删除，不触碰真实数据。
- AG07.3三个过渡JS assets C-hU9hwh／BByYdKIg／Bcdv4HAT共8983321B，原已拒删bytecode verify-scripts.cpython-311.pyc现87721B；同一已拒删根原位保留、不换工具／搬移／重试。最终DexICPGQ／eI34lSx7为当前验证产物，缓存和回滚保留。
- 源码提交d521543已推送用户官方Fork的custom/main；GitHub git/ref查询遇unexpected EOF，改用git ls-remote独立读回远端d521543d81039b67d10ef55f78e7616d62dd73d2，与本地一致。官方upstream push禁用、Fork Actions仍disabled；未发行或覆盖安装。
- 新AG07私有Windows测试根／WebView与Linux测试根／环境namespace进程实际均为0；保留最终证据、兼容缓存和已有回滚。最终运行产物及前端hash已绑定dist-win/workflow-recovery-artifacts.json。

## 2026-12-07 AG08 原调度器与浏览器借用

- interval在原Spec／Sessions预排1–100个固定时刻，复用原claim／history／executor；错过／忙碌记为跳过，恢复只保留未来，不堆积补跑。未新增依赖、脚本库存或第二调度器。
- on_open只在明确profile.launch成功后发事件，内部任务launch抑制；原Running.run_id随机代际绑定借用。结束路径统一release_task_browser，借用只释放同一代task_run，不stop用户浏览器；未请求CDP的原启动响应不返回内部连接字段。失效信任暂停后项，旧发布／任务快照不被替换。
- 新红测试5项证实原Spec会忽略未知trigger而退回daily，固定时刻／防重入／离线规则原先未实现；原位实现后模型通过。已存trigger的数量／local targets／generation形态另行验证，损坏文件保留原字节且不派发。历史裁剪统一到Farm::trim_history，移除重复循环。
- Windows两语言间隔两轮与打开触发、取消／超时保留原浏览器已通过实际运行；Linux首次间隔等待超时没有充分根因证据，增加状态／错误码最小诊断后原断言通过，不将这次未知异常归因为产品已修复。最终产物将继续完成同一实际矩阵。
- Linux原生验收器先误点同名侧栏Tasks而未切工作区标签，再把任务行aria-pressed的toggle当普通button；分别按同一实际控件的末个Tasks和toggle角色定位。未放宽两轮浏览器结果／状态落库断言；不将控件定位失败说成产品执行故障。
- 最终运行矩阵增加实际用户关闭／重新打开：旧任务在旧连接失败，替代浏览器PID／代际仍存活，未接管新代；两平台Agent实际kill后标中断并暂停，恢复本身不重放，只新打开才产生后续事件。
- 完整备份的新增验证最初把restore目标放在活跃源home内，原保护返回backup.directoryInvalid；改为独立的task-owned恢复根，保留原目录保护。最终两平台加密备份／恢复两类trigger、固定Invocation／Sessions完全一致且全部暂停，测试根退出清理。
- GTK视觉验收在窗口改尺寸后发Escape曾留在combo弹层，后按同一Opening events输入定位焦点再发键；没有取消确认就不算退出。截图在resize后重新焦点与Tab使视口完成滚动，再覆盖同一路径，不积累重复图片。
- AG08原父项完整验收通过，见PRODUCT_MATURITY §38.11.4。AG17计数由2／1／14变为3／1／13；PM／EW原总数不变。source／实际产物身份／真实用户旅程分别取证，不把unit或health成功当运行完成。
- AG08过渡assets BfjpFP6v／M9bTbk_4／Cq6nde-P共9009907B，处于历史宿主拒删assets根；原位保留，不换工具／搬移／重试。最终D90FcKky／eI34lSx7为当前验证入口；缓存与原回滚保留。Windows私有测试根／WebView和Linux namespace进程实际均为0。
## 2026-12-07 — Local MCP regression, diagnostics and workflow scheduling

- Continue AG09 in the original stdio server and desktop AI assistants page;
  retain the 19 existing names and add four narrow workflow adapters. No new
  listener, cloud dependency, model account or second task runner is introduced.
- A tool's advertised argument bounds are its runtime bounds. Wrong types,
  negative/out-of-range values, unknown fields and blank task identifiers fail
  before dispatch; they are not coerced into a different real operation.
- Password/current-password/new-password/one-time-code input values are excluded
  from page labels. This is not a claim that arbitrary visible site text or
  user-requested screenshots contain no sensitive content.
- The MCP catalog never uploads/publishes source or grants script trust. Workflow
  scheduling accepts published versions and explicit consent, omits secret-input
  and credential-using scripts, and reuses original pinned Invocation/request-id
  acceptance. Task status returns bounded metadata, not source/input/log/output.
- Task-control optimistic revision checks execute under the original farm mutex;
  old callers without an expected revision retain their existing contract.
- The desktop connection check uses actual stdio initialize/catalog/ping/status,
  a bounded process lifetime and secret-free failure copy. It does not launch a
  browser, call a model or edit client configurations. Codex registration is a
  copyable native CLI command; verification uses an isolated CODEX_HOME.
- Invalid JSON MCP configuration structures stay untouched, including valid JSON
  arrays or malformed mcpServers values; the old silent replacement is removed.
  Removing a configuration entry is not live-process permission revocation.
- Full AG09 remains partial until its original Firefox, tabs/forms/upload,
  network/console/trace and per-connector authority criteria are observed.
- The host rejected the original native deletion of this task's superseded
  `dist-win/mcp-legacy-windows-red.log` (703 bytes) and `mcp-typescript.log`
  (8,100 bytes). Both stay in place under host/operator ownership of release;
  no alternate tool, move or repeated deletion is attempted. Security red-case
  evidence, actual build/runtime evidence and shared caches remain protected.
- Delivery incident: the existing fixed 127.0.0.1:10808 proxy timed out and
  command-only direct Git HTTPS failed on github.com:443. Direct api.github.com
  remained available; the cached account had push access to the confirmed
  official Fork. The task-owned hanging transport was stopped after exact
  PID/creation-time/command checks; no system proxy or v2ray setting changed.
  Official Git data API creation produced the exact local tree
  `6c88478689b8429eb9b5184788b152edfc1dc60f` and implementation commit
  `4d69b54e240ae51c8d383d642ae1e245cfae1fc5`; only then was custom/main advanced
  with force=false and independently read back. Existing tracking metadata was
  updated after that real observation. This is a source-sync transport recovery,
  not permission for browser routes to fall back to direct access.

## 2026-12-07 AG16 嵌套业务组与原生布局边界

- 项目仍是权限域；组树最多五层，parent 必须同项目／组织，整棵子树参与循环和深度校验。移动仅改变父组和同级顺序；旧客户端重命名不携带 parent，更不清空它。删除只解除直接成员，直接子组升顶级，子树与数据保留。沿原 SQLite／PG 适配器和 CAS，不新增组 ACL 或第二组库。
- PostgreSQL 0028 保持 FORCE RLS，原位新增同域 FK／深度保护；DDL 回滚先要求所有 parent 为空。事务回滚、旧字段读写和 SQLite 真实旧平面库升级均通过。外部团队库迁移仍是独立交付，没有对真实库执行 DDL。
- 新树复用单一 depth-first 投影，导航／表格／路径选择器共用同级排序，已移除原跨层全局排序与旧平面选项，并删除无调用 section.depth。个人 treeCollapsed 与表格分段折叠、共享 rank 分开，移动不改变权限或环境身份。
- 原生截图揭示 Grid 默认自动最小行导致窗口被树撑高：Windows 实际 scrollY416／mainTop-416。新增不放宽的布局断言先红；原位限制 grid 行及 sidebar/main min-height 后，900／1280 明暗和键盘全部通过，标题主面板不再随侧栏滚出视口。
- GTK 重复名称拒绝已实际发生，截图可读但 AT-SPI 原无名 alert 丢失文本。增加明确 aria-label 后，同一文本断言通过；未跳过错误或用 API 成功代替。控件输入／原生键盘、错误恢复、关闭重开、同级排序和加密独立恢复最终均通过。
- Linux 调用首次使用默认 rustc1.92.0，低于项目1.94；沿现有已安装1.100.0修正。另一轮直接 Cargo build 误带 devUrl，窗口实报 localhost refused；使用嵌入前端配置重建后真实 GTK 主流程通过。未创建额外源码树、工具链或新服务。
- 原分组回归新增显式“读取最新分组并复核”步骤，保留原草稿／并发失败断言；单纯刷新不再暗中承认过时树目标。100组／10k环境、虚拟焦点、拖动／键盘／撤销／重启通过。MCP原19＋4与11兼容路由实际回归，未扩大Cookie、团队、Firefox或上传权限。
- AG16完整原父项关闭，AG17原总数变为4 verified／2 partial／11 pending；EW26和PM14计数不变。最终前端BZj6rwzZ／D5augzgU；898 Rust通过、0失败、2原ignored。最小证据与摘要沿PRODUCT_MATURITY §38.13.1，安装与真实用户数据未改。
- 两平台新测试根／Agent／WebView／GTK／私有X11进程在成功和失败后均回收。过渡assets index-B0f9lKDw.js3013859B、index-C32FVN35.css114792B、index-CNUlz_KQ.js3013590B，共6142241B处于历史宿主拒删的同一desktop/dist/assets根，原位保留、不重复请求或换工具。当前入口、最小错误证据、缓存和原回滚保持。
- AG16源码提交 `b50b354198566a33d0ab67374712b066086eb0a1` 已推送用户官方Fork的 `custom/main`，独立 `git ls-remote` 精确一致；Fork Actions明确为false，官方upstream push仍禁用。本次最终Agent／sidecar Win `76e321af…`、Linux `b1aba35c…` 一致，新产物再次通过原生树／恢复和MCP原19＋4。原生／MCP私有根独立盘点两平台0；交付文档单独收口，不发行、安装或迁移真实服务。

## 2026-12-07 AG09 多标签的原生协议边界

- 原生 Camoufox159 同一 run／同一 about:blank 连续两次独立 BiDi session.new 实测返回不同 context UUID；`mcp-tabs-bidi-context-red.log` 保留证据。MCP选中标签必须沿本次 Running 持有的同一原生会话，旧“每次连接取第一个context”路径删除；Cookie／其他独立消费者仍使用独立Client并结束自己会话，不扩大团队或Cookie权限。
- 同一红案的即席探针只执行了Agent.stop，没有正常停止已打开的Firefox，遗留 `%TEMP%/fury-tab-bidi-k_2es_b2` 及8个严格路径匹配进程。已盘点95files／43939864B；本次原生PowerShell“逐PID创建时间／命令复核后关闭并删除精确临时根”的请求被宿主策略拒绝，整个请求未执行。原位保留，不以另一工具、拆分或重试绕过；释放者为host/operator，条件是放行原始清理请求。后续正式验收器已先逐环境正常stop，再回收link／私有根，失败亦保留最小日志。

- 进一步真实运行证实Camoufox159在已有活跃BiDi会话时对第二个session.new返回session not created。原Client已原位改为每endpoint弱引用注册的共享连接，Running持有页上下文租约；Cookie／health等通过同一Client借用，最后消费者才session.end，不建立第二套协议或丢弃原导入导出逻辑。实际Windows标签后Cookie服务读回通过；网页自己的关闭按钮用于独立关闭观察，不绕过单会话限制。

- 最终四组合真实标签验收通过，包括加载失败的创建回执重试。关闭确认与真实target消失分开等待，避免CDP已接受关闭但目标尚未销毁时下一次列表误判；显式读/截图不暗改已选标签。原HTTP11路由双核、MCP原19＋4、原生27工具提示及904 Rust回归通过。原始scope不增加“全功能MCP完成”计数，AG09仍partial。
- 最终正式MCP私有根Windows0；Linux的原生/stdio/私有X11由真实验收器回收。早期宿主保留探针最终只读盘点为95文件43939864B及7进程（其中1先前进程自然退出），原拒绝未被绕过。前端过渡BZj6rwzZ.js3013624B仍处于已拒删assets根；当前BRZFQY1A/D5augzgU及最小红案/最终证据保留。用户环境、系统代理、真实安装和外部服务无变化。

## 2026-12-07 AG09 表单与文件授权边界

- 用户确认文件上传采用桌面原生选择、短时单次授权，只给助手编号，不开放任意本机路径。执行合同沿 PRODUCT_MATURITY §38.12.4；原上传验收保留，不以规格完成冒充实现。
- 表单真实HTTP回执暴露普通HTTP代理头重写多输出CRLF：原测试明确观察请求头终止后还有额外CRLF，浏览器JSON POST因此缺末两字节。原位在空行停止，保留真实JSON／二进制／chunked穿过Relay的精确字节回归；没有改本机网络隔离、前置代理或供应商账户。
- Camoufox159的敏感输入自动填充属性观察与Chromium有差异，单用autocomplete DOM属性的旧读页路径泄漏本地合成fixture值。原位分类同时读取原始autocomplete属性，保持密码／OTP／支付字段的标签零值与新表单权限隔离；四组合独立验收保留该断言，不为Firefox删除它。

- 一次性上传实际实现只在原桌面chooser后创建授权；MCP只消费编号。单文件20 MiB、5分钟、每run20回执，精确run/tab/同document真实节点；普通新read不使授权失效。为防源路径在确认后变化，私有owner-only快照只建一份，消费前复核源摘要；原文件从不修改。未用快照定时器独立释放，已消费快照保留到浏览器run结束，不因管理窗口离开就破坏网页延迟读取。
- run-local状态原本按操作clone，故上传回执与快照消费位需Arc共享；本地取消等待者后也保留“已消费／结果未知”，不因clone被丢而产生第二次文件事件。同UUID不同授权冲突，原tab关闭后仍可核对原消费回执；无权／路径／跨run／撤销／过期不产生新选入。真实300秒到期在Windows与Linux均验证未发后续请求也回收字节。
- 原生Windows验收曾停在WebView2剪贴板读取许可，不是文件选择失败：实际OS cancel／file choice均成功，读取剪贴板时等待。只在独立fixture WebView授予读写权限，结束还原文本并清除权限后，实际复制授权码／MCP消费／状态／撤销通过；操作者浏览器配置未修改。GTK只读状态轮询遇到profile.operationBusy按有界只读重试，不自动重试任何写。
- 最终旧type回归独立CDP观察到目标框value为空、activeElement无id而document.hasFocus为true：鼠标输入回执并不证明该字段已获焦。旧type原位在点击前保存隔离世界中的真实节点，点击后复核同document／同节点／可编辑并focus，然后再发原native typing；失效则不发文本。保留原失败及相同目标独立值读回断言，不放宽新表单、文件或登录权限。
- 最终源码工程914 Rust通过、0失败、2原ignored；上传／表单／旧19＋脚本4／标签4的Windows与Linux实际回归、29工具原生检测、11兼容路由保持通过。两平台正式MCP私有根及上传快照目录读盘点均0。历史拒删探针只读复核仍95文件／7进程，因它仍运行，字节增长为43,964,261；未尝试关闭／删除／换工具，释放者仍为host/operator。新过渡前端88QERer3.js3014529B、HdLL1aZi.js3025514B、CIe_Fc9v.js3025610B均留在原宿主保护assets根，当前CJXo8hjS/COL6YlfR正常使用。
- 普通表单／HTTP请求体修复提交bb6513a1ba1142fb590cc25498c3031ed955ae59；一次性上传／原输入焦点修复cb277a7e3931c53143a795f4a1d3491fbc9d2773均已推送a5116107官方Fork的custom/main，独立ls-remote确认一致。实际GitHub fork.parent=furyteamtop/fury-antidetect-browser、Actions=false、上游push禁用；PiBrowse原目录干净未改。最终Agent/sidecar Win cce2e676…与Linux b427d18c…精确一致，原生最终29工具检测通过。只交付源码与隔离验证产物，不发行／安装／触及真实会话；全局原AG09等未完父项不因这两个分支关单。


## 2026-12-08 — CLI runtime evidence and Tauri artifact ownership

- CLI exit follow-up was validated in actual Windows/Linux Chromium: five
  cases each read timezone, language/UI locale and explicit/inferred coordinates,
  plus real page traffic through the same local authenticated proxy. Missing
  facts use warned defaults; checker URLs and provider text stay out of logs.
- A repeated Windows run reproduced a real artifact regression: Tauri2.7.4
  replaced target/debug/fury-agent.exe with the old cce2e676 sidecar after the
  workspace test. The old Berlin result and SHA remain in cli-launch-sidecar-red.log.
  Rust build now suppresses only its own externalBin copy via process-local
  config; the packaging config, signed sidecar and installed MCP path remain
  stable. No snapshot/restore race, duplicate executable name or cache reset.
  Dev staging builds debug explicitly; release staging stays release.
- Actual full workspace: 922 passed, 0 failed, 2 old ignored. Win Cargo SHA
  072090ac and Linux release SHA0e7c8d7b each survive desktop/workspace builds;
  real CLI journeys pass afterwards. Linux uses installed Rust1.100 per-command
  instead of default1.92, plus the existing private display/keyring lifecycle;
  no global toolchain change or new Python environment was required.
- Original PM14/EW26/AG17 counts and all provider/physical-device/signing/
  independent-restore waits remain. Source and isolated checks only; no install,
  external service migration, user profile or OS-proxy changes. Historical
  host-rejected probe/assets were neither deleted nor retried.


## 2026-12-08 — EW12 first-party cache source qualification

- Reused the original 236 GB ext4 image at Chromium 158.0.8127.89, HEAD1de57fa;
  no checkout, source clone or duplicated runtime package. Maintained patch0201
  requires explicit HTTP(S)-origin/cache-only firstPartyOnly and checks the
  exact known credential/upload-key format plus matching top-frame/frame sites.
  Unknown keys, third-party, shared/unpartitioned and non-general partitions stay.
- Default cache deletion and Cookie behavior remain unchanged. The narrow path
  avoids cross-partition QUIC/No-Vary-Search cleanup and logical invalidation.
  Its own NetworkContext callback alone completes the extension operation; it
  does not subscribe to unrelated general-remover completion notifications.
- Four production objects compiled in the actual cached Chromium build, plus
  the typed partition-regression object. Final strict-key/unit-object compile
  completed42 actions; extension completion isolation compiled132 actions.
  Original139-action compile and final logs remain in dist-win/site-http-cache-*.
  These are compilation checks, not executed native unit tests or cache-hit proof.
- Ten source files were precisely reverted and patch reapplication checked;
  owned mountpoints and edit script reclaimed, shared compatible caches kept.
  Existing Windows core actually rejects firstPartyOnly without deleting data.
  Full chrome preview needs15964 actions. Complete Linux/Windows rebuild,
  original third-party HTTP-hit assertion, trusted helper and product integration
  remain original EW12 work; no production HTTP cache option was enabled.


## 2026-12-08 — One bounded checker reader and secret-free launch failures

- A real TCP test proved launch accepted a valid-IP JSON larger than64KiB.
  Existing front/import bounded loops did not cover launch/diagnosis. Replaced
  all four call sites with geoip::read_response, including advertised length,
  chunked/close-delimited overflow and interrupted-body behavior. Exact64KiB
  still works; provider extraction retains its distinct512KiB bound.
- Launch failures project only stable codes, never raw checker URL/provider
  text/MMDB paths. HTTP send errors strip the URL. Failed lookups never call
  record_exit: real stopped/restarted environments retain confirmed SG facts
  even when a later checker claims DE in an oversized reply or has no IP.
- Actual928 workspace tests pass,0fail/2oldignored. Windows/Linux each6CLI and
  3managed journeys pass with actual browser and saved-fact readback, normal
  close/reopen and process/data cleanup. Original Windows front-only/two-hop,
  remote DNS, protocol/diagnose/rotation, startup and running-proxy safeguards
  remain green. Original red evidence kept; no live provider or user data used.
- Duplicate front/import body loops and unreferenced LOCK_HEARTBEAT removed.
  Full core build is independent and still owned by its live handle; original
  parent acceptance/totals remain unchanged, no installation was performed.

## 2026-12-08 — Preserve installed extensions on rejected updates

- Existing CRX/staged installers removed the installed directory before parsing
  and copying; real failing tests proved invalid JSON overwrote the old manifest
  and missing staged files erased the original. The hand ZIP parser also panicked
  on a central-directory offset of 0xffffffff. Original red evidence retained.
- Replaced the parser in place with the already locked zip9.5.0, bounded/CRC
  extraction and same-volume validate-then-publish. CRX and directory candidates
  share publication and restoration; failed restoration retains its original.
  Owned TempDir now releases failed staging, test roots and publication candidates.
- Runtime install/remove hold the original running lock and reject open profiles.
  Real external launch exposed App's stale extFor snapshot: the modal now takes
  the current profile list, verified without closing/reopening the dialog.
- Actual workspace936 pass/0 fail/2 old ignored. Actual Windows/Linux158 reject
  16 bad ZIP/CRX inputs each without Agent loss, preserve installed ID/files and
  actual extension storage, and complete valid ZIP/CRX/directory replacements.
  Native WebView/GTK normal and external start/stop, 900/1280 and light/dark pass.
- Linux verification's first absent endpoint was a fatal Chromium AF_UNIX path
  overflow in deeply nested task TMPDIR, not an extension-load failure; shortening
  only the owned fixture prefix fixes the original real endpoint/assertions.
  GTK pressed theme controls are TOGGLE_BUTTON; accessibility state cache is
  cleared before refreshed enabled-state reads. No injected UI state or sleeps.
- Original full-core build hit a generated-header I/O error; read-only fsck exit0
  and actual file hash/read passed. Original image/cache reused with j3/l4 and a
  bounded wrapper owning runtime qualification, patch reversal and unmount.
  Kernel acceptance/totals stay open; no real user installation/data was changed.

- Final extension-package edge check reproduced an exact duplicate being silently
  collapsed by zip9.5.0's name map. The existing parser now calls that library's
  header-consistency validator before writes, preserving the declared duplicate
  and local/central-header contract. Original red retained; no second ZIP parser.
  Actual bad-package matrix expands16->20 per platform; final Agent611 pass and
  unchanged other325 retain936 total, plus Linux26 extension/4 scratch tests.
- A native verification raced the product's intentional idle-Agent exit after
  desktop quit. The fixture now deliberately restarts its same isolated Agent
  after manager exit, then reads actual extension version/storage from Chromium.
  This verifies persisted state without weakening normal product shutdown.

## 2026-12-08 — Exact first-party HTTP cache reaches a real Linux product flow

- Original full158 core and strict request-count matrix pass. The old widened
  delta2 counterexample stays retained; patched core produces target delta1 and
  zero deltas for other origins/ports/sibling and actual OOPIF third-party cache.
- An explicit read-only settings marker opens only this qualified capability.
  Source-owned fixed-ID/content-addressed helper has browsingData only; no web
  message/host/content-script entry. Original lifecycle/permissions/HMAC/receipts
  execute the optional type, return submitted/null counts, and never global-clear.
- Actual MV3 idle eviction+scope wake exposed that a worker must be accessed via
  a current ServiceWorker-capable CDP page session. All attachments are detached.
  Browser target IDs changed across connections, invalidating signed plans;
  switched that identity to the managed endpoint digest, stable within one run.
- Actual GTK preview/consent/delete/refetch/peer-retention/recheck passes. Fixture
  page() had disabled caching on its original CDP attachment; changing a second
  attachment alone did not reenable it. Both owned sessions now explicitly enable
  cache; original hit/refetch assertions retained. No product-side cache overrides.
- Newly loop-mounted cold484MB core occasionally exceeds the existing2s version
  probe. Explicit actual --version pre-read qualifies this local verification;
  no version spoof, product timeout change, or installed-cold-start fix claim.
- Windows/Linux old cores stay readonly unsupported with zero cache deltas and
  other data cleanup available; Windows new-core build/qualification still open.
  Full942 pass/0fail/2oldignored, real team/current-permission/encrypted handoff,
  Gecko159 original storage and native regressions pass. Team's initial422 was a
  stale2026-12-06 server artifact; rebuilding current source preserves assertions.
- Full+203incremental core builds reuse the original image, end with source
  rollback and unmount; no extra checkout/core tree or user installation. Source,
  built artifacts and actual runtime results remain separate; parent totals stay.
- Final native owner exited0; minimal bindings now saved. GitHub direct EOF was
  resolved using the existing credential-free fixed system proxy in task child
  environments only; Fork parent/admin verified, no OS proxy change.

## 2026-12-08 — Scope-preserving compatibility Cookie reads

- AG05 reference003f367 requires resource-URL filtering, unlike the broader
  site/partition file-export scope. Extend the existing managed Request/Jar
  reader; no protocol access in the HTTP adapter and no second Cookie inventory.
- Explicit cookies:export, running local profiles only, current Token recheck,
  no navigation/fetch, no durable plaintext replay. Preserve CHIPS native fields;
  unknown Firefox provenance stays409, not success or an empty flattened jar.
- First tests exposed the missing route; actual Windows Chromium flow passed.
  The first Firefox fixture had kept its own BiDi session open after transport
  close. End that owned session before the real Agent reader attaches; do not
  close the browser or change the product's shared-session lifecycle.
- Windows-core follow-up corrected an environment query: vswhere without
  -products '*' omits Build Tools. Actual MSVC14.44 and SDK26100 exist; current
  Chromium158 cache requests SDK28000, ATL and cross-toolchain inputs are absent.
  Original source/cache remains single and protected; readonly inspection mounts
  exited. Native empty core/src is not proof of a missing compiler installation.
- Final Windows/Linux actual158 resource reads,159 explicit provenance guard,
  native WebView/GTK current asset/description/Token/two-theme/two-size controls
  all pass. Agent619 pass/0fail/2oldignored; unchanged325 reuse prior evidence.
  A stale native artifact was correctly rejected, then the established
  tauri/custom-protocol plus matching-sidecar build passed unchanged assertions.
- Exact old DFQXFg5v output3030179B deleted by the original native command after
  exit/reference checks; protected historical paths/rollback/caches untouched.
  Cargo removed2 redundant empty lines; parsed dependency/checksum data identical.
  Minimal source/runtime bindings saved; no user-directory installation.

- Fixed reference003f367 OpenAPI recheck exposed a material AG05 contract gap:
  delete-cache ignores types and new-identity deletes the entire browser-data
  directory then changes seed/screen/hardware and restarts. Existing Fury precise
  cleanup and seed-only replace/restore are not equivalent. No route stub or
  silent destructive mapping added; product choice asked for these two routes
  only. Original12/14 delivery, EW protections and all parent totals stay intact;
  independent AG01/EW13 work remains executable, not an external global block.

## 2026-12-09 — Startup navigation must not become browser process options

- Actual task-owned Windows158 launch with cdp=false reported no endpoint but
  startup fields opened a real loopback debug service. Root is append-to-argv
  without data validation, not shell expansion. CWE-88 original definition
  https://cwe.mitre.org/data/definitions/88.html retrieved200; this is a cause
  classification, not a third-party Chromium/Camoufox CVE claim.
- Shared profile_startup::validate now rejects option prefixes, edge whitespace
  and control characters before native/team save, batch/clone, SQLite writes,
  recovery/pool allocation, or either launcher. Valid address spelling, Unicode,
  path/query/fragment and literal option-like text inside URLs stay unchanged.
- Original actual-red stop returned ck.cleanupFailed after the injected listener
  confused normal endpoint discovery. Its owned finally and process/root reads
  confirmed exit/reclamation; no user browser or profile was involved.
- Whole workspace946 pass/0fail/2oldignored; final-source Agent620 pass. Actual
  Windows158/159 ordinary/batch/HTTP saves and old-SQLite launch/clone reject;
  valid original proxy+Cookie/API/start/stop matrix and real PG create/edit guard
  pass. Original WebView current-asset form keeps draft, names item, returns
  keyboard focus and clears stale error on correction. Linux final run pending.
- One combined tool command proposing extra pool-runtime assertions and guide
  text was rejected before execution. tools/verify-local-api.py and guide retain
  their prior content, verified read-only; no alternate-tool or split retry.
  Host/operator releases that original rejected command. Actual invalid pool
  allocation expansion is not claimed as runtime evidence; the implemented
  early-check location and existing pool regressions remain separate proof.
- Linux first archive install exceeded its existing180s fixture deadline while
  whole-workspace builds overlapped; original red retained and that scope exited.
  Final source rebuilt, archive SHA preread and heavy compilers serialized for
  one final actual run; no product deadline or fixture assertion relaxed.
- Final Linux actual158/159 API/startup boundary matrix passed; only the GTK
  verifier then hit PyGObject Accessible.get_text/Text.get_text method collision.
  Established Atspi.Text static dispatch fixes it; final native-only controls,
  retained-draft exact assertion and ordinary cancellation/reopen all pass.
  No product source changes or assertion relaxation followed final builds.
- Actual source/runtime binding finalized; two inactive superseded frontend
  files removed6066922B. Raw compile JSON reduced to Agent/Server executable
  identity and finished status only. All new owned native/PG/browser/X11 scopes
  exited/reclaimed; historical Nov28 WebView roots remain protected.
- AG01 is now partial, not complete: the startup-input and product correction
  branch is verified, with Firefox launch restrictions/addon/partition matrix
  still open. Original PM14/EW26/AG17 totals remain; only this status changed.

## 2026-12-09 — AG09 exact-tab passive network sample

- Keep the existing MCP/page lifecycle owner. One bounded 500–5000ms sample
  uses its explicit local profile/run/tab, no browser start/restart, navigation,
  Runtime enable, proxy change or cache/data mutation. Native CDP and BiDi events
  aggregate only top-level requests started inside the window, capped at1000.
- Origins identify websites and may be sent to the assistant model; full URL
  paths/query/fragments, headers, Cookie/auth/body/error text never enter results.
  HTTP response, native fetch failure, cancellation and unfinished-window states
  stay distinct; Firefox native errors do not reliably separate cancellation.
  no_activity and limited are not network/proxy-health passes.
- Reuse the two existing native socket readers instead of another protocol
  client. CDP owns its attached page session; BiDi unsubscribes its own returned
  subscription id without ending another consumer's shared native session.
- Original actual catalog lacked fury_read_network; red retained. Windows/Linux
  Chromium158 and Camoufox159 actual initial network matrix passed. Windows
  native current frontend BDvV3eiA and30-tool local handshake passed. Last small
  resource-category correction is staged for final-source regression.
- Early peer equality failed because Chromium's initial title was still empty;
  native BiDi does not expose that title in getTree. Wait on actual read_page
  document readiness, then compare the unchanged full tab snapshot. This fixes
  the verifier, not the product or the isolation assertion.
- Script-only delayed window.close did not close a Chromium tab reliably. Use
  an independent native Target.closeTarget while sampling; Firefox keeps the
  already-proven actual page-click self-close, then exact missing-tab rejection.
  These are different observations; do not claim simultaneous Firefox close.
- One fixture iteration left response bodies unconsumed and generated a queue
  of slow HTTP/1 requests. Consume bodies and bound the outstanding slow request;
  a local TLS-to-plain-HTTP failure independently exercises native fetch error.
  Keep all original status/in-flight/isolation assertions and product deadlines.
- Full legacy stdio regression hit Page.navigate15s timeout while other broad
  checks/builds were active. Its browser later exceeded normal close and was
  terminated. runtime.log was still shared during10s fixture cleanup. Cause is
  not yet established; compiler contention is a hypothesis, not a verified fix.
- Failed owned temp C:/Users/Administrator/AppData/Local/Temp/fury-mcp-mvlka_pt
  remains3files/4334B/no reparse points. Read-only OS inspection found no task
  Agent/browser left; the installed Dec3 Agent and older user Gecko were retained.
- A combined native cleanup/evidence-copy/serial-legacy-check command was rejected
  before execution. No copy, delete or rerun from that command happened. Retain
  the exact failed root and do not use another delete/move tool. Host/operator
  release of the original native command is required; independent builds and
  page/native checks continue. This does not close the failed legacy regression.
- Final Windows resource-category correction built as Agent75f400a38da20696.
  Native blank and simple real HTML controls with headless/graphical/CDP/no-CDP
  all read and close normally; a native-wire observer also read the actual
  network fixture and closed it normally. Do not infer a general engine outage.
- The early non-debug test previously stopped at first HTTP GET, before actual
  document load. An explicit page load beacon now proves the ordinary document
  is ready before checking no-automation refusal and normal close. No product
  deadline or ordinary-start guard changed. Legacy stdio likewise reads its
  initial document before navigating again, consistent with the MCP contract.
- Pending-window fixture was phase-dependent: its sole slow request could start
  before the sample and correctly be excluded. Periodic bounded-rate slow starts
  now use another owned origin, without sharing HTTP/1 slots with fast responses.
  Zero in_flight in that earlier sample was not a product counting defect.
- Upload quota regression reused a field index and immediate read after browser
  restart. Wait for the actual current file field and rederive its current index
  from that snapshot, asserting exact tab/run; no product permission is relaxed.
  Final Windows isolated Chromium+Firefox uploads and tabs both pass completely.
- The new combined page-regression also passes network/forms, but later Chromium
  normal close can exceed the unchanged10s deadline and report ck.cleanupFailed.
  Keep this red separate from isolated success and from a fixed startup problem;
  exact cause still requires evidence. It remains AG09/AG17 regression work.
- Additional failed temp fury-mcp-vjoztzwf retains one runtime.log/2951B. Its
  evidence-copy/native-delete command was separately rejected before execution;
  no copy/delete happened and no alternate cleanup route was used. This root and
  fury-mcp-mvlka_pt remain host/operator release items. Other successful current
  page/field/upload/tab and native fixtures reclaim their roots and processes.
- An actual native WebView run exposed a separate shared verification bug: all
  six owned msedgewebview2 processes use webview/EBWebView, and the old quoted
  root-only needle matched none. Also, words after pwsh -Command are script
  text rather than param bindings; the helper's early exit hid its null inputs.
- The existing reaper now receives exact profile/owner only in its child process
  environment, parses quoted/unquoted --user-data-dir, canonicalizes it and
  accepts only the exact root or native EBWebView child (case insensitive).
  Siblings/deeper lookalikes/URL text and invalid owners are rejected. Original
  parent-PID, creation-time, command-line recheck and25s/8s bounds are retained.
  No new reaper or workaround timeout is introduced. All existing callers reuse
  this one corrected helper. Native Windows dark/light900/1280 now exits and
  reclaims its complete WebView root through the actual updated helper.
- Matcher red was actual[1] versus required[1,2,3]; final Windows cleanup suite
 24tests:13passed/11platform skips; real4s locked-file release and boundary checks
  pass. Earlier probe-authoring errors are retained, not counted as defect red.
- Original failed native root fury-mcp-sfew8e42 retains22files/594533B. Its direct
  checked native deletion was rejected before execution; no retry or alternative
  move. Together with the other two protected new roots:26files/601818B retained,
  host/operator owns release of original deletes. New successful fixtures reclaim.
- Passive observation never activates a tab. A lazy-restored Firefox tab and
  background timer throttling can genuinely produce no_activity. The verifier
  now activates/loads its traffic fixture before observing it, and separately
  checks an exact inactive quiet tab while another selected tab generates traffic.
  Pending requests start every fixture tick on a separate owned origin; the
  earlier3-tick cadence could exceed the1.5s sample in a background tab. All
  original HTTP/error/pending/isolation assertions are retained. Final Windows
 75f400a3 actual158+159 network, isolated upload/tab, and current native UI pass.
- Linux first final-source peer read raced its initial renderer replacement.
  Wait on the actual document-load beacon scoped to hostname+path before the
  first read; an embedded other-origin frame cannot satisfy that prerequisite.
  No product retries or error suppression were added. Final Linux run follows.
- Final Linux8bf7362a and Windows9182e2d7 stage matching sidecars. Affected
  Chromium actual network and both native current frontend/30-tool workflows
  pass after restoring the old CDP response-size range. BiDi/aggregator source
  bytes are unchanged from actual159 qualifications; that matching evidence is
  explicitly reused rather than claiming a new Firefox run on these binaries.
- Final Windows Agent626pass/0fail/2oldignored; original workspace951pass plus
  unchanged other326 reused. Linux relevant21pass includes the new17MiB fragmented
  response regression. Single-frame17MiB first hit the unchanged16MiB frame
  limit; only the corrected fragmented wf.valueLimit red establishes the added
  message-limit defect, now removed before delivery.
- Final old19 stdio tools, JS/Python once/interval/on_open, task pause/resume/cancel,
  retained borrowed browser and isolated real Codex add/get/remove all pass with
 9182e2d7; exact original assertions remain. Current combined page-regression
  still fails post-MCP ordinary Chromium close with ck.cleanupFailed, and remains
  required open regression, not a fully closed AG09/AG17 or a green full suite.
- Helper fix committed locally cd7a29b. Network implementation delivery follows
  after documentation/state/source review; no user install or data/proxy change.
- Final process inspection: no task Agent/native browser/private X11 left. The
  installed Dec3 Agent remains untouched; PiBrowse tracked workspace is unchanged.
- Owned Fork custom/main confirmed exact61425fa2 after both implementation
  commits; no upstream push or installed update. A later combined-close diagnosis
  with native protocol SystemInfo preflight passed network/forms/uploads and
  ordinary closes. Because that preflight changes timing, it is diagnostic only.
- A second causal check used only an independent OS window monitor (no protocol
  preflight/read or added sleep before product stop). Exact task-owned windows
  remained nonhung and ordinary post-MCP close passed. Logs: mcp-network-combined-
  stop-diagnosis.log and mcp-network-close-passive-diagnosis.log. Both owned roots
  and watchers reclaimed. These successes do not explain the earlier combined
  failure or establish a product fix; keep that acceptance open. Further work
  must distinguish restored-renderer/startup timing rather than unchanged reruns.
- Deleted the unused network-abort fixture branch after replacing its sole
  traffic source with explicit local TLS failure; no duplicate failure generator.
- Controlled normal-stop phases now disprove an overly broad hypothesis:
  blank page, blocked response headers and blocked external script all stop
  normally with and without CDP (six real Windows cases,0.203–1.281s, no forced
  result). Gates are released and writable fixture reclaimed. Evidence is
  mcp-network-controlled-close-phases.log. Pending navigation alone does not
  explain the earlier compound shutdown failure. No product change follows
  this negative causal result; capture failing protocol/OS state rather than
  repeating equivalent runs or increasing the existing10s deadline.

### 2026-12-09 — AG14 XLSX native chooser and import evidence

- The Windows native XLSX import was already green. Linux's GTK flow exposed a
  verifier gap: Enter in the location field did not activate the selected file.
  The verifier now activates the visible, enabled `Open` control scoped to the
  chooser PID and waits for the actual dialog to close; stale AT-SPI nodes are
  skipped only when the toolkit reports `atspi_error` during teardown.
- Actual Linux GTK/X11 import passed workbook/sheet selection, empty/invalid and
  over-limit recovery, group selection, two-profile creation, restart readback,
  exact proxy isolation and cleanup. No provider traffic or installed data was
  touched. Windows native and Linux native results, Windows76/Linux75 desktop
  tests, the frontend build and Linux custom-protocol build results are recorded in
  `dist-win/xlsx-*` and the current project state.
- The XLSX child acceptance is complete. AG14 remains partial because its
  pending-Cookie application branch is still unimplemented; parent counts do
  not change beyond moving AG14 from pending to partial.
- The final Linux command used the existing Rust1.100.0 toolchain and cache with
  `--features tauri/custom-protocol`; Windows used the Tauri CLI custom-protocol
  build and both native windows loaded `index-DbLbEESM.js`. `build.rs` now emits
  `cargo:rerun-if-env-changed=TAURI_CONFIG`, so changing frontendDist cannot reuse
  a shell compiled against the dev URL. No new cache or source checkout was made.

### 2026-12-09 — AG09 console diagnostics consent boundary

- User confirmed console logs stay off by default. Reading them requires an
  explicit short-lived desktop grant scoped to one environment and tab; an MCP
  invocation is not consent. No Runtime listener is enabled by default.
- This settles the product rule only. Grant creation/expiry/consumption,
  redaction, tests and runtime acceptance remain open under AG09.

### 2026-12-09 — AG09 console grant implementation

- The accepted rule is now implemented in the existing Assistants page, Agent
  run state and MCP page dispatch. A desktop-only grant is bound to one exact
  run and top-level tab, expires after five minutes, is consumed once, and is
  never created or renewed by MCP. The current run keeps at most 20 receipts;
  expiry/revoke/unknown results cannot silently select another tab.
- `fury_read_console` accepts only the grant UUID, exact run/tab and a UUID
  request id. Repeating the same request id replays its receipt; a changed
  request conflicts. The result is bounded to 200 entries/100,000 characters,
  strips control characters and redacts common credential assignments and URL
  query/userinfo before it reaches the assistant. The desktop warns that page
  output is still sensitive and may go to the model provider.
- Chromium enables `Runtime` only for the exact attached page session and
  disables it before detaching. Firefox subscribes only to `log.entryAdded` on
  the existing shared BiDi session and removes that subscription without
  ending other consumers. Ordinary page actions still do not enable Runtime.
- Focused Rust tests cover exact-tab grants, revoke/expiry, malformed/path
  rejection and redaction. The real local MCP fixture now passes on Windows
  Chromium 157 and Camoufox 159: no-grant/cross-tab/second-request rejection,
  one-time replay, console text redaction, unchanged selection and process/
  scratch cleanup all pass. This verifies the console sub-branch only; full
  tracing, connector authorization and the remaining AG09 parent gaps stay
  open.

### 2026-12-09 — CSV proxy identity and native import recovery

- Actual native CSV import disproved host:port reuse: a shared gateway with
  different credentials or protocol was silently rebound and its newly saved
  proxy deleted; canonical duplicates lacked a row-to-ID result. The shared
  proxy parser remains authoritative. importMany now returns the existing ID
  for exact duplicates; CsvImport binds saved/duplicate IDs without deleting
  proxies. Multiple saved proxies with the same name reject that row instead
  of selecting an arbitrary one. No existing environment is rewritten.
- The same eight-row fixture passed real Windows/GTK creation, six exact
  bindings/two rejected rows, unchanged originals, independent seeds, encrypted
  passwords and restart readback. No provider traffic or browser launch occurred.
- GTK exposed the unlabeled batch combo and 900px proxy rows of191–457px.
  An explicit accessible name and bounded single-line proxy labels fixed the
  observed paths. Both platforms/themes at900/1280px now pass compact-row checks;
  the shared native client replaces the additional GTK lifecycle/tree walker.
  This does not establish accessibility for unrelated unlabeled controls.
- Full workspace output sums to954 passed/0failed/2existing ignored. Focused
  native/protocol/grouping results and red/green evidence live in dist-win;
  source delivery retains AG14 XLSX/pending-Cookie and original parent criteria.
- Cleanup preview verified desktop/dist/assets/index-DS_Qlr6S.js3041407B and
  index-BGChEcQS.js3041397B as this task's unused intermediate entries. The
  native Remove-Item request was rejected by host policy before execution:
  0B reclaimed,6082804B retained at their original paths. Do not retry via a
  different tool or move. Host/operator owns releasing the original deletion.
  Current cZSNHFjj/B7b1N76D and historical protected assets remain unchanged.

### 2026-12-09 — Shutdown acknowledgement is not process-exit evidence

- Add only fixed protocol outcome/timing fields to existing stop logs; preserve
  the5s request and10s normal-exit bounds. A real local WebSocket acknowledging
  Browser.close while its supervised child remains alive still yields
  ck.cleanupFailed, not success; confirmed child cleanup/data retention passed
  on Windows10.52s and Linux10.26s.
- Final793f9019 Agent serial compound network/forms/uploads/tabs passed both
  actual Windows engines:26normal exits,0forced,max1539ms. The previous compound
  shutdown red remains evidence, not a proven cause. Another concurrent-run
  upload-read error retained nine normal exits; isolated dual-core uploads and
  the serial compound passed. Concurrency/load is not established as its cause.
- The compound receipt excludes IDs/addresses/raw errors, strips ANSI before
  matching fixed fields and uses JSON strings/numbers/booleans. A parser case
  validated that output-only adjustment; existing26 observations were normalized
  without another browser replay. Full Linux compound and original AG09 gaps
  remain separate from this completed Windows observation.

### 2026-12-13 — AG09 native client and HAR roundtrip recovery

- Four client actions now have named accessible groups. Windows WebView and Linux
  AT-SPI independently connected/disconnected only each selected Fury entry;
  unrelated MCP servers survived. No client permission model changed.
- Keep Windows fixture USERPROFILE private. Matching HOMEDRIVE/HOMEPATH plus
  standard profile folders made embedded WebView2 listen. Restoring the real
  USERPROFILE was diagnostic only, never used for client writes. The exact
  per-folder necessity is not claimed; the validated coherent fixture is reused.
- Linux UI and independent IPC had contended for profile_operation. Wait for UI
  reset/idle before readback, not busy swallowing or a retried authorization.
- Actual CDP showed HAR fixture fetch HTTP502, not a timer stall: existing relay
  permits loopback navigation but blocks page loopback POSTs. Reused the existing
  authenticated owned-domain route; reverted the unproven timer change and kept
  production network restrictions intact.
- Native UI-created grants were consumed once/replayed by actual MCP on Windows
  Chromium158/Camoufox159 and Linux Chromium158. Unselected fields absent; four
  client switches, dark/light, 900/1280 and owned cleanup passed. Linux159 native
  HAR remains open; older direct capture is not substituted for that observation.
- Missing run context now disables HAR grant and console/HAR list refresh. The
  component contract reproduced the previous enabled-state failure first, then
  passed initial/stale/valid target and fresh-consent cases. Build entry
  index-CqgYpdr3; unchanged Rust production baseline is reused, not rerun.
- No app install, user session, system proxy, live client configuration or remote
  team service was changed. Evidence and commands are in PRODUCT_MATURITY §38.19.2.

### 2026-12-13 — migration import preserves full proxy identities

- Native old-build reproduction showed six incorrect bindings: existing/named A
  duplicates became null; four new-session/password/protocol rows bound to old A
  while the newly saved proxies were deleted. Two actual proxy-not-carried
  notices and independent binding/count diagnostics are retained in
  dist-win/vendor-proxy-native-red.log. Earlier selector failures were verifier
  setup errors, not product evidence.
- AntidetectImport now uses only the same input line's saved or exact-duplicate
  receipt ID from importMany. Deleted byAddr, automatic deleteProxy, LocalProxy
  and unnecessary full proxy-list reads. Shared parser/identity/encryption stay
  authoritative; existing environments are not silently repaired.
- Windows and Linux real native flows (DK_8j1z7) imported six profiles with four
  exact identities and three new proxies. Originals, encrypted credentials,
  independent seeds and restart readback passed; no browser launch or provider
  traffic. The only eight HTTP calls went to the owned local migration fixture.
- Existing empty-Cookie notes are legitimate and retained. The UI assertion
  targets proxy failure, not every muted informational note. The source chooser
  vanishes after loading; locate the stable dialog heading instead. This GTK
  input exposes no EditableText interface; use the existing private-X11 keyboard
  helper on its named ENTRY and verify its text, not a static same-name label.
- Reused one proxy identity fixture/readback for CSV and migration, removed
  duplicated ciphertext checks, and renamed the shared Linux import entrypoint
  in place with all callers updated. Both-platform CSV/XLSX and Windows automatic
  group-creation regressions passed; source/model/Ruff/build checks passed.
- Details and limits remain in PRODUCT_MATURITY §38.17.2. Original parent totals,
  manual-backup preference, no-install boundary and protected historical paths
  remain unchanged.

### 2026-12-13 — final HAR matrix and consume consent on request

- Linux159 native acceptance is now resolved, superseding the earlier same-day
  pending observation. Both Windows and Linux, Chromium158 and Camoufox159,
  passed actual UI-created selected-field grants consumed once/replayed by real
  MCP. The final frontend is Dm0bOkwn; both native debug builds completed before
  this four-combination run. All fixture/browser/Agent/X11 data was reclaimed.
- A focused component regression reproduced confirmation remaining true after a
  failed HAR request. Upload, console and HAR now consume their confirmation
  before the request, not only after success. A failed draft is retained, but a
  new attempt requires fresh consent; the browser/tool permission model is intact.
- Component contracts cover duration/target invalidation, busy guards, error and
  success, exact run/tab/fields, grant-ID-only copy, revoke and expired receipts.
  Clipboard is a Node-process fake and its globals are restored; no actual user
  clipboard observation or write is claimed. The same tests pass with navigator
  present and absent.
- Existing Linux159 cache location was not recoverable from bounded known roots.
  Retained exactly one now-located pinned official archive for repeatable reuse:
  dist-win/cores/camoufox-159.0-beta.43-lin.x86_64.zip,1313063487B,
  SHA2569315ff337b730b697a17298b37575945036a2607b888759e900bc31f7f910cb2.
  The official asset digest matches the source catalogue and actual file. Only
  fixture extraction was installed and reclaimed; this ZIP is reusable cache,
  not scratch or a user installation. Never redownload that unchanged input.
- This closes the local HAR/client contract, not AG09's Firefox Playwright/full
  tracing or AG10 remote MCP. Original PM14/EW26/AG17 totals are retained. STATE
  explicitly separates remaining developer implementation from real external
  observations and records the next original ready AG14 Cookie task.

### 2026-12-13 — AG14 local pending Cookie delivery and purge preservation

- Closed local Chromium profiles now use the existing Cookie parser/normalized
  selection, encrypted agent_settings, profile_operation and managed batch writer
  for a revisioned next-start import. No parallel queue scheduler/parser/writer or
  dependency was adopted. A durable applying claim precedes writes. Interrupted,
  partial and unknown results stop replay; final receipts and cancellation remove
  selected values, retain masked scope/results, and use version comparisons.
- Normal startup consumes once before returning its result, after the protocol
  connection becomes available. Session restore/startup navigation remains the
  original behavior; first navigation is not promised imported credentials, and
  pages are not refreshed. This timing is explicit in the UI and guide.
- Team closed-state permissions require actual server authority without a launch
  lease; local IPC rejects a team actor instead of trusting frontend permission
  flags. Firefox lossless partition import is still unqualified. AG14 remains
  partial with those exact gaps and original totals intact.
- RED test reproduced an old purge bug: a non-trashed profile's directory was
  removed before a DELETE that affected no row. Purge now verifies trash first;
  owned Cookie pending/operation records and profile row delete transactionally.
  Actual IPC confirms a live marker/row survives. Soft delete retains recovery.
- Native 10k immediate import pagination caught a new UI race: its own temporary
  browser start changed profile.running and cleared the preview. Limit reset to
  next-start mode; final Windows1280/900 pagination/selection and browser readback
  PASS. Linux native sizing now uses exact-geometry X11 capture, not AT-SPI's
  unverified set_size result; transient accessibility nodes are re-resolved and
  final visible state is still required. Full evidence in PM §38.20.1.
- Two failed-fixture paths remain protected after host policy rejected the exact
  native deletes (no alternate tool, WSL, rename or move retry):
  `C:\Users\Administrator\AppData\Local\Temp\fury-test-01a26ecc-1315-7183-a5c5-8ed88d5ba280`
  (3 files/560136 bytes; original RED Rust test unwind hit OS32, process exited);
  `C:\Users\Administrator\AppData\Local\Temp\fury-cookie-import-ah3g6s92`
  (213 files/5561743 bytes; verifier sqlite connection previously stayed open,
  now closed explicitly; original process exited). Owner: host/operator; release:
  allow the original native deletion. New success/failure runs use existing
  finally teardown; final successful fixtures and private X11 were reclaimed.
- Verified source/build/user flows are separate from the installed product.
  This source delivery does not update the real installation or modify actual
  credentials, browser data, upstream repository or external team service.

### 2026-12-13 — AG14 team queue authority, UI state and cleanup boundary

- Continue the same AG14/EW parents. Team closed-state preparation uses a new
  current-authority endpoint, never a fabricated launch lease or a same-ID local
  vault record. The server retains one version, separately encrypted selection
  and masked scope, and a profile-key-wrapped random data key. Fingerprint
  binding excludes annotations; preview CAS includes the actual identity
  revision and key generation. The existing organisation rotation carries the
  wrapped selection key, including terminal scope receipts; omitted entries
  reject the entire rotation. Normal startup alone claims, then reuses the
  existing managed parser/batch writer/readback. No scheduler or second writer.
- A real expired-lease regression returned `expected 409, received 200` for
  heartbeat after expiry. The original heartbeat now requires an unexpired
  lease. Actual PG tests cover expiry, replacement, actor/token identity,
  submitter revocation, session revocation while waiting on the identity lock,
  single-winner/replay, payload erasure and migration rollback. Version IDs are
  unique across profiles so rotation never addresses two profile keys as one.
- Actual Windows two-Agent Chromium flow covers masked cross-client scope,
  wrong-key handling, Agent restart, normal-start once, retained peer Cookies,
  encrypted bundle handoff, interrupted no-replay, and revocation after a real
  first batch. The same live claimant may record only a needs-review receipt
  after submitter revocation; this never restores execution authority. Counts
  were compared with independent browser data after normal stop/reopen.
- Native testing caught a real UI integration error: team UiProfile.running is
  deliberately false and its lease is separate. The Cookie modal now reuses
  isOpenHere like the environment row, rather than treating that wire field as
  a closed browser. Any active lease disables next-start preparation. Actual
  Windows 1280/900, both themes, keyboard confirmation/cancel, normal startup,
  second-client scope and real organisation-key rotation pass. The broader
  legacy A/B/A/B/A native-click stage subsequently failed its existing OS
  foreground assertion; that driver is not reported as a full pass. Its original
  regression assertion remains unchanged. The explicit cookie-pending-native
  selector limits a new run to this child's required native observations, not
  an on-error skip, and does not reopen the source-identical 37a3a90 baseline.
- New intermediate JS native deletion was rejected before process creation.
  Nothing in that request was removed. Original exact paths/bytes:
  `H:\Root\jiaoben\03_浏览器与网络\浏览器与自动化\fury-antidetect-browser\desktop\dist\assets\index-8aMmoSV4.js` — 3070129;
  `H:\Root\jiaoben\03_浏览器与网络\浏览器与自动化\fury-antidetect-browser\desktop\dist\assets\index-BGUU4K3U.js` — 3070252;
  `H:\Root\jiaoben\03_浏览器与网络\浏览器与自动化\fury-antidetect-browser\desktop\dist\assets\index-BHLOooz0.js` — 3070294;
  `H:\Root\jiaoben\03_浏览器与网络\浏览器与自动化\fury-antidetect-browser\desktop\dist\assets\index-Dj1fn-da.js` — 3069658.
  Total 12280333 bytes. These were verified unreferenced by the current index;
  current entry, cache and rollback packages were excluded. Owner: host/operator;
  release: allow the original native deletion. No alternative tool, WSL, move,
  rename or repeated delete was used. Previously protected scratch stays intact.
- AG14 stays partial for full Firefox Cookie partition/import qualification.
  Source delivery and isolated verification are not a real-install update or
  deployment/migration of any existing team service. The previous manual-only
  backup decision and all original PM/EW/AG totals remain unchanged.

### 2026-12-13 — Final team Cookie expiry, recovery and platform evidence

- A real PostgreSQL lock-wait regression returned `Expired project grant after
  lock wait expected 404, received 200`. Transaction `now()` was older than the
  grant expiry after the wait. The original project and direct-profile grant
  queries now use `clock_timestamp()`. Final Windows and Linux Server/both-Agent
  runs exercise real waits for each grant family and reject the expired access;
  session revocation while waiting, ordinary granted controls and existing
  team workflows remain covered. This is a current-authority fix, not a new
  cached grant, retry or alternate permission implementation.
- Clearing a queue preserves its latest result/recovery cause, including a
  claimant result newer than the cancel window. Recovery text first directs
  review/clear, then normal startup to inspect actual Cookies. It never asks a
  stopped team environment to inspect a jar before releasing the startup fence,
  never rolls back browser writes and never automatically replays a claim.
- Final hardened Linux `verify-focus --team-cookies --server` exited0 with
  COOKIE_PENDING_TEAM_AUTHORITY/RUNTIME, private X11 and scratch cleanup PASS in
  `dist-win/ag14-team-linux-qualified.log`. Windows final authority/runtime and
  targeted native results remain separately bound in the existing manifest.
  The 985-pass workspace suite predates final server-only cancellation/expiry
  hardening; those deltas have actual PG evidence, not a claimed second full
  suite. Windows native team UI passed; Linux local GTK passed; Linux team GTK
  is not implied. The broad driver's foreground failure stays retained.
- An additional superseded build file in the same protected assets root is
  `H:\Root\jiaoben\03_浏览器与网络\浏览器与自动化\fury-antidetect-browser\desktop\dist\assets\index-BkYSGWV9.js`
  (3070655 bytes). It is not referenced by the current index and no new deletion
  attempt was made. Together with the four paths above, these five AG14 team
  intermediates retain 15350988 bytes awaiting the original host/operator
  native-delete release. Current assets, caches, minimal evidence and rollback
  artifacts stay protected; a clean source index does not assert disk reclamation.

### 2026-12-13 — Firefox full Cookie identity candidate and corrected byte inference

- Continue EW01/EW05–08 and AG14, not a new parent. Fixed Camoufox159 native
  WebExtension Cookie qualification now passes Windows and Linux for inactive
  containers, exact top-level/ancestor/FPI identities, fields, precise deletion
  and peer retention. The existing EW01 verifier gained an explicit mode; its
  original browser matrix remains unchanged. No production Cookie feature,
  permission, live profile, managed core or HTTP/MCP scope was widened.
- The prior extension-page approach failed. A disposable background extension
  can report through an exact random loopback capability path instead. This
  proves direct fixture transport only; managed proxy integration is still open.
  The first ambiguous rejection was a cross-site ancestor=false setter, not
  getAll's wildcard; a legal same-site false/true matrix passes. Store enumeration
  misses tabless containers, and contextualIdentities.query rejects BiDi-created
  missing-icon identities. Existing browser.getUserContexts plus owned background
  blank pages discovers them without guessed IDs or modifying original pages;
  the exact original page tree is restored and contextualIdentities permission
  is absent. AIGC Radar · aigcnews.cn discovery was inspected, but none of its
  returned projects was adopted, referenced as implementation or rejected in
  favour of an architecture decision; the user is choosing that route separately.
- Retracted the raw-byte-loss inference: the original four HTTP input octets
  are normalized by this engine before extension observation (12 wire bytes).
  BiDi's base64 seed stores eight bytes. Comparing SQLite text bytes to the
  original four was not a valid roundtrip assertion. Final proof compares actual
  pre/post HTTP wire representations and persisted seed/replay separately; both
  match on both platforms. Reports explicitly exclude arbitrary raw-octet
  import qualification and retain the original failed assumptions/evidence.
- The qualifier itself left a SQLite connection live: sqlite3's transaction
  context does not close it, and a failing assertion's traceback retains it.
  Replaced that owner boundary with contextlib.closing. Subsequent real success,
  failure and repeat runs reclaim their roots. Four focused regressions include
  actual failure-side HTTP thread/socket/root cleanup, original protocol checks
  and retained-object history-connection close. Ruff, embedded JS syntax and
  original mandatory Chromium CLI rejection pass; no extra test dependency added.
- First failed task root
  `C:\Users\Administrator\AppData\Local\Temp\fury-gecko-cookie-qualification-ns83_i0o`
  retains88 files/42083616 bytes. The original checked native Remove-Item command
  was rejected before process creation; no part of it executed. Subsequent calls
  only preserved small failure evidence/read the count; no alternate tool,
  rename/move or repeat deletion was used. Owner: host/operator; release: permit
  the original native deletion. Earlier protected assets/scratch remain intact.
- Linux fixed package is cached once at
  `/home/dministrator/.cache/fury-gecko-runtime` from existing official archive
  SHA9315ff337b730b697a17298b37575945036a2607b888759e900bc31f7f910cb2.
  Required Ubuntu packages python3-psutil5.9.8-2build2 and python3-websocket1.7.0-1
  are unpacked under `/home/dministrator/.cache/fury-python-deps` with hashes;
  only verification child PYTHONPATH uses them. No system package installation,
  new daemon/Python or user-core update. These are reusable caches, not scratch.
- PM/EW/AG original totals stay unchanged. Candidate qualification is complete;
  production proxy transport, managed authority/CRUD/import/export/pending and UI
  remain independent original acceptance. A concise route choice was requested:
  existing Camoufox plus a minimal privileged helper, or maintained Gecko patch.
  No architecture-changing adoption occurs before that choice.

## 2026-12-13 — Camoufox managed Cookie transport selected and qualified

- User selected the existing Camoufox plus a minimal built-in Cookie helper,
  rather than maintaining a second Firefox patch line. Implemented the original
  ENVIRONMENT_WORKSPACE §40.2 transport/read-source slice in the existing relay
  and Jar; complete keys/CRUD/import/export/team/native UI remain open.
- Windows/Linux actual managed159, authenticated two-hop pool, six inactive-
  container/top-site identities, masked list and explicit reveal pass. Separate
  profile isolation, >100-container setup failure/cleanup/same-run recovery,
  cancellation before dispatch, stop/reopen and exact pool lease retention pass.
  Wrong internal target/capability is consumed locally, never forwarded. Four
  transport tests cover single claim, exact receipt, replay, framing/size/origin,
  cancelled registration and old/new registration ownership on both OS.
- Disproved fixture assumption: native context/clientWindow IDs can change after
  session.end, without page navigation. Holding the external session instead
  prevents the Agent establishing its own session. Preserve initial failures;
  verify original page JS marker, URL, container and frame tree across sessions.
  The initial mode also configured but did not assign the exit pool; the final
  mode actually assigns it and asserts its active lease through read and Stop.
- Full original Windows lifecycle (both real engines) passes unchanged; Agent
  652 pass/2 existing ignored. No real user data, installation, proxy settings,
  team-service migration or external provider was touched. Test-owned profiles,
  addon/config secrets, junctions, sockets and Linux session resources reclaimed;
  old protected scratch retains its original host/operator release condition.
- Linux159 reuses the single already verified archive/extracted cache; added
  only the existing catalogue-format manifest with the verified archive and
  executable SHA. No second browser tree/dependency environment was created.

## 2026-12-13 — Native Gecko exact Cookie operations in the existing Jar

- Extended the existing identity/normalizer/Snapshot/Jar and import/export
  services, not a parallel writer. Native keys preserve store/FPI/top-site/
  ancestor and host-only/path. Actual Win/Linux159 six-peer CRUD, stale/replay,
  FPI/ancestor exact delete, masked signed import, complete JSON export and
  lossy/unknown-provenance denial pass; failed/duplicate identities disable
  mutation. Existing Chromium preview signatures stay byte-compatible; only
  the new native capability adds a signed field. Raw BiDi remains explicitly
  incomplete; offline pending and team Gecko are not implicitly enabled.
- The pinned engine accepted an FPI+CHIPS set but did not retain the requested
  identity on readback. Preserve failure; prohibit combined writes beforehand,
  expose observed combined rows read-only, and keep this original gap open.
- Final Agent654 pass/2 existing ignored;31 focused Linux tests; actual Windows
  both-core lifecycle pass. React existing editor native-provenance save/reopen
  passes. Actual custom-protocol Windows900/1280 import controls, both themes,
  keyboard/file/header/selection/confirmation/draft and independent readback
  pass; 10k preview2392/1918ms,100 rendered rows. Initial session-cookie restart
  assumption was false: final UI checks retain the same owned run; raw BiDi's
  absence of expiry expresses session scope, without invented expiry/boolean.
- Long Linux matrix observed plain CONNECT fury.invalid:80 without capability,
  helper path or Cookie marker. A blanket reserved-host routing experiment did
  not eliminate the observation and was removed; it is not a solved cause.
  Final proxy monitor scans headers and forwarded fragments for actual private
  markers, stores no payload, and passes both OS. A deliberately fragmented
  synthetic bridge header through an actual CONNECT is detected by the same
  monitor. Ordinary internal-host request remains distinct from private data
  transport; no assertion of zero internal-host requests is made.
- Both native failures and success use the original finally owners; new run
  profiles, addon secrets, sockets/threads and private Linux sessions reclaimed.
  Existing protected ah3g6s92 scratch remains its original host/operator wait,
  not this run's leftover. Source/build/isolated native use are not installation.
  Parent EW05–08/AG14 totals retained; native full CRUD/file-save on both OS,
  team/pending, combination writes and site-cleanup integration remain open.

## 2026-12-13 — Native Gecko edit/delete and file-save observations closed

- Existing native import/export verifiers now cover real Gecko paths without
  adding UI or a second parser. Actual Windows900/1280 edit/delete with masked
  results and independent native identity/peer readback pass; full header/file
  import, confirmation/draft and10k1137/1498ms preview pass. Native OS save/
  cancel/filename/file readback and selected/site/shared/third-party scope pass
  both widths/themes. Linux GTK actual edit/delete plus native X11 keyboard,
  two themes/widths and independent readback, followed by real GTK save/cancel/
  filename/file and unchanged native jar pass. Final owners reclaim resources.
- Verifier false starts were loading-disabled controls, readback during the
  actual write lease, a misplaced helper definition and an offscreen compact
  file-save control. Corrected current enabled/sensitive lookup, bounded busy-
  only readback and the established wide file-dialog geometry. No write replay,
  production permission change, DOM value injection or acceptance waiver.
- One subsequent Windows initial preview hit a real5s WebSocket connection
  timeout, retained in native-startup-red evidence; same source later passes.
  Startup-ready/short-session reliability remains developer-owned investigation,
  not solved by repeated success or blanket increased timeout. Native outcomes
  above are observed; no full stability or installed-product claim.
- EW05/07 native local sub-observations close; original EW/AG totals remain.
  Team/pending, Linux native import, FPI+CHIPS, site cleanup and integrated
  delivery stay open. Source sync follows the existing owned Fork policy.

- Final verifier also reran actual original Chromium900 native import: PASS,
  10k1274ms and normal cleanup. Static Python F/E9, JS syntax and diff pass;
  unchanged Rust implementation reuses its matching654-test receipt.

## 2026-12-13 — Linux native immediate JSON import verified

- Existing GTK/X11 journey now types actual JSON, previews duplicate/invalid rows,
  explicitly confirms the selected valid record, and independently reads its
  native session/provenance back. Same run completes real file export and cleanup.
- Closes the Linux immediate JSON sub-observation, not file/Header/10k matrix,
  team/offline pending, FPI+CHIPS, site cleanup or the original parent acceptance.

## 2026-12-14 — Site cleanup uses default Gecko storage and explicit scope

- Native Gecko keys always carry a store. Counting the entire identity as a site
  partition would misclassify ordinary host cookies. Filter default store and
  empty firstPartyDomain first, then apply the exact host, shared domain and
  schemeful partition selections. Recheck completeness and bind plan to engine.
- LocalStorage is opt-in to protect drafts. Windows native Cookie-only tests
  read back retained drafts on both cores at two widths. Linux GTK and Windows
  validated explicit combined cleanup. Both OS verified other containers,
  separate shared and partition consent, peer retention and HTTP authority.
- See ENVIRONMENT_WORKSPACE §40.6. Existing parent counts and external waits stand.

## 2026-12-14 — Keep BiDi connection waits local to one browser

- A stalled local handshake previously prevented a second endpoint from
  connecting within two seconds. The registry now holds weak per-endpoint
  initialization cells. Network and command waits occur outside its lock.
  Two concurrent consumers of one endpoint still share one session.
- The regression failed before the fix and passed on Windows and Linux after it.
  See ENVIRONMENT_WORKSPACE §40.7. The original single-preview timeout remains
  a separate observation. No global timeout increase or write retry was added.

## 2026-12-14 — BiDi diagnostics and log retention

- A thread lacking a subscriber could register the shared debug callsite first.
  Reproduced in isolation by making that ordering explicit. Keep both dispatchers
  alive in the test. Production logging still uses the configured subscriber.
  Record cancellation on drop so an outer deadline leaves a distinct outcome.
- Replace the previous oversized log by rename without unlinking it first. The
  Windows sharing test verifies preservation during contention and replacement
  after release. Use owned test directories without changing process-wide paths.
- See ENVIRONMENT_WORKSPACE §40.8 for results and unresolved observations.

## 2026-12-14 — Local backup preferences and sort recovery

- Rust accepted `fury.sort.` and the WebView collected obsolete keys. Use the
  same exact names throughout. Keep the former schema 1 prefixes solely to
  discard obsolete fields after size validation when reading old archives.
- Edge reproduced an empty workspace value being overwritten during migration.
  Only a missing key permits import. Persist in the committed local session,
  retain edits on write failure and retire the old sort after success. Cleanup
  errors leave the saved workspace authoritative. See PRODUCT_MATURITY §28.

## 2026-12-14 — Refreshing backup progress

- A failed poll left no timer. A successful refresh returned the same ID and
  state, so the effect stayed idle after read 3. Include readiness to poll in
  the effect dependencies. Load history independently so a late failure still
  offers refresh and a pending list never holds up progress. Edge regression
  coverage with simulated IPC is in PRODUCT_MATURITY §28.

## 2026-12-14 — Desktop update checks and install progress

- The startup effect kept polling after opt-out. About used an independent
  preference and manual checks never reached the install bar. One window owns
  both. An explicit check may resurface a postponed version for this session.
- Clearing an interval left pending reads free to disable a retry. Accept only
  the current attempt's reads and let its command decide the terminal state.
  The host rejects concurrent commands even after WebView reload. Keep the
  Agent restart guard limited to shutdown through restart so checking and
  verification still have access to the running Agent. See PRODUCT_MATURITY §36.2.

## 2026-12-14 — Backup destination and passphrase boundaries

- Removing a filename and its separator changed a drive root into a drive-relative
  path. Preserve the root and require absolute write destinations at job admission
  before creating any files. Keep an explicit folder selection across late reads.
- HTML maxlength counts UTF-16 units and can truncate a paste. Match the Agent's
  4096 UTF-8 byte limit in the form and report oversize input without truncation.
  See PRODUCT_MATURITY §28 for the regression and isolated native checks.

## 2026-12-15 — Saved view edits and recovery actions

A rejected draft used to mark the stored workspace unreadable. Keep validation
errors separate from read failures. Preserve pending writes across rejected edits.
Only a failed read offers reset. The WebView2 regression is in ENVIRONMENT_WORKSPACE §41.

The isolated window exited with code 0. Two processes were still counted during
teardown. The subsequent path check found zero matching processes. Automatic
approval rejected the original Remove-Item request before execution (blocked by policy).
The host operator owns release of that cleanup for `%TEMP%\fury-view-edit-7x4eVa`
(533 files, 42,125,203 bytes). Preserve this directory until the host permits removal.

## 2026-12-15 — Workspace storage access and validation

This clarifies the reset rule above. Reading a workspace key or legacy sort can
fail before any content is available. In that case block writes and retry the
read in the same workspace. Offer reset only after retrieving invalid content.
Keep the separate group recovery and pending write retry. See ENVIRONMENT_WORKSPACE §41.

## 2026-12-15 — Applying preferences in a restored copy

A late quota error left earlier settings changed. Read affected values before
writing, undo completed writes in reverse order on error and acknowledge the
pending file only after success. A blocked rollback can leave changes behind.
Keep the retry visible to the operator. See PRODUCT_MATURITY §28.

## 2026-12-15 — A published backup and its history

Once a verified archive is published, a failed history update must preserve
its completed status and usable path. Report that failure separately and leave
unreadable history untouched. Refresh only rereads the saved list. See
PRODUCT_MATURITY §28 for isolated SQLite failure, restart and native UI checks.

## 2026-12-15 — Linux backup input focus

A focused AT-SPI entry coexisted with X11 keyboard focus 0 after the native
chooser closed. Require both before typing and check again for each character
on shared displays. Keep the WSLg stability observation open after a diagnostic
pass and a repeated focus failure. The final private X11 check passed. See
PRODUCT_MATURITY §28 for scope and the missing display socket.

## 2026-12-15 — Backup status retries

A rejected initial write keeps the previous result and its pending save. Once
accepted, keep the running fence until completion. After a terminal write fails,
refresh retries that status while history stays read-only. The warning is transient
and survives only in the current Agent. See PRODUCT_MATURITY §28 for restart tests.

## 2026-12-15 — Group projection reuse and native timing

Keep equal normalized favorites referentially stable; folding a group must not
invalidate the 10k-row filter. Share virtual-range calculation between reset and
scroll. Reuse unchanged group row order and member keys without caching across
data, sorting, proxy or permission changes. ENVIRONMENT_WORKSPACE §42.3 records
the failing regression, native Win/Linux flows and preserved slow samples.

WebKit Timeline alone returned zero timestamps. Page.enable starts its execution
clock in the tested GTK runtime. Reject empty/all-zero traces rather than claim
no long tasks; exercise real CLI success, zero-clock, protocol-error and early-
close outcomes. One full native group run passed unchanged performance limits.
A same-binary identity check later failed folding at256ms while host CPU was100%.
Preserve both runs and keep repeat performance open; the runtime entry was
index-D59tHjaq.js and recorded spans stayed below200ms. Host load is correlated,
not proof of the cause of every slow sample. Do not stop unrelated workloads.

Automatic approval rejected Remove-Item for the task-created empty directory
`C:\Users\Administrator\AppData\Local\Temp\fury-webkit-trace-check-TUFmIp`
before execution (blocked by policy). It contains 0 files and 0 payload bytes;
the host/operator owns release of this cleanup. No alternate deletion attempt.

## 2026-12-15 — GTK Cookie import and native session ownership

Start the private X11 display before DBus. Late accessibility activation inherits
the daemon's environment; starting the display inside its consumer left the
registry on a missing X0. The real activation/environment/authentication regression
failed first, then passed. GTK chooser keyboard focus may belong to a child X
window: verify strict ancestry and accessible focus, rejecting a sibling window.
Use the actual WebKit input label prefix when it appends a placeholder.

Close the verifier-owned desktop before stopping its Agent; an open client can
restart service during teardown. Reuse namespace-based process reclamation after
the session exits, including failure. Keep only one input/control implementation.
Compare complete Cookie records canonically for file export, since jar ordering
is not an output contract. ENVIRONMENT_WORKSPACE §40.5 retains real dual-core,
two-size/theme Header/file/10k/draft/keyboard/export and pending-start evidence.
AT-SPI elapsed samples include IPC/tree observation; retain samples above2s. A
current-source Gecko rerun measured2139/2259ms, so §13 timing and p95 stay open.

## 2026-12-16 — Desktop startup and group navigation

Keep the shell error branch after all App hooks. A rejected first read used to
change hook count and lose the retry screen. The StrictMode Edge test now exercises
Enter, page reload and recovery with a simulated shell failure (PM §37.2).

Compare layout heights in the same units as scroll offsets and spacer styles.
`getBoundingClientRect()` includes page zoom. Feeding it back as a CSS height
inflated both thousand-row tables at 150%. Measure rows with `offsetHeight` and
use the containing block for the app and dialog bounds. Verify actual pointer
hits as well as focus. GTK's overlay scrollbar intercepted the deepest action
button even when its accessible bounds were inside the viewport. The 24 Windows
and GTK page-zoom checks cover both themes and sizes (EW §42.4).

Keep table folds independent of the tree. Reuse equal key sequences after
normalization, bind preference callbacks to an operator session and apply changes
to the latest preferences. On a live sort change, validate held rows against the
new group headers before freezing the order. The same-size membership regression,
independent folds across reload, and A/B/A stale callback tests exercise these
boundaries. Preserve the original timing thresholds and all failed runs in §42.4.

## 2026-12-16 — Group table scroll and fold focus

Use one row window for the main list and move preview. Preserve the bottom across
row measurements until the user scrolls away or the list changes. At 200% GTK
zoom the preview once stopped 2,970 layout pixels short. Check the rendered row
and name hits on two frames before an accessibility lookup can scroll the table.

Keep the folded heading mounted when its key and position survive a fold. Resetting
to the first slice removed keyboard focus from the second group. The regression
checks the actual keyboard and pointer target after 1,000 members, with zero new
observer registrations. EW §42.5 records both platform runs and prior outliers.
The WSLg display still has no X0 socket and `XOpenDisplay(":0")` failed. PM14
shared-display acceptance remains open alongside the private X11 results.

## 2026-12-16 — Windows workspace restart ownership

Finish each desktop launch before reusing its WebView directory. A fixed delay
let the second Agent start first. On a failed second tree launch the previous
PID was checked twice. Keep one process reference per launch and drain its log
and Agent even when a release check fails. A close-command error is diagnostic.
The bounded process wait and the exact WebView check determine whether reuse
can proceed. See EW §42.6 for the failing cases and native restart results.

## 2026-12-16 — Workspace selection and keyboard focus

Change the filters and clear selection in the same render. Waiting for an effect
left a bulk toolbar for the old selection when six rows returned. Observe the
first restored table, since a later assertion missed the defect intermittently.
Return focus to the saved view selector when deletion removes the trigger.
Escape in either menu returns to its own summary. EW §42.7 records both native
runs, including unchanged order and selection checks.

Automatic approval rejected both recursive and file-specific PowerShell
`Remove-Item` for `%TEMP%\fury-gtk-dist-6e7df7728b494c11a98a4ef2e36f34d1`
before execution (blocked by policy). Six isolated GTK build files remain,
3,293,584 bytes. The host operator owns release of that cleanup. All test
processes have exited. The pre-existing protected directories remain untouched.

## 2026-12-16 — Own the GTK frontend build

Keep the Vite output inside the group verifier's own fixture. Cargo embeds
it before the private desktop starts. This lets the fixture release the files
on success and on build errors. Pass the Windows path to Vite only when WSL
uses Windows Node. Cargo and the test modules use Linux paths. EW §42.8 covers
real build failures and both native runs. The previously blocked manual output
remains under its original host cleanup condition.

## 2026-12-16 — Group focus and refresh ownership

Identify the initiating button by group ID so a rename or move can replace the
DOM node. Restore focus only when it would otherwise fall back to the document.
A background refresh disabled the focused action on every successful poll.
Keep existing controls available while reading and retain the revision check
on writes. An edit supersedes the pending read.

Tie pending reads, writes and review to the current visit. Previously a failed
edit in A could block a fresh load of A if B had not finished loading. During
the same visit, a failed manual review still keeps polling paused. EW §42.9
records the delayed-response tests and the two native keyboard checks.

## 2026-12-16 — Page-scoped website addresses

Hiding full addresses used to request another page. A stalled request left the
query and fragment visible. Keep the original masked page and discard the
revealed rows locally on hide, navigation, failure or expiry. An explicit reveal
can shorten the local deadline. A response with no whole seconds left stays
masked. A cancelled or superseded read only releases its returned snapshot.

Team permissions can fail through the Agent's shared data checks as well as the
activity service. Clear the projection for either path. A disabled button may
still own focus until the next paint. Return its focus to Read again on expiry,
leaving any other focused control alone. See [EW §43](ENVIRONMENT_WORKSPACE.md).

## 2026-12-16 — Publish retained history after the final access check

A revoked read consumed one of four slots because the client never received its
snapshot ID. Keep new data in the request through the last access check. Check
cancellation under the registry lock, then insert and return without yielding.
For subsequent pages, verify that the snapshot still exists and has time left.
Use the original deadline for the timer and the response. Preserve access error
codes so the panel can clear its view.

Repeated visits shared a database address row but paid for URL parsing and
string copies on every visit. Share the parsed address within one SQLite read
transaction. Keep the byte limit per visit and rebuild the mapping on reread.
[EW §43.1](ENVIRONMENT_WORKSPACE.md) records the regression, both schemas,
source preservation and the Windows and Ubuntu timings.

## 2026-12-16 — Website records reflow and keyboard focus

Measure an enlarged dialog against its containing grid track, not viewport
units. Keep Home and End on the focused records table, reset its scroll on
page replacement, and restore pagination focus to the available direction
only when the initiating control loses it. A GTK reverse Tab reported
`key=Unidentified, code=Tab`; handle this in the existing modal focus loop.
The native observer measures controls after keyboard input without moving focus.
See [EW §43.2](ENVIRONMENT_WORKSPACE.md).

## 2026-12-16 — Verify the GTK team queue without a debug launch

Use the existing private X11 and local PostgreSQL runners with two actual
desktop sessions. Getting the key onto the member's account and unlocking it
on the member's machine are different user actions. A normal start without a
queued import can have no debug endpoint; preserve that restriction and
observe the actual request at the private origin to prove cookie continuity.
Keep only boolean request evidence and avoid a fixed server-log copy that
overwrites an older run. See [PM §38.20.4](PRODUCT_MATURITY.md).

## 2026-12-16 — Signed Cookie preview pages reuse the initial jar observation

Read the live Cookie jar when creating the signed preview. A follow-up page
validates the signature, input, scope and current engine capability, then
projects that same observation without another full jar read. Import apply
still reads the live jar and checks its version before writing; stale previews
fail with `ci.changed`. Keep the parser stateless and avoid retaining a second
raw input copy. This closes the repeated-read pagination subtask only; Firefox
p95, partition, team and FPI+CHIPS acceptance remains open.
Evidence: [EW §44](ENVIRONMENT_WORKSPACE.md#44-ew06-签名导入预览分页的重复读库清理2026-12-16).

## 2026-12-16 — Keep Cookie preview timing on the same lifecycle

Use borrowed complete Cookie keys for import deduplication, update lookup and
capacity checks instead of repeatedly serializing their identities. Normalize
parsed rows in parallel with the initial read after input bounds pass. Keep
signed pages stateless and recheck the actual jar before applying.

The Windows Chromium fixture was closing and reopening its browser for every
preview while GTK and Gecko retained one run. That measured lifecycle startup
against a running-environment target. Keep ordinary native import fixtures
running on both platforms and assert that state before timing; next-start
fixtures still remain closed. Preserve all failed samples. A gzip experiment
had p95 775ms versus 751ms for plain JSON in the same lifecycle and added about
half a second before dispatch. Remove the complete experiment, its decoder
tests and switches. Wry's small COM read buffer was a lead, not proof of cause.

The final plain-transport release passed 20 max-size samples per platform/core,
including first previews. Windows Chromium/Gecko p95 was 698/1750ms; GTK was
496/626ms. Actual import/export, pending-start, cancellation and cleanup checks
are recorded in [EW §44.1](ENVIRONMENT_WORKSPACE.md#441-满限额预览去重并行与可复核计时).
This closes the running-preview performance slice, preserving the original
parent counts and remaining partition/team/startup acceptance.

## 2026-12-16 — Verify imports with complete borrowed identities

Remove the six remaining JSON key conversions in import batch readback, peer
preservation and final receipt checks. Reuse the complete Key equality/hash
from preview without changing scope, revisions or the write protocol. Native
Gecko tests update two of six same-name container/top-site identities and
compare every unselected record independently. Both platforms passed; see
[EW §44.2](ENVIRONMENT_WORKSPACE.md#442-导入写后核对移除重复键序列化2026-12-16).

Measure short IPC acknowledgements with perf_counter rather than a coarse
Windows monotonic clock, and apply the threshold before display rounding.
The former 0ms observation alone was not sub-millisecond proof. Final measured
acknowledgements were 0.395ms on Windows and 0.708ms on Ubuntu.

## 2026-12-16 — Reuse the pending queue for local native Gecko

Qualify local Camoufox159 next-start import through the existing encrypted
selection and managed importer. No additional parser, scheduler, writer or
schema. Bind preparation to the actual engine, retain old Chromium tokens,
and allow only native three-field provenance plus hostOnly in masked summaries.
Display the exact partition before and after saving. Team Gecko still uses
its independent launch/authority restriction; local qualification grants no
team capability. Unknown stores and FPI+CHIPS never fall back to default.

The initial new test failed with Gecko ready=[]; Windows66/Linux67 Cookie
tests now pass. Both real159 IPC and native 1280/900/light/dark flows passed,
including sparse updates of six native keys, FPI, persistence, missing-store
review, encrypted staging, restart/expiry/partial/no replay and cleanup.
Chromium IPC/native regressions also pass on both platforms. Evidence and
exact build identities live in EW §44.3; AG14 and original57 totals remain.

## 2026-12-16 — Identify the partition before editing or deleting a Cookie

Use the same partition label for management, selection, confirmation and
import review. Keep native provenance separate from the editable CHIPS field.
The former inline formatter was removed. Windows and GTK at both sizes
preserved the default peer through an edit, cancellation and confirmed deletion
of its same-name first-party peer. GTK row matching also reads bounded text
and retries stale accessibility nodes only while the app lives. See EW §44.4.

## 2026-12-16 — Retire obsolete Cookie panel state when access changes

A successful profile refresh owns dialog lifetime. Drop replies, confirmations
and presentation state from a previous grant even after access returns. A saved
version has its own consent and request lifetime, independent of the choice of
when to deliver a new import. The original transport and backend still enforce
their own checks. App and component regressions are recorded in EW §44.5.

## 2026-12-16 — Keep combined Firefox partitions read-only

Both pinned 159 runtimes rejected each ancestor bit with the same incompatible
attribute error. Compare complete native snapshots and the persisted peer before
accepting that refusal as evidence. Keep combined writes open until a qualified
native implementation preserves both identifiers. See EW §44.6.

## 2026-12-16 — Embed the complete disposable UI once per native build

Windows drive-prefixed frontendDist failed to load the page. A relative path
from src-tauri worked after the temporary build was reclaimed. Use the shared
builder for both platforms and compare the running entry with the fresh index.
Keep builds outside the private GTK home. A second build there tried to fetch
the toolchain. Windows and Ubuntu tests and artifact hashes are in EW §44.7.

## 2026-12-16 — Retire cleanup consent with its actual access context

A stopped team profile retained its checked cleanup plan in the real component
fixture. Key cleanup by profile, source, exact core version, team availability,
cleanup grant and history grant. Retire parent errors and polling for manage-only
grant changes too. History origin prefill belongs to that entry and grant; it must
not return after permission loss. Keep local on-demand previews. Remove the old
reset effects and use the existing shared embedded build/entry verifier. Windows
and Ubuntu native storage regressions pass; synthetic grant/race coverage remains
distinct from real team-service acceptance. Commands and identities: EW §44.8.

## 2026-12-17 — Expose cleanup counts and wait for live grant propagation

GTK rendered `Cookies: 0` while AT-SPI omitted that count from the cleanup status.
Reading both accessible names and text, and retrying defunct nodes while the
owned client lived, did not resolve it. Generate the visible count labels and
the status accessible name from the same selected-type array. Final Windows
and GTK team fixtures pass real revoke/regrant, fresh consent, normal restart
and independent Cookie preservation checks at both sizes. Wait for the current
grant to reach existing native controls before asserting it; only replay-safe
independent reads retry `profile.operationBusy` within eight seconds. Do not
retry deletion. Reuse the embedded-entry checker for identity verification and
remove its fixed-dist duplicate. Final artifact identities, retained failures,
two-core local regressions and fixture cleanup are recorded in EW §44.9.

## 2026-12-17 — Share native build checks and synchronize each owned picker

Seven caller-level index parsers left MCP, workflows, extensions, the local API,
workspace and activity acceptance tied to historical dist files. The real MCP
window failed before the fix with an explicit embedded index. Reuse the existing
verifyEntry for every equivalent caller, including generated stdin modules, and
fail explicit missing/malformed indices without fallback. Five real-browser
boundary checks and all seven Windows native entry flows pass (EW §44.10).

An eager upload picker thread masked a stalled WebView clipboard read by timing
out on a third dialog before that dialog was requested. Start the existing owned
picker only on each explicit request. Use bounded native clipboard readback;
the parent preserves/restores the original text even after child failure and
checks exact bytes without logging them. The old last Refresh status locator
then hit the later HAR section; target the file-authorization heading's own
row. Retain the failed runs and unchanged independent file-byte, revoke and
permission assertions. Final upload, clipboard restore and scratch cleanup pass.

## 2026-12-17 — Retire the unused desktop Cookie export path

The product had already moved to signed export preview and explicit completion,
but four native fixtures still kept the old Tauri export command alive through
13 calls. Remove the unused TypeScript property, Tauri command/registration and
desktop deadline label. Fixture readback now uses the existing signed JSON
export through cookie-native.mjs. Keep the Agent/HTTP compatibility contracts and
the two real import consumers; these have different callers and semantics.
Gecko exact-record checks continue to read managed records, preserving unknown
whole-jar partition limits. The actual Windows app rejects the removed command;
ordinary save/cancel, import, both-core cleanup and real two-client PG authority,
handoff, rotation and workspace isolation pass (EW §44.11). The timeout regression
now covers the active manage method with its unchanged lifecycle budget.

## 2026-12-17 — Do not inherit Gecko's browser-system opt-in

The actual Camoufox159 BiDi session exposed chrome://browser windows when the
parent Agent inherited MOZ_REMOTE_ALLOW_SYSTEM_ACCESS=1. Remove that environment
entry only from the browser Command; leave the parent environment and ordinary
content automation intact. Extend the existing Cookie lifecycle fixture with
this parent opt-in and native content/chrome context checks. The original Agent
fails; the final Windows/Linux Agents pass along with managed private Cookie
bridge, exact peers, permissions, cancellation, normal close and cleanup.

When system access is disabled, the optional moz:scope extension disappears;
the native command ignores this extra parameter and returns ordinary contexts.
Do not assume the marker is always present or demand a fabricated error. The
first post-fix verifier failed with KeyError and remains evidence. Compare actual
context identities and absence of browser chrome/Services instead. Final command
results, source/artifact identity and remaining AG01 scope stay in PM §38.15.2.

## 2026-12-17 — Keep platform lint checks native and verifier dependencies narrow

Windows platform Clippy had three redundant operations; Linux exposed four more
same-type casts. Remove them in place, preserving Windows handle ownership and
visibility checks, Unix endpoint conversion, descriptor ceilings and saturating
free-space arithmetic. Strict all-targets platform Clippy and existing tests pass
on both OSes; use the same checks in the existing Linux/Windows CI jobs. This
proves neither macOS runtime behavior nor all Agent lint diagnostics are clean.

The actual Linux lifecycle check first required an independent X11 display, then
failed because loading the entire EW01 qualifier just for Wire imported psutil.
Reuse the existing standard-library WebSocket client at four loading sites,
without installing another environment. Real dual-core lifecycle and private
Cookie bridge pass on both platforms; Windows also passes with site-packages
disabled. EW §44.12 holds commands, failed/final evidence and artifact identity.

## 2026-12-17 — Share workflow run identity and distinguish process generations

The existing visual/script runner passed the same six immutable identity values
through five long signatures. Borrow these in one RunContext and replace the
existing call chain; keep variable scopes, trace, control and deadlines separate.
Runner diagnostics fall from five to zero, without ignoring remaining Agent lints.
Full Agent tests and actual workflows/scripts/triggers pass on Windows and Linux;
EW §44.13 records the final source/artifact and command evidence.

The first Windows script run passed each immediate interpreter-tree exit check
but failed the later aggregate bare-PID check. Track the observed creation
generation, not only a reusable PID, and compare it on the final cleanup query.
Use one Windows query handle or Linux /proc start ticks; keep immediate exit
assertions. Real-process regression checks both the same and a different
generation, then actual exit. This is not permission to terminate unknown PIDs.

The Windows trigger fixture twice exhausted its one-second timeout before source
Started; the diagnostic run returned wf.timeout. Give the existing 20-second
source a five-second fixed budget so the scenario actually observes a running
source, then require wf.timeout and the original user browser still alive. Keep
the first failures and fail promptly with task/trace state on early termination.
No product timeout, minimum timeout or trust/ownership check was relaxed.

Architecture lifecycle documentation now follows the current source: optional
team lock in the shell, persistent profile directories, native per-core config
and protocol, full encrypted snapshots, unsynced/version markers and retained
conflict copies. These records are not an automatic outbox or proof of all
power-loss recovery. EW §44.14 verifies links and source contracts.

## 2026-12-17 — Verify backup closure through the existing Agent lifecycle

EW §44.15 removes redundant expressions in 21 Agent source files, retaining the
same scheduling, DNS bounds, paired-slice tail handling and Cookie authority.
Agent diagnostics fall to Windows15/Linux16; the shared library still has seven.
Final full tests and actual dual-core lifecycle, bridge, workflows, backup and
console pass on both OSes. Keep the first Linux scheduling test failure and the
first Windows bridge outcomeUnknown as unconfirmed intermittent observations.

The Windows backup verifier closed Chromium over CDP before immediately calling
profile.stop. That second close raced the Agent reaper's profile operation lock.
Use the existing Agent Stop once and require stopped=true and forced=false;
actual restored Cookie/LocalStorage verifies durable normal closure on both OSes.
Do not retry or ignore profile.operationBusy, relax mutual exclusion, or load
the whole health verifier just to duplicate the Agent's implemented lifecycle.

## 2026-12-17 — Serialize test environments before entering their async runtime

Two Agent tests used the synchronous process-wide ENV mutex inside tokio::test.
Keep that shared lock and acquire it in a synchronous test entry before starting
the test's current-thread runtime. Do not give the tests independent environment
locks or suppress the diagnostic. The original recovery, environment restoration
and actual local CONNECT/Geo assertions remain; complete Windows/Linux suites
pass with 679/687 tests and two existing ignored cases each. Move the existing
Gecko/MCP tasks test modules to the end and compare actual release availability
with the platform condition. Production code and test identities remain equal;
five selected diagnostics disappear, with Agent10/11 and shared7 still open.
EW §44.16 records the precise strict categories and source/evidence identity.

## 2026-12-17 — Reject Unicode at fixed-byte hex boundaries without panicking

Shared API hex fields, OTP URI percent decoding and Agent backup-key decoding
all sliced a Rust string at byte offsets before validating ASCII/UTF-8. Actual
entry regressions each reproduced a character-boundary panic. Hex/key paths now
check ASCII before slicing; OTP borrows the existing byte slice and validates
the two bytes, preserving malformed escape text and valid encoded UTF-8. The
server/desktop/OIDC/IPC neighbors already guard ASCII hex and remain in place.
Five regressions cover all six API fields, valid bytes/case/empty round trips,
OTP labels/issuers, key recovery and standard permission collection behavior.

Replace the inherent permission constructor with the standard FromIterator
implementation using the same sole bit fold; existing calls and serialization
remain compatible. Reuse a ParsedLine alias at the two parser result contracts.
Remove equivalent expressions and boxed mobile test containers in place. Strict
shared all-targets Clippy is zero on both OSes; remaining Agent diagnostics are
ten each. Full four-crate tests and final sidecar dual-core/backup flows pass;
EW §44.17 binds source, artifacts, failed/final evidence and exact counts.
The first Windows non-debug Gecko stop forced termination after its unchanged
wait; same-artifact diagnostics rerun passes. Its intermittent cause is still
unconfirmed, separate from the three repaired input panics.

## 2026-12-17 — Preserve owners and wire contracts while clearing Agent lint

EW §44.18 replaces the remaining ten structural diagnostics on each OS with
named data already shared by real callers. The same boxed CDP client moves
from tabs to Page; startup flags/keys and the sealed upload remain one value.
WorkerChannels stays owned by supervise through child.wait; pump only borrows
it. Cookie list keeps its original tagged fields, defaults, read-only status
and metadata/export authority, pinned by a new serialization regression.
Both OS strict all-targets Clippy exits0; Agent tests681/689 pass with the same
two existing ignores. Final sidecar dual-core, page, workflow and backup paths
pass; Windows actual PG/two-Agent team and Linux full AOSP device lifecycle
also pass. Extend the existing Linux CI strict check to Agent/shared/platform;
local command and YAML checks pass, with no claimed hosted CI observation.
This closes the structural cleanup slice, not EW25's original full acceptance.

## 2026-12-17 — Match device-start response waits to verified node preflight

The unchanged pinned SDK probe took21.787s on the actual Linux node, longer
than verify-devices'10s and the Android client's12s response waits. A real TLS
regression with a31s upstream returned502 under the original gateway30s wait.
Keep full SDK hashes and all resource/route/lease/version checks. Only allowed
device-start responses now have gateway90s and client/verifier100s budgets.
The client's TLS handshake and body retain12s; ordinary gateway requests
retain30s. A timeout is still unconfirmed and never automatically replayed;
202 remains submission, with actual terminal state read separately.
Windows23 TLS/SDK/Java/network tests and Linux21 available TLS/SDK/network
tests pass; Java is exercised on the existing Windows JDK, not a new Linux
installation. The final local acceptance APK is built and signature-checked;
PM §32.15 owns the separate native phone acknowledgement/recovery evidence.

## 2026-12-17 — Verify closed sockets without mistaking TIME_WAIT for a leak

Linux's existing EthernetSink test sometimes could not immediately bind its
former port. A deterministic invalid-frame/peer-EOF probe showed thread dead,
listener fd=-1, new connections refused and TCP state06 (TIME_WAIT), while
plain bind returnedEADDRINUSE98. That kernel record is not a live listener.
Keep frame/truncation/early-disconnect and thread-exit checks; assert the actual
closed descriptor and refused connections instead of immediate port reuse.
No production network path or SO_REUSEADDR behavior changes. Both final suites
pass, and structure-mobile-port-before.log retains the discriminating evidence.

## 2026-12-17 — Verify native device terminal state and preserve failed observations

The final APK d85e06f5… and Agent99436406… completed the actual AOSP phone
device-only journey with exit0: acknowledgement26.315s, native terminal message,
independent cloud running/stopped, revoke/recreate, themes/rotation/font, offline
read-only/manual reconnect/logout, zero cloud worker and normal emulator exit.
The seven current device screenshots were refreshed; the owned scratch roots
and processes are absent after exit. This closes PM §32.15's local response
budget slice while retaining physical-phone and full Firefox acceptance.

The first run's acknowledgement25.180s and backend running also passed, but its
visible Stop assertion failed without a stage screenshot; the cause remains
unconfirmed. Preserve that failure rather than naming a UI or connection cause.
The existing verifier now checks the native terminal message before requiring
the full-size enabled control, uses ordinary scroll when needed and captures
failure state. Keep the original real-state, stop, recovery and cleanup checks.

## 2026-12-17 — Bind Gecko IndexedDB generators without reading native records

Firefox159 does not expose the IndexedDB key generator through the browser
content snapshot. The owned native experiment and actual empty-store regression
show that object_store.auto_increment changes even after the generated record
is deleted. Use the existing SQLx stack only for bounded, read-only WAL metadata
from the running profile's exact default principal. Bind database name/version,
store schema and generator to the original isolated browser snapshot before
signing and again before deletion; record values and deletion stay in the
browser. Reject unknown schemas, paths, missing metadata and limits. Remove the
old nativeMetadata argument and blanket autoIncrement rejection in place.

Final Windows685/Linux694 Agent tests pass,2 ignored each; strict Clippy and
actual159 backend/native/HTTP/reopen/retention checks pass on both OS. Chromium158
both OS/native/HTTP regressions also pass. EW §38.2 and the existing
gecko-idb-generator artifact manifest retain source identities and exact logs.
This closes only the generator slice; CacheStorage identity, partition writes
and HTTP cache keep their original acceptance. No installed browser is changed.

Preserve the old Agent red and mismatched UI-entry failure. The existing fresh
embedded UI build fixes the latter. The first Linux Chromium regression returned
sc.expired rather than the expected sc.changed; the unchanged assertion passes
when rerun serially. A simultaneous clock probe observes about0.68s backward and
correcting wall-clock steps, but does not establish the first failure's exact
cause. Continue with a deterministic signed-token clock regression under EW23;
do not weaken the verifier or discard that first result.

## 2026-12-17 — Accept signed absolute expiry after a backward clock step

The old cleanup/import/export checks required both expires_at>=now and
expires_at<=now+600. Full-request tests with a task-local clock deterministically
fail all three operations after only a1s backward step: sc/ci/ce.expired. This
confirms the shared defect independently of the unsampled instant in the first
Linux Chromium failure. The separate real clock probe remains evidence of host
clock changes, not proof of that original instant.

Remove only the three redundant future ceilings. The server still issues a
signed absolute expiry600s ahead; real expiry, HMAC, actor/profile/data revision,
authority and explicit confirmation remain enforced. Future-expiry tampering
must fail authentication and perform no writes. Do not add a guessed skew
allowance or change the token format. The clock override is test-only and scoped
to its async task, with no host-clock mutation or cross-test global setting.

All three request tests now pass backward1s, exact expiry, expired+1s and forged
future-expiry cases, checking actual import/export/cleanup results and rejected
zero writes. Final Agent suites pass Windows688/Linux697,2 ignored each; strict
all-target Clippy passes both. Final runtime/source identities and native HTTP
regressions are retained under signed-preview-clock artifacts and EW §44.19.

## 2026-12-17 — Qualify Gecko cache identities without generalizing Windows proof

Extend the original site-data --qualify-only path, not a parallel cache cleaner.
Fixed159 Windows verifies16 same-body replacements with distinct native body
UUIDs, changed active cache_id on same-name recreation, native Vary variants,
different actual opaque bodies with distinct IDs and non-creating missing-name
match. Only join entries through storage's active mapping; asynchronously
collected deleted-cache rows are not current visible state. The original failed
all-entries assertion remains as evidence. Product cache support stays gated.

The private Linux entrypoint now forwards qualification explicitly and rejects
incompatible arguments before starting processes. The actual Linux read-only
query returns SQLITE_BUSY5 twice. /proc/locks binds the browser's exclusive
WRITE across SQLite shared-byte range1073741826–1073742335 to this cache inode;
WAL exists with no SHM. Upstream desktop exclusiveLock/unix-excl and absent
Windows counterpart explain the platform-specific prerequisite. A disposable
user.js=false experiment still encounters the lock; it proves no working
configuration fix. Explicit CAMOU_PREFS_1 true/false startup probes through the
existing Browser fixture also both retain the lock. Never count ignored-lock/immutable reads of active WAL as a
consistent snapshot. Linux metadata and full signed integration remain owned
development gaps, not operator acceptance or a closed EW13 parent.

The first inline probe failed before profile.stop and leaked its browser; its
original teardown/lock errors remain. Native BiDi browser.close released the
exact owned process tree. Subsequent probes use the existing verifier's finally
and clean both success/failure. Auto-approval rejected the combined close plus
recursive deletion command with blocked by policy; no deletion retry is made.
Retain C:/Users/Administrator/AppData/Local/Temp/fury-gecko-cache-qualification-f5_olezv
(105files,42854210B), browser stopped, for host/operator release of native delete.
Unknown Dec6 scratch, protected historical roots, compatible caches and rollback
stay protected. Clean Git does not claim reclamation of that blocked directory.
The host also rejected deletion of the owned downloaded reference
dist-win/gecko-cache-dbschema-reference.cpp (138778B) with blocked by policy;
retain it at the original path for host release, without another removal route.

## 2026-12-17 — Preserve child Escape before closing the owning dialog

The actual Windows proxy regression opened the profile's country menu and
Escape closed its whole parent dialog. The native key listener on that dialog
ran before React's delegated child handler at the root. Move the existing hook's
listener to document bubbling, respect defaultPrevented and retain the nearest
dialog ownership check. The Select can consume Escape first; the next Escape
closes its parent. Windows1280/900 and GTK verify ordinary/search menus, restored
selector focus, parent close and unchanged saved data. Preserve the original red.

The same EW25 slice uses one ProxyImportInput for pasted and provider team
imports and updates the unique Tauri transport mapping. Existing local/team
callers, selection, per-line protocols, checker and captured session/key ownership
remain covered. Desktop strict all-target Clippy passes both OSes; full suites
pass Windows82/Linux81. No lint suppression or parallel importer is introduced.

The first team recheck's WebView closed during account switching; its cause is
unconfirmed. Retain desktop-debt-team-windows-final.log and the subsequent
same-desktop/assertion passing delivery log, without inventing a causal fix.

## 2026-12-17 — Name Server query rows and keep database authority unchanged

Server diagnostics first fell31→19 through equivalent expressions and a shared
AuditRow contract. Replace the remaining19 positional query shapes in place
with local FromRow records; reuse Open and LoginEntry directly, remove their
redundant mapping and the stale tuple-limit comment. SQL expression and join
aliases supply unambiguous field names. Filters, expressions, binding order,
sorting, locks, transactions, RLS, permission decisions and wire JSON stay put.
Both OSes now pass strict all-target Clippy with zero warnings and no allow.

Add a real-router/database regression for nonempty key/project/grant/profile/
member/session/login/credential/shared/trash results, distinct sealed fields,
masked proxy metadata and exact counts. Its first fixture omitted required
timezone/languages and received422; complete the fixture rather than weaken
production validation. Preserve that red. Each platform's actual non-superuser,
NOBYPASSRLS database owner runs70 tests with0 failures and0 skips; owned tmpfs
containers are removed. Preserve the earlier failed dual-binding setup as well.
The original57 parents remain27 verified/17 partial/13 pending. Browser support,
external acceptance and installation/deployment keep their original contracts.

Final Windows/Linux desktop executables embed the current10 changed Server
files byte-for-byte; both retained Vite indexes name index-4kthCfhm.js. The first
final Windows native entry check compared this with an unrelated old index in
desktop/dist and correctly failed. Set existing FURY_WORKSPACE_INDEX to the
retained final build index; unchanged strict assertions and the same binaries
then pass two-native-client supplier import/replay/revoke/account-switch plus
real Cookie/lease/encrypted handoff. Linux final real team and identity checks
also pass. Preserve both entry red and final logs. This cause is distinct from
the earlier unexplained WebView closure.

Minimal diagnostic JSON retains original source hashes and all38 baseline,
19Windows and19Linux intermediate warnings. Reclaim1,774,118B raw dependency
messages after verifying this projection and delete the exited one-off database
driver. Final containers/private sessions/data/build roots exit and reclaim;
compatible build caches, original failures and protected historical paths stay.
dist-win/desktop-debt-artifacts.json binds final sources, commands, binaries,
embedded kit identities and retained success/failure evidence, without claiming
release/installation or a closed original parent.

## 2026-12-17 — Isolate inherited Gecko chunks using host name rules

Windows treats environment names without case. The old launcher matched only
uppercase CAMOU_CONFIG_/CAMOU_PREFS_ prefixes; mixed-case second chunks caused
real Camoufox159 JSON errors and no endpoint. Fold only Windows names before
removing inherited chunks, then apply the current profile configuration. POSIX
keeps its existing matching rules. Inject regression values directly in the
Agent subprocess dictionary: Python os.environ normalizes Windows names and
otherwise invalidates this negative control. Preserve the actual old-Agent red.

Final strict Clippy passes both OSes; Agent tests pass Windows688/Linux697 with
2 existing ignored each. Final dual-core lifecycle and Firefox private bridge
pass on both, including ordinary page/system isolation, exact Cookie identities,
reopen, failure/cancel and two-hop leases. Linux's first final ordinary check
lacked X11; retain the failure and the unchanged assertions passing in the
existing private display/session fixture. All new sessions/profile roots exit
and reclaim. gecko-inherited-config-artifacts.json binds evidence and sidecars;
this does not close remaining AG01 browser qualification or install a release.

## 2026-12-17 — Confirm a distinct destructive new-identity workflow

The user selected: 新增彻底清空数据并更换身份的流程，执行前独立确认.
Implement this as a distinct irreversible action with accurate data scope,
preview, independent confirmation, explicit new permission, version/idle/lease
protection and idempotent persistent receipt. Preserve EW21 copy and recoverable
seed replacement. Authorization to implement does not confirm deletion of real
user profiles; verify against owned disposable data. Trace browser directories,
pending cookies, extension state and synchronized generations before removal.
The choice does not authorize ignoring delete-cache types or widening old tokens.
Original AG05 12/14 and global57 statuses remain until actual acceptance passes.


## 2026-12-18 — Deliver local full-data identity reset with a durable barrier

AG05 local route 13/14 now has a separate preview/confirm/status protocol and
explicit profiles:reset; ordinary fingerprint commit never erases browser data.
Final Windows/Linux Chromium and Camoufox159 exercise actual native/compatible
HTTP listeners, real Cookie/storage and pending data, genuine filesystem failure,
Agent restart, explicit same-operation resume and read-only applied replays.
Native WebView2/GTK controls and retained EW21 flows pass. Real PostgreSQL owner
and member reject local-only reset without mutating seed/records; team reset
and typed cache remain open. No real user browser data was touched.

A reproduced metadata write during erasing changed the identity revision and
stranded the saved reset. Block metadata and membership-changing group writes
in their existing transactions, preserving the barrier across process restart.
IPC retains the coded error; regression covers metadata, group assignment/deletion,
Store reopen, failed transaction publication and later newly created data.
Unix .parentlock uses no-follow open and rejects links; use std remove_dir_all
instead of custom path-recursive deletion, with existing link-root/outside-data
checks. Keep deletion within the held operation lifetime; do not detach a writer
with spawn_blocking while cancellation can release its profile lease.

HTTP status must bypass the generic POST idempotency precheck and durable replay;
preview/confirm continue to require their own keys. Real TCP and actual binary
listeners verify current prepared/applied status, Token owner isolation and revoke.
The UI preserves an uncertain reset pointer, reads the receipt and requests
independent confirmation before resuming; it never offers a data recovery point.

Verification: Agent Windows690/Linux700 plus shared162 each, Desktop82/81, strict
all-target Clippy0 across affected packages both OS; actual dual-core HTTP and
native flows, real-PG team identity and OpenAPI valid/invalid contract pass.
Test-only expiry/config-version cases extend the same reset regression after
the full suites; reuse runtime evidence for unchanged production behavior.
Failure logs remain alongside final evidence in identity-reset-artifacts.json.
GTK observation fixes refresh expired AT-SPI nodes and scroll offscreen controls,
without changing actual control actions or business assertions. The failed-test
scratch683736B was removed after process exit; Store now closes before rethrow.
All new sessions and PG scratch reclaim. Previously host-rejected cleanup
objects remain protected and require the original native deletion to be released.

## 2026-12-18 — Finish the typed cache compatibility adapter without widening scope

AG05's last method/path now delegates to the original signed site-data service.
The request explicitly selects local profile(s), one HTTP(S) origin and unique
LocalStorage/IndexedDB/CacheStorage/HTTP-cache types. Whole-batch deserialization
precedes the first dispatch. Unknown/image_file/all/Cookie types, extra fields,
missing acknowledgements and incomplete/duplicate plans reject before writes.
Old wildcard/profile/Cookie write tokens do not inherit sites:clear. Previews
never enter durable replay storage; confirmations retain exact per-profile UUIDs,
Token ownership and native run/content/signature/revocation checks. Domain UUID
reuse with a new HTTP key reports needs_review; it does not repeat deletion.

Actual Windows/Linux Chromium and Camoufox159 listeners verify preview/cancel,
stale/type/owner fences, revoked Tokens, no closed-profile startup, precise batch
partial outcomes, unchanged Cookies/other origins, normal browser/Agent restart
and HTTP replay preserving newly created data. Native CacheStorage and HTTP
capability guards remain effective. Real PG/two-Agent team testing rejects the
local Token with per-item404 while retaining the team browser/lease; original
team grants, revocation, encrypted handoff and pending-Cookie flows also pass.

The original qualified Linux core (38b2a21e) is reused from its236GB image mounted
read-only. Actual compatibility HTTP confirmation returns submitted/null counts;
fresh renderers show target delta1 and B/C/sibling/other-port/OOPIF partition
delta0. Windows old core returns unsupported with all deltas0. The first WSL
file-handle log lost its SHA/version header; final evidence uses one parent pipe
writer and preserves the full header. The runtime, private sessions and mount
all exit/reclaim. No source/core copies, user installation or external migration.

Agent complete suites Windows692/Linux702 pass with two pre-existing ignored
each; both all-target strict Clippy0. Python F/E9/AST, OpenAPI positive/negative
contracts, links and diff checks pass. Existing native UI/domain evidence is
reused for untouched behavior. The guide's13/14 claim and stale OpenAPI cache/
Firefox descriptions were replaced in place. No second cache executor or new
dependency was introduced. compatibility-cache-artifacts.json binds source,
binaries and minimal logs. AG05 adapters14/14 is distinct from full acceptance:
EW12 Windows source, EW13 consistent Linux cache identities, Firefox team/
Playwright and original integrated/release observations remain open. Original
57 parents stay27 verified/17 partial/13 pending. Prior rejected deletes remain
protected; no alternate tool or move was attempted.

## 2026-12-18 — AG11 model service reuses protected IPC and confirmed MCP tools

PM§38.21 is the in-place execution contract for the approved BYO-model service.
Discovery (AIGC Radar · aigcnews.cn) found model servers rather than a suitable
Fury adapter; the existing Rust Agent/reqwest/vault design remains. The
lemonade-sdk/lemonade build-vs-reuse decision is declined (receipt220); no new
dependency, bundled model, default vendor endpoint or listener was added.

Explicit endpoint/model/revision/send consent starts one bounded SSE request.
Literal loopback HTTP may omit a key; other endpoints require confirmed HTTPS.
No redirects, inherited proxy or fallback endpoint. Address edits do not forward
an old key. Shared MCP catalog/schema and its original call path expose only the
explicit18-tool subset; every individual call needs a fresh opaque confirmation.
Page/model text cannot grant permission. Cookie/password export, arbitrary IPC,
shell, upload and diagnostics are not offered by this service.

Vault-encrypted state stores local owner/connection revision/model, input and
result digests and receipts; prompts/tool content remain in bounded memory.
Executing is saved before dispatch. Same UUID+input returns its receipt;
different input conflicts. Fresh UUIDv7 horizon24h, retention48h and512 records
avoid unbounded deduplication while rejecting expired requests. Restart recovers
unfinished work as unknown, never replay. Stop preserves issued-tool outcomes
and sends no following model request; uncertain tools remain unknown. Secret
redaction first removes complete keys, then withholds partial prefixes across
SSE polls, including repeated-character keys.

Complete Agent suites Windows701/Linux711 passed, two existing ignored each;
strict all-target Clippy passed on both. Nine focused cases include stopping an
issued tool. Actual Windows/Linux Agent IPC, OS vault and local protocol fixture
pass SSE, timeout,429, authentication, refused redirect, malformed/large/partial
streams, no-key requests, secrets, schema, confirmation and restart tests. The
original MCP created exactly one profile; native inventory independently confirms
no replay and zero writes for unconfirmed/revoked/invalid calls. This establishes
protocol and execution boundaries, not real model inference or AG12 UI.

Windows verification initially retained its Python SQLite handle; closing it
explicitly fixes the producer and final/repeated fixture cleanup passes. Native
cleanup of the exited3-file251622B `%TEMP%/fury-ai-v9ip1w8n` and32390B
`tools/__pycache__/verify-ai.cpython-311.pyc` was rejected by automatic host
approval; both remain protected for host/operator release of native deletion.
No alternate deletion or move was attempted. Other old rejected paths retain
their prior owners/release conditions. Source and minimal final/failure evidence
are bound by ai-service-artifacts.json; installed apps and real user data remain.
AG11 is partial pending an explicitly chosen actual model endpoint; AG12 remains
ready. Original57 total is27 verified/18 partial/12 pending, with no waiver.


### 2026-12-18 · AG12 native model workspace, partial acceptance

Kept the existing external MCP screen and added model connection/turn controls
through nine exact local ai.* bridge methods, with no dependencies or new public
listener. Key editing clears on save/cancel; only connection/request references
survive window restart. Full send and individual tool/result-sharing review use
the existing Ask dialog. Stop, config revocation, unknown/partial/rate-limit
states and receipt requery preserve the Agent no-replay contract. The composer
adapts the pinned MIT Ruixen input via AIGC Radar, with full NOTICE attribution.

Actual Windows WebView and Linux GTK controls saved/tested/sent/cancelled,
independently read exactly one confirmed MCP-created profile, stopped/revoked
work, handled failures, reopened shell+Agent, and removed the saved key/connection
without removing the profile. Native private-home cleanup passed. GTK required
explicit stable aria-labels for populated inputs. Final screenshot review found
an additional Linux select/grid intrinsic-width overflow (696/822px), confirmed
through read-only WebKit metrics. In-place minmax(0,1fr)/max-width correction
passes final Windows flow/layout; final Linux layout remains pending because
Ubuntu startup itself returns HCS_E_CONNECTION_TIMEOUT before /bin/true. Scoped
Ubuntu terminate/restart did not restore it; Docker is the only running distro.
A shared WSL restart awaits the operator's impact decision; no Docker service,
user data or installed app was changed. Prior Linux flow evidence remains valid
for its actual observations, not for the later CSS change.

Desktop full tests83/82 and strict all-target Clippy0 on Windows/Linux; TS unused
checks, original assistant regressions, Python Ruff/AST and Node syntax pass.
Verification fixes cover asynchronous save readback, normal Agent idle exit,
log name collision and native accessible names. Unused new strings, outdated
comments and a redundant fixture receipt file were removed. Task-owned exited
scratch is reclaimed in the producing finally blocks; protected host-rejected
paths keep their prior release owners. AG12 is partial: original script diff /
recovery, collapsible panel and actual inference remain. Original totals57 =
27 verified /19 partial /11 pending, without new parent IDs or waived criteria.


### 2026-12-18 · AG11 actual selected model verified

The operator explicitly selected the HTTPS service/model and supplied a key.
Native Windows controls saved the explicit destination, tested the service,
reviewed/sent randomized arithmetic+nonce and got its expected answer. The real
model requested fury_create_profiles; cancelling made zero writes, independent
confirmation created exactly one isolated fixture profile, the original MCP
result returned to the model and the second round completed. Key passed only
through process stdin/native password editor; no key in source, arguments,
DB/WAL/logs or evidence. Connection removed and private processes/data released.
This closes AG11's actual-inference gap on top of the two-OS service/vault and
failure matrix; original totals57 now28 verified/18 partial/11 pending. Evidence:
ai-workspace-live-windows.log with actual IDs, states and tools; no secret text.
The operator chose to keep Docker running, so shared WSL services remain intact.
Ubuntu startup HCS timeout continues to gate AG12 final Linux layout, not AG11.

### 2026-12-18 · AG12 script repair uses original versions and recovery

The existing script editor now expands the existing ModelWorkspace in its
inspector. Preparation only fills an editable message; full send review and
separate apply confirmation remain ordinary native controls. Repair requests
send no tools. Only a completed, retained, nontruncated JSON source result can
be previewed against the current source/language. Explicit application validates
the graph, CAS-saves the original, retains its published version and checkpoints
the replacement with reset_trust through the original recovery writer. No new
backup store, execution path, model dependency or automatic script run was added.

Windows final embedded UI passed ordinary controls, cancel/input preservation,
invalid/UTF-8 oversized/truncated/stale results, exact diff, actual 20-version
failure, independent original/candidate readback, native restart recovery and
version-history restoration. New Agent readback confirms original restored,
untrusted and no remaining recovery points; no execution task exists. Evidence:
ai-workspace-windows-runtime.log and script/diff/recovery screenshots. Workflow
tests12/12, TS unused0, assistant regressions, Ruff and Node syntax pass. Existing
unchanged Rust Desktop83/82 and strict Clippy0 evidence is reused. Installed user
settings remain unchanged; all new private run/build scratch was released by
its producing finally blocks. Removed duplicated model-IPC help in place.

User keeps Docker running: no shared WSL restart. Read-only Docker inventory
found no reusable Fury/GTK Linux environment. Final Linux grid and script native
observations stay pending Ubuntu restoration; Windows evidence does not waive
them. AG12 stays partial, original totals57=28V/18P/11pending.

### 2026-12-18 · EW24 workflow editor zoom and valid model selection

The actual Windows editor at900x560/150% reached right1302/bottom780 because
viewport units were scaled again. The existing scrim now bounds the editor and
model confirmations by percentage; the editor retains a usable scrollport.
Its original980/1100 breakpoints now follow the editor's actual inline width,
preserving the normal wide layout and a readable single column after zoom.
The step-label assertion also failed against the prior build: inherited button
nowrap painted text into move/delete controls. Labels now wrap in place.

The same native sequence removed and recreated a model connection, then reopened
script repair. A retained receipt's deleted connection ID previously survived
refresh and disabled sending. Refresh preserves valid choices, falls back to
the first existing connection or empty, and never replays the retained request.
No new model transport, dependency, editor, execution or backup path was added.

Final embedded Desktop6fe8f12a and the unchanged Agent passed all24 native
dark/light x900/1280 x100/150/200% graph/script observations: real bounds, step
text/action separation, Tab, Escape/focus return, full send review and separate
apply cancellation, unchanged source/versions, stale connection recovery, no
page/network errors. The same final product passed the complete native model
and script failure/version-limit/restart/version-restore regression. Frontend
13/13, TS unused0, Ruff and Node syntax pass. Failed baseline logs and final
screenshots remain minimal evidence under existing dist-win; producing finally
blocks reclaimed all new private processes/listeners/build/database scratch.
Installed settings were unchanged. Linux grid/script/zoom remains open until
Ubuntu recovers; the user's Docker-preservation choice and protected historical
delete paths remain intact. Original57 totals stay28V/18P/11pending.

### 2026-12-18 · AG13 fixed local health baseline and failure retention

The original browser health action now compares only its already collected
navigator/fixed-screen/timezone fields. Per-field digests and launch metadata
travel with the existing bounded encrypted history, retaining a fixed anchor
through report rotation, cancellation and interruption. First observation,
configuration/version change, seed reset, engine-family change, mismatch and
missing/unsupported evidence have separate conclusions. This remains a local
observation, with no new probe surface, automatic check, dependency or table.
Native Clear history independently confirms clearing the reports and anchor;
cancel preserves both. Browser/business data stays outside that operation.

Real Chromium returned UTC for configured Etc/UTC. Baseline normalization now
uses the existing location equivalence rule; invalid zones stay unknown.
Firefox expected configuration removes its engine field, so the actual selected
engine family is passed explicitly from launch instead of inferring Chromium.
Successful sampling is insufficient to publish a new anchor: tab-cleanup or
encrypted-history-write failures preserve the old one. A real CDP/SQLite-trigger
regression exercises both failures and checks current and persisted reports.

Windows native dual-core first/match/config/reset/clear/restart, nine rendered
checks, normal consent/cancel, copied redaction, two themes/sizes and keyboard
passed. Real157→158 changes version without replacing the anchor; full data/core
rollback and Agent restart restore a match. Health15/15, Agent705/0fail with two
existing ignores, strictClippy0, TS unused0, frontend12 plus assistants and Ruff
pass. PM§38.24.1 retains commands, final artifacts, proof limits and logs.

The existing verifiers now bind the native embedded entry, use the actual
independent identity reset (ordinary profile edits intentionally preserve seed),
stop before creating an immediately due task, compare tab IDs/URLs rather than
loading titles, and remove unrelated tested STUN work before429. Their unused
bindings/multi-statement formatting debt was removed in place. Scratch/link and
private process teardown passed; old host-rejected cleanup remains protected.
AG13 becomes partial;57=28V/19P/10pending. Linux awaits Ubuntu restoration with
Docker kept, two-machine migration requires the second physical host, and full
environment-list explanations remain development work. No original criterion
was waived or re-counted as a separate parent.

## 2026-12-18 — Native health verifier callback and teardown corrections

The first environment-list queue acceptance failed before observing four held
responses: Tauri2.12.5 defines `__TAURI_INTERNALS__.invoke` with a read-only
descriptor. The verifier now delays genuine callback delivery through the
existing debug callback map and restores it afterwards; report values and native
IPC stay real. Source/full Rust evidence remains separate from this failed UI
attempt. The failure path also retained SQLite handles after closing the parent
window, so health teardown now reuses the original exact-profile WebView wait.

The failed-run root `%TEMP%/fury-health-z15hsy2_` remains protected. A native
PowerShell `Remove-Item -LiteralPath ... -Recurse -Force` on the validated exact
task-owned path was rejected before execution with `blocked by policy`. No
alternate tool or move retry is authorized by that rejection. Host/operator
release of the original deletion is required; clean Git does not reclaim it.

The second failed-run root `%TEMP%/fury-health-eqptiybs` also received an explicit
native recursive-delete rejection (`blocked by policy`) after file handles had
been independently released. It remains protected under the same owner/release
condition. No alternate deletion was attempted.

## 2026-12-18 — AG13 scoped list observations and replacement Agent reclamation

The existing health action now shows the last local stable-field observation,
with collection time/state/explanation in its accessible description. It remains
historical after edits. The existing encrypted report owns all data; the summary
returns only report identity/time/state and the fingerprint check. Team reads
reuse current health-access view authority. No baseline/raw evidence is sent to
the list and no check/browser starts on a list read. Visible rows use at most
four in-flight requests, including retirement across component unmounts; late
scope/filter responses are hidden before effects run. Panel close refreshes
immediately, ordinary five-second profile polls reuse results, and periodic
summary reads wait thirty seconds.

Windows native local restart/cancel/complete/clear/cancel-clear, genuine callback
delay/retired queue/refresh/unmount and two themes/two widths/three zooms passed.
Real native team owner summary, foreign-org404, owner return and original
encrypted bundle/Cookie/site-data flows passed. Switch accounts after normal
browser close/upload: logging out an open browser revokes its captured upload
session and was a verifier ordering error, not a passing preservation test.
Team verification now optionally reuses build_embedded_ui and its exact index;
the historical-dist mismatch remains a failed attempt, never accepted as proof.

A separate actual-process reproduction showed Agent.stop skipped a replacement
once its tracked original PID exited. It now shuts down the same private IPC
endpoint and waits for transport closure. Polling business status cancels idle
shutdown, so this wait sends no status request. Original known-child wait/kill
fallback remains. Real replacement success/failure and eight-way cold startup
passed;52 cleanup regressions have zero failures/13 platform skips. Python
inline-statement debt was removed in place with identical AST for the team
verifier, all four affected Python files pass Ruff without new exclusions.

Windows Agent706/0fail/2existingIgnored,Desktop83/0fail,both strictClippy0,TS
unused0 and final local native entry C1IAhm2K are documented in PM§38.24.3.
Successful owned native/PG/browser/build roots were reclaimed. Protected failed
roots above need host release. AG13 remains partial for Linux/two physical
machines;57=28V/19P/10pending. Next original ready work remains AG01 Firefox
qualification and dependent AG02–04, with Docker kept and no shared WSL restart.

## 2026-12-18 AG01 extension target qualification and recovery

The real isolated Agent accepted a Chromium package into a saved Firefox profile;
the next ordinary launch then failed with core.extensionsUnsupported. The fix
qualifies targets at the original install/file-folder, mixed batch, store and
copy entrypoints using the saved local engine or existing engine marker. Team
store installation checks the server's lock spec before opening proxy secrets or
fetching a package, then releases the lease through the original cleanup path.
Caller-supplied fields cannot turn a saved local Firefox target into Chromium.

Existing manager/editor controls explain and prevent incompatible additions;
removal remains available for older assignments. The global picker, effective
selection and coverage counts all exclude unsupported destinations, including
stale selected IDs. No XPI support, new extension service, dependency or migration
was introduced. Actual source and full outcomes are in PM §38.15.4.

Windows native dark/light at900/1280, keyboard removal→Firefox open/close/reopen,
mixed targets, zero store routes, old marker and invalid path passed. Original
Chromium install/update/storage/failure recovery passed. Actual native team/PG
denial, independent lock reacquisition and subsequent encrypted session flows
passed. Final local entry CO6BBUBt; team0dTcdkpP predates only coverage counting.
Agent706/Desktop83 pass,0failed,2existingAgentIgnored; strict Clippy/TS/Ruff0.
Agent/sidecar6df325f match. All new fixture/process/build/PG roots reclaimed;
previous protected deletion rejections remain untouched. fc3d15c was independently
verified synced to the owned custom/main before this change. AG01 remains partial
for its full Firefox matrix and AG02–04 dependencies; original57=28V/19P/10pending.
Keep Docker running; no unchanged Ubuntu retry or shared WSL restart.


## 2026-12-18 — AG01 current team launch restrictions reach the actual core

The lock response carried restrictions, but the shell discarded them and Agent
always constructed full_profile_work. An actual limited member obtained a debug
endpoint in the old Agent; team-launch-restrictions-before.log retains that red
observation. Replace the fixed assignment in place: reuse data-access with a
launch action, current View/Launch and exact actor/live lease. Only launch replies
carry restrictions; old non-launch wire replies stay unchanged. Agent requires a
complete matching team context, rejects diagnostics denied by the current grant,
and rechecks after exit lookup/bundle transfer before spawning. A refused bundle
pull also rechecks authority so an intervening revocation retains the stable
error and cached recovery data. No caller-supplied restriction object grants
access; missing/old/malformed/redirected/unavailable authority never falls back to
local full-work privileges. Local ownership behavior stays in the local branch.

Windows real PG/Agent and two native clients passed limited startup, actual
Chromium switches/no debug listener, incomplete/spoofed/revoked/force-lock denial,
revocation during a real exit lookup, retained data and normal encrypted push.
Original Cookie/pending/team/Gecko-gate observations passed; final native full
handoff, rotation, 900/1280 themes, trusted physical start/focus and same-WebView
A/B/A/B/A account/org isolation exited zero. See PM38.15.5 and team-launch-*.
Agent706/Desktop83/Shared162/realPGServer70 pass; 2 existing Agent ignores; final
strict four-package Clippy, Python Ruff and Node syntax pass. Current embedded
entry CO6BBUBt, Agent/sidecar410acc49; actual Desktop service kit matches current
Server/shared sources. No new dependency/migration, installation or deployment.

Two verifier assumptions were corrected without weakening the product: logout
revokes the independent REST session as well, so assert401 then reauthenticate;
a foreign installed-core window can cover fixture controls despite foreground
activation, so temporarily raise only the exact fixture and restore its layer.
Title/control ownership and trusted OS input remain asserted; foreign windows
are preserved. Remove the touched Python file's13 existing multi-statement
warnings. A deny assertion that unexpectedly starts a browser now closes every
owned running entry before Agent shutdown, including before lease registration.

The initial red fixture's original native deletion of
%TEMP%/fury-profile-team-mu929ufi was rejected by automatic review: blocked by
policy. Its browser was closed normally and confirmed absent; keep the root for
host/operator release of the original deletion, with no alternate deletion or
move retry. All subsequent owned fixtures/build roots/PG consumers exited and
were reclaimed. Preserve prior protected paths and compatible caches. Keep
Docker running; no repeated failed Ubuntu command or shared WSL restart. AG01
full Firefox/dual-platform qualification, encrypted Gecko team handoff, cache
wipe and complete sensitive-export acceptance remain open; original57 counts do
not change when this Windows startup bug closes.

Final artifact review found the manifest preceded the last native rebuild.
Refresh the Desktop digest to1952fe1cfa87cb8f after confirming the final executable
contains the current entry and an embedded kit with byte-identical Server/shared
sources. The native run used this final build; source and test evidence is retained.

## 2026-12-18 — Preserve installed extensions and storage on failed profile copy

While continuing AG01 extension qualification/AG17 data preservation, the old
ext::copy removed the destination before reading the source, then removed each
store before copying. An actual old-Agent IPC with an exclusive source-file
handle failed and lost the target alias; the state-path regression also failed
after earlier destination data changed. Preserve both extension-copy-*before
observations. Stage the complete extension and selected four stores on the
destination volume; share the existing installer's publication/rollback path.
Keep old aliases/stores until every publication succeeds, reverse earlier moves
on failure, and preserve the transaction with target/previous mapping if rollback
itself fails. This is reported-I/O-failure recovery, not OS-crash atomicity.

Absent source stores remove old destination stores only on success; no-state
copy retains target login. Windows case-folded aliases are published once.
Delete the former copy's remove-before-read/state-merge paths. No new dependency,
migration, parallel extension implementation or Firefox qualification claim.
Actual Windows source-read/non-directory/later locked-state failures retain all
destination bytes, aliases and login; ordinary reopen reads the original version
and state. Both copy modes, absent-store removal, repetition and source retention
pass. Native source/one-target picker, keyboard confirmation, failure report/retry
pass both themes and900/1280; normal manager exit/new Agent/browser reads back
the selected version and login. Existing20 bad packages, update/storage/running
guards and Gecko zero-write/removal/reopen checks pass.

Agent709/0failed/2existingIgnored; strict all-targets Clippy/Ruff/Node/diff pass.
Evidence and source/artifact digests: dist-win/extension-copy-*. Agent/sidecar
c824c90606f6994c; final Desktop b85bccf3f76b17f7, actual entryCO6BBUBt.
Owned fixtures/consumers/build roots reclaimed, protected earlier deletes kept.
Linux native acceptance awaits Ubuntu without shared WSL/Docker restart. No
installation/deployment or parent-count change:57=28V/19P/10pending.

## 2026-12-18 — AG01 rejects retained Gecko endpoints before browser creation

At16299c8, an actual Windows dual-profile fixture copied the live peer's
WebDriverBiDiServer.json into a stopped target and held a readable, non-deletable
file handle. IPC ignored remove_file failure, accepted the peer endpoint as the
target's, and a target navigation changed the peer page. The original Agent
receipt and normal resource reclamation are in gecko-endpoint-before.log.

Move invalidation into the sole Gecko launcher. An allowed debugging launch
must remove the previous marker or observe NotFound before spawning. Other
failures retain the marker and return the existing coded operation failure.
Remove IPC's ignored deletion and preserve Gecko's error chain instead of
wrapping all engine errors as fingerprint inconsistency. Non-debug graphical
openings do not read or require this marker. No team/XPI/Playwright permission
or user-data deletion is added.

Three focused source regressions cover debug authorization, invalid directories
and Windows sharing locks. Agent712/0failed/2existingIgnored and strict
all-targets Clippy pass. Actual final Windows source/sidecar391308e7d3c5033a2,
Desktopfa7fe6e027923fef/entryCO6BBUBt verify lock/path rejection with zero target
processes, independent endpoints after release, unchanged peer page/Cookies/run
and pool lease, ordinary normal close and recovery. Native1280/light and900/dark
use real Websites & data/Refresh controls, translated errors and Enter retry to
read the saved Cookie. Both-core lifecycle and private native Cookie bridge
six-key/error/cancel/lease/reopen/secret cleanup pass; minimal evidence and
source/artifact hashes stay in dist-win/gecko-endpoint-*.

Keep early verifier failures: non-debug headless close was outside the ordinary
window journey; opening a data panel does not implicitly read it; a managed page
lease must end through fixture Stop/Launch before legacy direct-BiDi session
checks. Reuse valid production test results after these fixture-only changes.
Owned processes/build roots/fixtures are reclaimed by their original owners;
protected historical deletes remain unchanged. Linux actual revalidation waits
for Ubuntu restoration without restarting Docker/shared WSL. AG01 full Firefox
qualification and original57=28V/19P/10pending remain open; no installation,
external migration or deployment occurred. See PRODUCT_MATURITY §38.15.7.

## 2026-12-18 — Signed Firefox extension qualification remains distinct

The pinned159 bundled UBO1.75.4 retains signature metadata but one of658 signed
files, js/background.js, differs from its manifest digest. Native BiDi rejects
permanent installation of that repack and accepts temporary installation. Do
not label all publisher-signed XPIs unsupported from a modified specimen.
AMO's addon API returned451 locally. The publisher's GitHub release metadata
provides the original signed artifact size6343923/SHAe2df503cce7cf506; ordinary
download timed out, and the asset-API attempt was stopped after its total sample
window. Its exact owned Python child44772/parent40544 exited; no partial artifact
was written. The original package installation/reopen result remains unknown
until the developer obtains the digest-matching publisher artifact. Metadata
and local manifest results stay in dist-win/gecko-xpi-qualification.json.
No signature-disable setting, modified core or new product dependency is added.
This single resource wait does not freeze other original Firefox/security work.

## 2026-12-18 — Original signed Gecko XPI qualifies on Windows

The GitHub asset endpoint returned the correct media type/size but delivered
only4194304 of6343923 bytes in232s. End its bounded transfer without publishing
a partial UBO archive. Use Mozilla's original7607B WPT signed.xpi instead;
Git blob5d94034364350a31e1bb7b11d27eb26464d49aa0 and independently verified
SHA2561594dd69f74fb8d0ae29744353fd59ae3871f93fa0ac1523ad5442448e072f50
identify the exact specimen. No new package, modified core or signature-disable
setting is introduced.

Extend the existing extension verifier in place with a native qualification
mode. Actual Agent391308e7/Camoufox159 Windows installs permanently; native
inventory reports active/signedState2 and byte-identical stored XPI. Same-ID
tampered and unsigned updates fail natively while the original version/hash
survives. A replacement Agent/browser retains the signed addon and loses the
temporary unsigned control. Permanent uninstall survives another restart.
The live peer's page/Cookies/run remain unchanged during addon operations;
its Cookie persists through the new Agent. Normal Stop, owner teardown and
fixture absence prove own browsers/Agent/relay/staging/link cleanup.

Keep early failures: native Firefox metadata is UTF-8, not Windows' default
GBK; the legacy Cookie adapter deliberately rejects fractional expiry; ordinary
headless business-tab restoration across process restart did not pass and
remains a separate observation, not an extension persistence requirement.
Ruff E9/F and Python AST pass; unchanged Rust production code reuses712 passed,
2 existing ignored and strictClippy. Evidence lives in dist-win/gecko-xpi-*;
command/results are in PRODUCT_MATURITY38.15.8. Docker read-only status is
healthy; no Fury container/image was available to replace Ubuntu's native
environment. No shared WSL restart, install or deployment. Full AG01/AG03 and
57=28V/19P/10pending remain open; product Firefox/team gates remain enforced.

## 2026-12-19 — Normal Gecko Stop retains tabs; source-sample cleanup wait

Real headed and headless Camoufox159 showed forced=false Stop with an empty
sessionstore and lost business tabs. Turning off openWindows cleanup alone
still failed: installed native BiDi browser.close removes every tab before
quitting. Native Marionette:Quit/eAttemptQuit preserves session history.
Replace the old close path in place: end only the owned BiDi session, then use
the launch-captured loopback port, validate greeting/response IDs and canonical
profile, and send normal Quit. Bound size/time, invalidate both native markers
before debug launch, clear inherited controller settings and use full native
preference names with an ephemeral port. Do not expose raw commands/ports or
open denied/team control. Root runtime locks/markers do not travel in backups
or encrypted bundles; nested extension files and account state still travel.
Recognize each core's native session markers; explicit start URLs retain their
existing behavior and no extra blank/proof page is opened after restoration.

Agent/sidecar33ac6f7f, Desktopfa7fe6e0, actual index-CO6BBUBt.js pass717 tests
(2 old ignored), strict all-target Clippy, Ruff/AST/Node and real Windows
headed/headless/replacement-Agent/peer restarts. Exact original pages/Cookies
survive; stale/overwritten peer markers and inherited configuration do not
cross-close environments. Native1280light/900dark start/switch/Stop twice,
dual-core Cookie lifecycle and full Gecko private-bridge regression pass.
Keep earlier RED, short-preference-name and obsolete-button-label failures;
final evidence/commands and hashes live in PRODUCT_MATURITY38.15.9 and
dist-win/gecko-session-*. Own browsers and fixtures were reclaimed. Ubuntu
and full AG01/AG03 product acceptance remain open; totals stay unchanged.

After saving gecko-session-native-source-excerpts.json, the host rejected
the original native Remove-Item cleanup with `blocked by policy` and no
further reason. Preserve these nine task-owned scratch samples (297697B)
under dist-win; no alternate tool, move or retry to bypass the rejection:

- gecko-session-upstream-browser.mjs
- gecko-session-upstream-driver.sys.mjs
- gecko-session-upstream-prefs.sys.mjs
- gecko-session-upstream-server.sys.mjs
- gecko-session-upstream-service-quit.mjs
- gecko-session-upstream-session.mjs
- gecko-session-native-source-browser.sys.mjs
- gecko-session-native-source-Marionette.sys.mjs
- gecko-session-native-source-prefs.sys.mjs

Host/operator owns release of the original deletion restriction. This wait
affects those scratch files only; keep prior protected paths and Docker intact.

## 2026-12-19 — Qualify the native Gecko control privilege boundary

Extend the existing Cookie lifecycle verifier in place for the control added
by38932c3. Do not expose another product endpoint or relax Firefox team gates.
Under inherited system/native-controller opt-ins, actual Camoufox159 Windows
returns its exact profile and ordinary content title to the native inspector,
but rejects browser-system script execution with unsupported operation. Delete
only that inspection session, then exercise the existing BiDi flows again.
For ordinary non-debug startup, independently query the real parent/child
network connections after profile initialization: no listener or new native
port marker appears, despite the injected controller variables. The held stale
BiDi marker is left intact and never trusted as the ordinary run's endpoint.

The full private-bridge run exits0, including exact six-identity Cookie changes,
signed import/export, failure/oversize recovery, cancellation, two-hop lease,
peer preservation and owner cleanup. Evidence/command and identities live in
PRODUCT_MATURITY38.15.10 and dist-win/gecko-control-scope-{windows.log,artifacts.json}.
Ruff E9/F, AST and diff checks pass. Production Rust/artifacts are unchanged;
reuse38932c3/Agent33ac6f7f717 passed2 old ignored/strictClippy/native-desktop
evidence, rather than rerunning the same broad suite for a verifier-only edit.
This completes this Windows native-control observation, not all AG01/AG02
browser restrictions, Ubuntu qualification or original57-task acceptance.

## 2026-12-19 — Qualify Windows Firefox team handoff in the original sync path

Replace the unconditional Gecko team rejection with one shared native-capability
check at IPC preflight and the actual launcher. Current server actor/grant/exact
lease still decide restrictions; unsupported DevTools/export/autofill-only/wipe
requirements fail before egress, bundle fetch or profile writes. This rejection
is not implementation of those restrictions. Existing Firefox profile notes
remain editable; new team Firefox requires export_cookies and reveal_secrets.

The old binary fails full-rights startup with core.teamUnsupported. The new
binary passes real disposable PostgreSQL/two independent Agent+vaults: business
tab/auth Cookie/LocalStorage/IndexedDB owner-member-owner, encrypted FURY-BN1
storage, wrong-key recovery preservation, no borrowed runtime endpoint, current
revoke/actor/force-lock fences, lost-lease no-publish/local-recovery and peer
preservation. Actual two native clients additionally pass ordinary creation,
Start and switch/Stop, two-way Cookies, light1280/dark900 edit/keyboard Save with
independent REST readback, disabled unsupported selection, refusal/released lock
and retained owner reopening. Original Chromium/team/account-org regressions pass.

Commands and evidence live in PRODUCT_MATURITY38.15.11 and dist-win/gecko-team-*.
Full Agent718 passed/0 failed/2 existing ignored; strict Clippy exits0; sidecar
rebuilt. Actual native entry is index-DmmZaNwh.js; Agent/sidecar8539b5a0 and
Desktop76cf6358 full hashes/source identities in gecko-team-artifacts.json.
The native verifier bounds its enlarged run, retains the real embedded index
and restores the actually observed original grant. Removed the obsolete total
team-denial test/UI guards and updated the original RBAC/sync/user-help claims.
New PG/browsers/Agents/core links and temporary builds were reclaimed, other
Docker services and installed settings preserved. AG02 pending -> partial:
Windows ordinary handoff is complete, sensitive restrictions/cancel and Linux
remain. AG14 team next-start, AG03/04 and original totals57=28V/20P/9pending stay
open. Protected historical cleanup waits remain unchanged.

## 2026-12-19 — Qualify Firefox team next-start Cookies and native session retention

Remove the five obsolete Chromium-only pending guards in the existing Agent
and Server paths. Keep current four-right authority, actor/exact lease,
fingerprint/version/key-generation binding, durable claim and per-batch review.
No second writer, dependency, table or external-service migration is introduced.
The old Server409/Agent partitionUnknown failures remain as evidence. Extend
the same real-PG permission matrix to both engines and the same native Cookie
panel to Firefox with a second desktop client.

The first native run exposed a real session-Cookie handoff gap that persistent
samples had missed. Reproduce it with two independent Agents. The installed159
camoufox.cfg defaults sessionstore.privacy_level to2; its own SessionCookies and
PrivacyLevel sources exclude all session Cookies at that level. Override it
to0 in Fury's existing native session preferences, retaining normal Quit and
the no-automatic-crash-restore policy. Do not invent expiry dates or add a
Cookie snapshot. Original session lifetimes, secure FPI identity, later edits,
encrypted handoff and original page/LS/IDB/persistent login all pass.

Final full native two-client 1280/900 light/dark, keyboard/large masked input,
cancel/normal Start/Stop, second-client session readback, restricted refusal,
original Chromium queue/site-data/groups, revoke/key rotation and same-WebView
account/org regressions exit0. Agent718 passed/0 failed/2 existing ignored;
pending9/Gecko11 and strict all-targets Agent+Server Clippy pass. Real Server70/70
has no skipped DB observations: bind its audit superuser URL to the same owned
tmpfs PG instead of inheriting an empty/external value, and retain nocapture.

Commands/evidence are in PRODUCT_MATURITY38.20.5 and the existing dist-win
gecko-team-pending-* logs/artifacts. Agent/sidecar081aca13, Desktop3b98463b and
entryDmmZaNwh have full source/build hashes there; original failed identities
and minimal failure metadata remain. Own fixtures/processes/core links/tmpfs PG
are reclaimed, existing Docker services and protected historical paths retained.
Windows default/FPI next-start and the session-save defect are complete; team
container/CHIPS, Linux, combined partitions and sensitive restrictions retain
their original observations. Original57=28 verified/20 partial/9 pending remain.

## 2026-12-19 — Qualify team pending native Cookie identities and missing-store recovery

Extend only verify-gecko-team.py in place; retain797503c product sources and
the exact081aca13 Agent/4433fdec Server. Reuse the established local six-key
default/container/CHIPS sample with a real BiDi-created container. Sparse
selection changes default CHIPS, unpartitioned container and container CHIPS;
all three selected values and the other three complete Cookie records survive
normal Stop and an independent member's encrypted startup. Session/persistent
lifetimes, container identity and original default/FPI business login remain.

An absent store stops with zero applied and needs_review. Restarting the
submitting Agent does not replay it; explicit queue cancellation restores
normal startup, with no default-store write and all original records retained.
The complete existing authority/recovery/pending/peer checks also pass. Commands
and source hashes are in PRODUCT_MATURITY38.20.5 and the same pending artifacts;
gecko-team-partitions-windows.log exits0 with PARTITIONS/MISSING_STORE PASS.
Ruff/AST/diff pass; unchanged product code reuses the full Agent/Server/Clippy
and native evidence. Own browsers/Agents/links/tmpfs PG are reclaimed. This
closes the six-key team data and missing-store observations; their additional
native matrix, Linux and combined FPI+CHIPS remain open, original totals retained.

## 2026-12-19 — Close Windows native team pending container and CHIPS matrix

Parameterize the existing Cookie panel verifier with six owned native records
and three selected source rows. Use real checkboxes, keyboard confirmation,
cancel, ordinary Start/Stop and both themes at1280/900. Seed the native fixture's
container through its explicitly requested private BiDi endpoint; supply only
the existing isolated profile root, no product endpoint or new dependency.
Reuse one full-record assertion at the panel and independent member readback;
reordering passes, while missing peers/lifetime/container/ancestor/Secure
changes all fail in five separate guard counterexamples.

The full native driver exits0 with both PARTITIONS rows and
GECKO_TEAM_PENDING_PARTITIONS_NATIVE PASS, retaining the exact six fields,
lifetimes and original login. Default/FPI, Chromium, revoke/rotation and
same-WebView account/org regressions also pass. Light1280/dark900 screenshots
visually show exact source rows/store/top-level scope and masked receipts.
Reuse the qualified081aca13 Agent/4433fdec Server/3b98463b Desktop and actual
DmmZaNwh entry; all identities independently match before the run. No rebuild.
Ruff, Python/embedded Python AST, Node syntax and diff checks pass. Evidence is
PRODUCT_MATURITY38.20.5, gecko-team-partitions-native-windows.log and the same
pending artifacts. Own processes/links/tmpfs PG are reclaimed; original Docker
and settings remain. Windows native six-key observation is complete; in-flight
team cancellation, Linux, combined FPI+CHIPS and sensitive restrictions retain
their original acceptance. Original task totals remain57=28V/20P/9pending.

## 2026-12-19 — Qualify team pending cancellation before and after real writes

Extend the same two-Agent verifier with1000 owned records and actor/request
cancel fences. The first single-domain sample correctly hit existing ci.capacity
before stage; retain that failure, distribute100 records per domain and leave
the product capacity rule unchanged. Real exchanging-phase cancellation passes
with0 applied/0 failed/1000 not-run. Preserve it separately, then independently
wait for a real persistent Cookie in the fixture's read-only native SQLite
before cancelling. The stronger run passes25 applied/0 failed/975 not-run and
an explicit cancelled reason. After normal close/encrypted handoff the member
actually reads exactly25 rows; all three counts and original six identities,
session login/page/LS/IDB/peer data agree. Restart cannot replay a needs_review
queue; explicit cancel releases normal startup. No new product cancellation API.

gecko-team-pending-cancel-{capacity,before-write,windows}.log and the existing
pending artifacts bind both successes and the capacity fixture failure. Ruff,
AST and diff pass; unchanged797503c product sources/081aca13 binary reuse the
qualified full/native checks. Own browsers/Agents/links/tmpfs PG are reclaimed.
This completes the team pending cancellation observation; mid-batch submitter
revoke, Linux, combined partitions and sensitive restrictions remain separate.

## 2026-12-19 — Qualify submitter revocation after real team Firefox writes

Use one in-place interruption verifier for cancel and submitter revoke. In the
revoke case remove only the saving member's manage_site_data after read-only
native SQLite independently proves the first actual persistent batch; leave
the executing owner authorised. Both cases pass25 applied/0 failed/975 not-run
with exact cancelled/access_changed reasons. The revoked saver is denied queue
inspection. Restoring rights and restarting the saver never replay a review;
explicit clear permits normal member startup and exactly25 actual records,
retaining original six-key/session/business data and the peer environment.

gecko-team-pending-revoke-windows.log exits0 with both interruption results and
all original two-Agent authority/data/recovery/partition/missing-store checks.
Ruff/AST/diff and exact executing-source checks pass; same pending artifact
metadata binds the run to unchanged qualified sources/binaries. All owned
processes/links/tmpfs PG are reclaimed. Mid-batch team submitter revocation is
complete; Gecko's actual native org-key rotation, Linux, combined partitions
and sensitive restrictions retain their observations and original totals.

## 2026-12-19 — Fence pending reads and qualify native Firefox key rotation

The full two-client native run exposed a real same-panel race: initial pending
inspection owns the existing profile operation while Preview remained enabled;
the actual request returned profile.operationBusy. Add only !pendingLoading to
the existing preparation condition. A delayed real-component read fails on the
old source and passes after the repair, retaining drafts, permissions and the
original operation lock. No new writer, queue, retry, dependency or migration.

The complete Windows native entry now exits0 with actual member removal and
increased organization generation. The encrypted Firefox queue keeps its version
and exact masked scope; the new key opens both original browser bundle and Secure
FPI session selection. A subsequent signed import changes that same Cookie, and
normal Stop/reopen retains the later value, session lifetime, all six original
identities and member login. Chromium and actual same-WebView A/B/A/B/A account/
organization regressions also pass. Reuse the current signed import contract;
legacy import_cookies does not accept native FPI. Retain that failed fixture and
the original busy/focus/transient-notice observations. Bind Enter to the actual
Save control; persistent independent readback replaces a transient-message wait.
Finally preserves the first failure and continues remaining client teardown.

The existing gecko-team-pending-artifacts.json key_rotation_native_qualification
records source/build hashes and distinct failure/success logs. Desktop37a44282 /
index-BYTTjDzs embeds the one-line repair; qualified Agent081aca13 and Server4433fdec
stay unchanged. Strict TypeScript/unused, component regression, syntax and actual
native cleanup pass. Own browsers/Agents/links/tmpfs PG are reclaimed; installed
settings and other Docker services remain. A read-only temporary Playwright-image
probe has Xvfb/DBus but lacks Rust/keyring/WebKit; it is reclaimed, not Linux-native
acceptance. Ubuntu waits and original57=28V/20P/9pending remain unchanged.

Shared-panel local regression also exits0 for both engines and both immediate/
next-start modes at1280/900. Existing file/header/10k/paging/draft and exact Gecko
FPI edit/delete peers pass. Four gecko-team-queue-read-local logs and the same
qualification metadata retain minimal evidence; all owned runtime scratch exits.


## 2026-12-19 — Refresh managed Gecko preferences above retained user values

Actual isolated Firefox startup accepted a retained user.js with proxy port9,
then its business navigation failed with core.browserTimeout. The existing
Camoufox CAMOU_PREFS importer writes only the default branch, so prefs.js/user.js
values take precedence. A second real-BiDi verifier reproduced the old binary
failure; both red logs remain gecko-profile-prefs-{before,regression-before}.log.

The same gecko::spawn map now atomically replaces one marked section at the end
of that profile's user.js. Retain custom UTF-8 bytes and CRLF settings; refresh
ports/current settings without accumulating prior managed blocks. Incomplete
markers, unsafe paths, Windows read-only/locked files and failed replacements
preserve the original and stop startup. Reuse TempDir teardown, restore original
permissions, keep POSIX new files private; no global core or second config model.
This user-branch refresh is not a locked preference or restricted-team capability.

Agent suite721 passes/2 existing ignored; final read-only/test adjustment passes
Gecko14 and strict Clippy. Clippy's initial test-only set_readonly(false) finding
is preserved separately; restoring the original permissions object fixes it.
Windows real saved-prefs and team authority/encrypted handoff/recovery, exact
six-key pending data, missing container and actual mid-batch cancel/revoke pass.
Each1000-row interruption reports25/0/975, independently confirmed by the member,
with no restart replay. Real user data and other Docker services stay unchanged.
Native/client regression and final identities are recorded in PM38.15.12 and
its existing artifact directory; Linux/AG01 sensitive restrictions remain open.

The final full native Windows team run also exits0 with Agent02d8689b and
Desktop37a44282/index-BYTTjDzs: six-key native handoff, real org-key rotation,
Secure FPI session data, later edits, and same-WebView account/org isolation
all pass. The first local regression used the stale default desktop/dist
index-C6x-Jvw2 and correctly failed the entry assertion; preserve that failure.
Bind the existing FURY_WORKSPACE_INDEX to gecko-endpoint-index.html for this
qualified Desktop; retain the identity check and reuse the existing build.
Removing launcher.rs's obsolete no-extension-verifier comment leaves its code
unchanged; real installation evidence already exists in the original scope.

Final local Firefox immediate and pending native modes exit0 at1280/900, with
exact FPI CRUD/peer preservation, file/header/10k/paging/draft and keyboard checks.
The final headed/headless preference verifier adds a unique uncached request on
each reopening, independently proving current language and relay after restore.
New process candidates, owned recent roots and fixture PG containers all equal0.
Source/build/log hashes reside in gecko-profile-prefs-artifacts.json; retain
protected historical cleanup paths and unknown older roots under their decisions.

## 2026-12-19 — Native Gecko restriction prerequisites remain scoped

Read-only inspection of the qualified Camoufox159 root/browser omni.ja modules
found that EnterprisePoliciesParent only accepts browser.policies.alternatePath
under automation/nightly conditions and without an existing installation policy.
The installed Policies module's DisableDeveloperTools also locks
remote.policy.disabled, covering Remote Agent and Marionette. An ordinary user.js
preference is not a policy lock. Do not open restricted team sessions by removing
validate_restrictions, enabling testing privileges or editing the installed core.
AG01/02 need a qualified per-environment native restriction integration; keep this
developer prerequisite specific to sensitive restrictions and continue independent
original work. The Windows encrypted handoff/prefs results remain valid. Docker
and shared WSL stay running under the user's existing choice.

## 2026-12-19 — Local signed Firefox extensions use native permanent ownership

AG03 now extends the existing library, IPC and two environment entrypoints.
Gecko archives keep original bytes, native IDs and native signature enforcement;
shared bounded ZIP preflight replaces duplicate archive validation. Preview
lists local source/hash/licence, required/optional permissions and hosts, content
script sites and native data-collection declarations. Ambiguous legacy/modern
Gecko settings and malformed declarations stop preview rather than hiding access.
The same Ask confirmation is reused with optional scrolling; other confirmations
keep their layout. Unmount/profile changes cancel outstanding confirmation.

Consent binds exact bytes and profile/native-inventory revision. The original
ProfileOperation owns stopped-local checks, normal temporary launch, permanent
BiDi install/uninstall and normal close; same-profile concurrent lifecycle calls
fail, while other profiles remain usable. A caller disconnect does not abandon
the owner. Read back native active/signature state and exact stored archive after
normal close; uncertain results request inspection. No testing signature switch,
Chromium identity rewriting, installed-core modification or team shortcut.

Real Windows IPC and both native manager/editor entrypoints at1280/900 pass
cancel/confirmation/tamper/persistence/removal and independent target page,
Cookie/LS/IDB/peer preservation. Real Chromium package/copy rollback,20 invalid
archives and both native sizes pass; new-Agent extension login readback passes.
Agent724/2 existing ignored, final extension33, Desktop83, strict Clippy/TS pass.
The final extension suite covers the last native-layout/reparse check added after
the full Agent suite. Final source/build/log identities are in the same
gecko-xpi-managed-artifacts.json. Failed custom-protocol/development-URL and
retained-sidebar-navigation runs remain separate, never relabelled passing.

No new product dependency was chosen: AIGC Radar · aigcnews.cn discovery did not
identify an applicable replacement. Preserve original AG03 store/team/Linux
acceptance; it becomes partial, not fully verified. Original57=28V/21P/8pending.
Runtime homes, staging, owned processes and temporary embedded builds are
reclaimed by their existing finally/Drop owners. Retain minimal evidence,
qualified binaries, compatible build caches and protected historical objects.

## 2026-12-19 AG03 interrupted-test scratch retained by host policy

The full Windows Agent test process overflowed its default test-thread stack;
boxing only the preview branch did not remove that outer caller stack cost.
The two failed processes exited. Their owned scratch is identifiable by the
matching creation times and exact test tag; each contains4 files/506576 bytes:

- `C:/Users/Administrator/AppData/Local/Temp/fury-memory-test-01a28b13-73a0-7800-be0b-3bca7025414e`
- `C:/Users/Administrator/AppData/Local/Temp/fury-memory-test-01a28b16-629a-7e31-8c7b-fa04983eb29b`

The path-bounded native PowerShell Remove-Item attempt was rejected before
execution by automatic approval review: `blocked by policy`. Both directories
remain (8 files/1013152 bytes). No alternate tool, shell, move or delete retry.
The host/operator releases the original deletion restriction; older unknown
memory-test directories and prior protected objects remain untouched. Stack
failure logs are minimal evidence; these directories are blocked task scratch,
not reusable caches or a claim of reclaimed bytes.

## 2026-12-19 AG03 official Firefox source and shared dispatch recovery

PM38.15.14 extends the existing webstore/preview/native installer in place.
AMO metadata and the immutable XPI share the environment exit/front relay;
no system-proxy/direct fallback. Bounded streamed responses, official HTTPS
redirects and public Firefox metadata bind ID/version/size/SHA256. Preview
returns the reviewed bytes; confirmation never refetches. Reuse original Ask,
revision/operation locks, native signature verification and normal close.
No dependency, package cache, token manager or parallel store downloader.

Real official ClearURLs1.28.0 through an authenticated two-hop route and actual
WebViews1280/900 passed source/permissions/data/hash review, cancel, keyboard
install/remove and a new Agent. Exact business page/Cookie/LS/IDB and peer
survive. The long review now focuses without scrolling past identity. Runtime
refresh updates only the editor's running snapshot and preserves draft fields.
Store::profile keeps the saved proxy ID when its proxy row disappears, so
store preview reports a missing route instead of treating it as direct.

The enlarged async dispatcher exposed callers bypassing its existing boxed
public boundary. Boxing only the preview did not fix the failing default-stack
Windows test. IPC and in-process calls now all reuse dispatch_public; only its
original body calls dispatch_action. No enlarged host stack or duplicate
implementation. The original failing test and full Agent730/2oldIgnored pass;
Desktop84, Clippy and TS pass. Native restart assertions now wait for the actual
loaded document, not only an early session-tree URL. Original failures remain
separate; no storage assertion was waived or data reseeded.

Final identities and qualified commands/results are in gecko-amo-artifacts.json
and PM38.15.14. AG03 remains partial for team/Linux. Original57=28V/21P/8pending.
Owned runtime/staging/build scratch is reclaimed; the separately recorded two
host-rejected test roots and older protected objects remain. No install/deploy
or shared WSL/Docker restart is part of this delivery.


## 2026-12-19 AG03 团队扩展验收失败目录的宿主删除拒绝

`C:/Users/Administrator/AppData/Local/Temp/fury-profile-team-oawij1ov` 属本轮真实双 Agent／可丢弃 PostgreSQL 夹具；原生浏览器、Agent 与自有容器已退出，首次正常回收遇 Windows 目录非空。后续核对父路径、精确目录与无活动所有者后，原 PowerShell `Remove-Item -LiteralPath ... -Recurse -Force` 被自动审批以 `blocked by policy` 拒绝。当前 270 文件／219996870B；最小失败与复现保留在 dist-win/gecko-team-extensions-overlay-before.log、gecko-team-extension-overlay-before.json／.log。此目录列入历史保护对象，不更换工具／shell／路径或移动重试。宿主／操作者放行原生删除为释放条件；不将干净 Git 等同磁盘全部回收。


## 2026-12-19 AG03 Windows 团队 Firefox 扩展闭环与提交边界

沿 PRODUCT_MATURITY §38.15.15 原合同扩展既有 Agent／Desktop／Server，不新增权限位、数据库迁移、产品依赖或并列会话管理器。ExtensionsRead／ExtensionsManage 只组合既有权限；预览绑定原始字节、完整配置、当前账号／服务、远端版本和密钥代次。关闭目标的各请求使用独立即时租约；运行中清单复用现有精确租约并在返回前复核，运行中变更仍拒绝。AMO 复用目标代理与前置代理；确认不再次下载。正常启动／原生永久安装或卸载／正常关闭／结果核验／加密 push 保留原恢复语义。

真实双客户端证明旧快照仅叠加会让远端卸载的原生 XPI 在旧端复活。bundle::unpack 仅对已认证且完整提取成功的 Gecko 快照清理缺失的合法 extensions/*.xpi，保留未知文件及账户存储；回归先红后绿。Windows Firefox 的长扩展存储路径又暴露夹具 WinError145：原 fixture_home 仅内部清理所有者使用长路径，客户端继续普通绝对路径；真实超260字符 journal 回归先红后绿，53项中40通过、13项Linux专属跳过。非拒删对象7ilc0wwz已回收269文件／219687363B；上述oawij1ov及历史拒删对象继续保留，不扩展此修复去重试它们。

原生验收另发现两入口初次清单与预览竞争租约，以及团队启动参数 id 覆盖卸载 addon id。分别在既有按钮／隐藏输入禁用状态与上下文合并处修复，后者不改变正常启动的环境 id。删除旧 preview_gecko_extension；普通启动与扩展请求共用一个 pull_profile_bundle／team_launch_params，不留平行实现。

流式上传结束后的权限／精确actor租约／组织密钥代次核验又补上实时登录会话复核。将 pending Cookie 原私有 session 函数原位迁至 auth::require_live_session，三处调用共享同一实现，expiry 使用 clock_timestamp；未复制鉴权。旧服务流式回归断言失败与新服务通过证据分别保留；新服务还通过Chromium／Firefox pending Cookie的真实锁等待后撤登录／权限过期回归。新版Agent的正常退出／握手超时发生在目标上传断言之前，保留为失败；显式--gecko-headed沿同一已装内核完整通过，不放宽签名／权限／关闭或数据保留断言，不把headless失败写成通过。

Agent731（两项原有忽略）／Desktop84／Shared162、真实可丢弃PG Server70无忽略及相关strict Clippy通过。团队两档原生及本地双核、真实AMO、Cookie／LS／IDB／业务页／peer保留的命令与产物身份按本节证据索引绑定；Windows子项完成不关闭AG03的Linux与原敏感原生策略／Playwright验收，原57=28V/21P/8pending保持。Docker继续运行，不重启共享WSL；未安装／部署／替换已装内核。


### AG03 全局清单缓存边界补缺（同日）

最终调用链复核发现 extensions.list 的无团队上下文分支，以及仅凭id／名称调用的 extensions.list_all，仍可读到本机缓存的团队Firefox原生清单，与本节当前权限合同不符。新增 team_gecko_cache_does_not_grant_local_or_global_inventory_access 在旧实现真实失败。原 installed_extensions 对原生清单要求实际本地记录；原全局聚合跳过无本地记录的Gecko缓存。桌面全局页只将其团队Firefox目标的已授权 extension_call 清单合并回原结果，并在批次前后核对当前账号；原团队Chromium缓存行为保留，未引入另一条pull或鉴权实现。UI的gecko标记仅选择更严格的读取路径：省略／伪造标记不会让Agent读取团队Gecko缓存。

回归保留相同本地／团队数据条件，覆盖原生全局页正常读／当前权限撤销拒绝、本地origin拒绝团队缓存，以及真实Agent的裸单环境／裸全局接口隔离。全局分组仅合并已有授权结果，不另建缓存；业务页／Cookie与原敏感启动限制保持。

补充验证工具边界：带真实浏览器的共享TEMP中两次出现UUID.tmp，而Source::new的扩展候选只使用fury-ext-stage-*；旧断言将所有TEMP消费者的文件都误当成安装器遗留。原位限定为安装器实际拥有的暂存前缀，仍对每个拒绝包即时检查，并保持所有消费者退出后完整fixture根不存在的最终断言。没有删除未知临时文件、等待掩盖候选遗留或放宽包保留断言；保存实际文件名与Source::new依据。新缓存边界的完整Rust回归为Agent732（两项原有忽略）／Desktop84／Shared162，strict Clippy0。最后一次体检prelude返回error而非complete的原生失败单独保留；断言增加固定key／code／verdict诊断而不输出facts，仍保留完整体检要求。


最终匹配产物验收：index-plR8aMAP及当前Agent／Desktop／Server通过团队原生1280／900（含全局现权、裸本地缓存拒绝）、完整账号切换／正常启停，headed双Agent（含流式撤会话和裸全局缓存隔离），本地双核兼容边界与本地签名XPI／真实AMO完整回归，所有命令exit0并完成finally回收。此前体检prelude失败未再现，保持独立失败证据，不推定为产品原因。最终文件／二进制哈希、原命令和独立结果见dist-win/gecko-team-extensions-artifacts.json；状态与原验收见STATE及PRODUCT_MATURITY38.15.15。此交付不关闭Linux／敏感原生策略／Playwright父验收，不部署、不安装。

## 2026-12-19 AG03 Linux完整闭环：稀疏账号快照与原生正常关闭

复用同一工作区、已存在Ubuntu Playwright基础镜像及校验内核，在任务容器构建当前源码并运行原验证器；未重启共享WSL、未中断其它Docker服务、未替换已装Fury或迁移真实库。环境定义由原scratch移动至tools/linux-verify.Dockerfile，保留锁定工具链、GTK／DBus／keyring。实际镜像fd68170在同一容器补装python3-cryptography41.0.7，Dockerfile含该包但没有冒称镜像已经重建。缓存命名复用，图形／浏览器／可丢弃PG独立清理。

真实Linux加密交接在首次pull前后精确比较storage文件，证实原tar Builder默认将稀疏IndexedDB SQLite写为GNU sparse，而unpack仅接受普通文件，整份SQLite被静默丢弃；空IDB伴随目录也未保存。原pack关闭sparse编码以兼容旧读端（gzip仍压缩零洞），原unpack读取tar已校验的旧sparse条目并保留目录，不改变认证／路径／缓存边界及文件计数。新包普通条目、手工旧sparse含零洞、空目录／缓存边界三项回归先红后绿；双平台真实双Agent逐文件哈希／对象仓及后续Cookie／LS／IDB往返通过，没有重种存储。

原生GTK非调试窗口在凭据fetch成功后正常Stop，却读回空cookies.sqlite，定位到Linux SIGHUP直接终止Firefox未落盘。原X11连接和Child／PID／启动时序／可执行文件身份检查抽为共享原生请求，Gecko发送WM_DELETE_WINDOW；Chromium与Windows原路径不变。无显示／Wayland不发信号、不伪报成功；仍沿原有限等待及超时恢复。双平台Platform／Agent回归、strict Clippy，真实双核普通关闭／独立peer／重开Cookie及两GTK团队客户端通过。

GTK夹具读取未命名静态文本的Text接口，文件选择只填聚焦输入；离屏但可见控件滚动后操作，隐藏／禁用仍拒绝。WebKit扁平布局按真实行序和y定位AMO，再独立读回所删精确包与保留原包。包文件落盘不等于安装事务完成，Remove实际启用后再发动作；先前禁用点击与operationBusy失败保留。一次native Quit已acknowledged却未在10秒退出的失败未再现，原期限与断言未放宽，不推定根因。

最终Linux本地签名／实际AMO／1280+900／新Agent／卸载重开与数据、双平台团队流式撤权／精确租约／换钥／加密交接和Linux两原生客户端均exit0，finally资源已回收。最终产物哈希与命令见原gecko-team-extensions-artifacts.json闭环补充，原失败分开保留。AG03原验收闭合；57=29V／20P／8pending，AG17=6V／7P／4pending；AG01／02原生敏感锁定策略及AG04 Playwright不随之关闭。AG12Linux已实测对话通过、900px长连接选择器横溢出，仍在原任务修复，不再泛称等待Ubuntu。

## 2026-12-19 AG12 Linux脚本／恢复闭环与长选择器绘制

沿原§38.22–23合同复用同一Linux任务容器、Secret Service、AT-SPI和SSE夹具。最终WebKit实际select宽696／父宽696而祖先scroll771，已有网格minmax和width约束不是缺失原因；单加text-overflow:ellipsis仍红。只在原select裁剪内部绘制并显示ellipsis后两主题900／1280及真实键盘选择通过，不对工作区／section整体overflow:hidden掩盖问题。保留原始／无效修复诊断；未加依赖或自绘替代下拉框。

原Linux验证分支补齐Windows同等脚本差异／独立应用／20版本上限保留／正常重启恢复／版本还原，数据经实际Agent独立读回，未信任候选、无执行任务、repair请求无tools且4096上限均断言。WebKit把summary暴露为UNKNOWN，原生焦点＋Return操作；推导名称含源码的输入限定可编辑角色，不误读同名section。Windows恢复后直接快捷键的旧验证先超时，最终改等原发送按钮实际启用、核对完整输入并在该输入按快捷键，同一完整命令通过；未更改产品发送边界或放松独立确认。原失败另存。

UI由现有锁定Windows依赖构建一次后两平台嵌入；不因Linux缺可选Rollup模块重装共享node_modules。最终两平台整命令exit0，Linux的完整脚本数据／恢复、模型界面、清理及独立新Agent读回通过；Windows原全部流程与page/network errors0通过。源码／UI／二进制／原命令和截图见既有ai-workspace-artifacts.json闭环段，Rust服务未改，匹配回归直接复用。AG12 verified；57=30V／19P／8pending，AG17=7V／6P／4pending。真实模型证据沿§38.22.2独立保留；EW24Linux缩放矩阵、AG13两机及安装／部署权限不随之关闭。

## 2026-12-19 本轮Linux构建scratch的原生删除被宿主拒绝

仅本轮创建、已无构建／UI消费者的三个精确目标：`dist-win/gecko-linux-ui`（8文件9866117B）、`dist-win/gecko-linux-build.sh`（593B）、`dist-win/gecko-linux-cache-prepare.py`（3137B），合计10文件9869847B。源码环境定义已移动为跟踪的tools/linux-verify.Dockerfile；构建输入属于scratch，index／哈希及必要截图日志已独立保留，不是必须留存的整份证据或依赖缓存。

核对工作区、父路径、重解析点和活动消费者后，原生PowerShell边界检查＋Remove-Item命令被自动审批在创建进程前以`blocked by policy`拒绝，未执行删除或命令内预览。上述数量来自之前独立只读清点，不冒称删除回执。三个目标仍在原位，纳入历史保护；不更换工具、shell、移动或重试。释放者为host/operator，条件是放行原三个目标的原生删除。其它Docker服务、缓存、真实数据、旧拒删路径与未知目录保持；后续停止自有验收容器为独立进程生命周期操作，不用于绕过这次文件删除限制。

## 2026-12-19 AG13 Linux基线与旧验证入口参数合同

原verify-health直接复用实际Linux Agent／两个校验内核及隔离密钥环，首次／重复／重启／语言变化／独立身份重建／清空后建立和业务页保留全部通过。目录chromium-0.7.2内实际ELF的CLI和独立实时CDP都为158.0.8127.89；此前将目录产物版本当浏览器主版本157是错误推定，原AG03说明和最小产物索引已更正，保留具体SHA256和version日志，不将版本身份当完整新能力验收。

原verify-linux调用health.run的Namespace遗漏新增build_ui和gecko_root。针对实际调用表达式的两种headless合同回归先报AttributeError，再原位补齐False／None；没有并列health实现。原完整Linux入口最终exit0，图形／无窗口、基线、调度与失败重试、两跳代理导入和来源及全部私有资源回收通过；59项cleanup在Windows42／17平台跳过、Linux44／15平台跳过，Python静态通过。原失败和命令见PM38.24.4同前缀日志。AG13Linux原生界面与物理两机仍保持原验收；全局30V／19P／8pending不膨胀。真实Docker服务、安装包和用户数据未改，三目标拒删仍保护。

## 2026-12-19 AG13 原生体检续验与真实回环监听

沿原verify-health补齐Linux私有X11／DBus／Secret Service、AT-SPI操作和同WebKit观察；先启动显示再激活无障碍，避免DBus服务继承旧显示。原type_input空串只全选而未删除，真实队列前置搜索因此保留旧值；回归先红后绿，原函数空串发送Backspace，真实控件再独立读回。两处既有AI／体检消费端共享原WebKit协议观察器，移除AI内重复实现；正常／连接断开／错误／超时和实际CLI的旧嵌入入口、页面错误均保留失败而非伪报通过。

Linux续验在大量本机连接压力下观察到Chromium IPv4 bind失败后监听`[::1]`，原devtools_endpoint却固定回IPv4，实际page.navigate失败。真实IPv6-only监听回归在旧实现失败；原读取函数保留20秒总截止，验证非零端口和浏览器路径，并有界核对实际IPv4／IPv6 WebSocket，不把其它TCP服务当浏览器。Cookie CDP原回环边界及同步器、Python CDP解析一并补齐IPv6；同步器原断言再次真实红测，随后双栈重复加入只建一个控制连接。外部地址、凭据、片段和同步器原查询限制仍拒绝；普通无调试启动不新增端口，不改依赖。

曾将完整Agent测试与真实双核UI矩阵同时运行，12个套接字夹具报EADDRINUSE；独立保存health-agent-full-linux-port-failed.log，串行后Linux747／Windows739均通过，原2项ignored保持，两平台严格Clippy退出0。不把串行通过当普遍端口压力已解决，亦不将真实IPv6监听误认为全部失败的唯一原因。Linux完整原生命令及共享AI整入口已通过，最终产物和原命令见PM38.24.5。AG13仍保留原物理两机迁移验收；无共享WSL重启、安装／部署或真实数据操作，历史拒删对象保持保护。

最终Windows原生命令在全部UI检查后的一次浏览器语言变更轮停止中，Browser.close已acknowledged、10秒内进程未退，原合同正确返回ck.cleanupFailed。原生完整失败及Agent分类日志单独保留为health-list-shared-windows-stop-failed.log与health-runtime-windows-stop-failed.log；没有修改关闭期限、成功定义或独立进程回归。停止Linux重负载并行后同一最终产物／命令完整退出0，仅证明串行复验通过，不声称偶发根因已查明；原失败及限制在PM38.24.5继续显式保留。

## 2026-12-19 EW24 GTK缩放断点闭环

原24组编辑器矩阵迁入既有verify-ai原生Linux入口后，真实1280／150%弹窗CSS宽821.333／client820，却未命中原980px容器断点；等待5秒仍grid。该环境900缩放和Windows相同组合正常，保留实际JSON／截图，不将其扩展成所有WebKit版本结论。沿原WorkflowEditor以生命周期内ResizeObserver观察真实clientWidth，原980／1100阈值切换原样式；移除container属性和两条旧查询，未并列覆盖、隐藏整区、增依赖或改变确认／权限。卸载disconnect。

原Windows与Linux消费端共用原WebKit观察器及几何／命中量测，GTK使用AT-SPI／X11普通操作。实际Tab后AT-SPI的FOCUSED／SHOWING可陈旧；用同WebKit独立核对实际键盘焦点、命中及完整可见尺寸，不让旧状态在按钮已焦点可见时阻止下一操作；长文本区域仍原生滚动核对。原诊断字段重名、离屏前置搜索与旧断点红测分开留证，未以改断言代替修复。

最终index-C9Pe__L-两平台各24组及各4次旧回执／新连接选择全部通过，Linux真实服务恰16请求、取消和重挂载无多发，Agent独立读回原稿／空版本／无任务执行。两平台原完整AI／脚本／恢复命令均exit0，TS严格unused、25项前端与观察器测试、Python静态及Node语法通过，最终产物身份与命令在ENVIRONMENT_WORKSPACE44.22.1。服务源码沿AG13同一已验产物；不改安装、不重启共享WSL，原全局57=30V／19P／8pending保持。

本轮最后消费者退出后按完整ID核对专用容器c9bc1010、只余sleep/init再正常stop。首个即时读回赶在auto-remove完成前仍见对象，后续只读已确认不存在，没有第二次删除或强制rm；现有命名缓存fury-linux-verify-cache与fd68170镜像保留。宿主实际无本轮health／AI夹具原生进程；其它容器、真实服务、历史拒删路径保持原位，不将Git干净或容器退出量化成全部磁盘释放。

## 2026-12-19 AG14 Linux团队Firefox队列与真实首批观察

沿原verify-focus／profile-metadata-team／team-pending-gtk和gecko-team入口补齐Linux分支，没有新增产品API、密钥提取、并列验证器或应用构建。临时PG只共享经当前hostname、完整container ID、自有标签和非host网络独立核对的验证容器网络，PostgreSQL本身只监听127.0.0.1且不发布宿主端口；Windows／WSL原入口不变。外部标签、host网络、原始setup失败和重复运行的回归均保持拒绝／回收。缺失cryptography只恢复在该可丢弃consumer内，不重启共享WSL或其它Docker服务。

Linux中SQLite写锁及延迟落盘不是内存首批的可靠见证；原导入器持有BiDi session时第二session实际被拒；原恢复的后台标签也可能始终懒加载。最小失败分别保留后，原1000条取消／撤权夹具改由显式配置的自有同源见证页每25ms实际发HTTP Cookie请求，只记录是否见到合成前缀。仍必须在可取消阶段独立见到真实写入，再由正确actor取消或撤销保存成员权限；正常Quit后SQLite数、回执applied和独立成员解密后的实际数完全相等，两条路径最终均25／0／975。恢复权限／Agent重启不重放，显式清除后还原原启动配置，只关闭准确见证页，原业务页、六身份、会话、登录、LS／IDB及旁环境保留。此结论只覆盖该真实夹具，不把锁、session和懒加载合称所有失败的根因。

原生AT-SPI输入读回可能早于真实输入提交，原fill改为有界等待同一Text值，不重复输入。配置启动网址原合同每次新增，恢复标签先原生激活并核对document.readyState再读取存储；队列outcome从原生解密面板读回，不误读团队服务的密文摘要。最终1280深色／900浅色两GTK客户端精确稀疏选择及掩码范围、真实移除成员后generation递增而原version不变、Secure FPI会话普通启动应用、签名后改值在正常Stop／重开后保留全部通过。完整Cookie记录比较和受自有profile／体积／回环端点约束的marker读取只保留一份共享实现；负例回归保留字段丢失、重复键和无效marker失败。

Linux最终原生及完整数据、原Chromium GTK回归均exit0；Windows／Linux cleanup各68项，分别49／53通过及19／15平台跳过，Ruff／AST／嵌入JS语法通过。原失败、命令和最终源码／产物身份仍绑定gecko-team-pending-artifacts.json独立Linux段，不改绑旧Windows证据。原AG14组合分区与AG01敏感限制、其它父项验收及物理两机／安装／部署授权保持，57=30V／19P／8pending不膨胀；历史拒删目标没有重试。

最终相同源码的Windows完整数据入口也exit0，取消／撤权同为25／0／975，缺容器零写入与独立成员数据保持；现有artifacts另绑定当前Windows二进制和回归日志。自有f998705c容器在最终消费者退出、只余init／sleep后正常停止，独立读回确认auto-remove完成。fd68170镜像与命名缓存保留；其它Docker服务、安装版Fury进程及历史受保护文件保持，没有将Git状态当磁盘清空证据。

## 2026-12-20 AG15 凭据归属与删除后键盘恢复

本地Store旧凭据UPSERT只按id冲突更新，DELETE只按id；Tauri虽接收profile_id却未传给本地Agent。旧实际Agent的自有两环境已复现错误目标修改／删除，原Store断言先红。现有UPSERT在同一SQL按原profile_id约束并检查影响行数，删除要求精确id及非空profile_id；不保留无范围旧入口，不改vault格式／团队ACL／schema。Store6项及关联profile_write4项通过，最终双平台实际IPC逐字段／密文／时间戳保留、同环境正常保存／删除、重复删除失败和旁环境保留通过；跨重启复验保留在原日志。

真实GTK删除成功后原行按钮退出DOM，键盘焦点离开资料对话，原useProxyDialog因此正确忽略外部Escape；早期“已经关闭却重复关闭”的判断已撤回。原Logins删除成功及刷新后聚焦仍存在的Add按钮，失败在原notice显示并保留行。最终Windows／GTK均使用自有SQLite触发器先验真实失败，再普通键盘重试和直接Escape；不由验证器补焦点、不放宽全局Escape、不改布局样式。index-Dm54dSOC完成初次焦点验收；修正旧中英能力说明后的最终index-TawfrB15重新嵌入两平台，原普通编辑、HTTP密码盲更新、Trash失败恢复、明暗／900与1280及权限矩阵完整重验通过，不改绑旧页面证据。

原验证器另有两个已被当前源码否定的假设：AG05新增独立profiles:reset后环境权限组为11项；当前159原生桥提供完整分区来源。原位更新验证入口，既检查清空权限默认关闭且不进入普通Token，又实际读取完整来源的同名／域／路径默认与FPI两份Cookie，保留独立值与分区、URL范围、Secure和撤销。未知来源的领域负例保持拒绝，生产Cookie路径未改；两平台完整兼容入口均exit0。新FPI夹具首次使用非UUID请求id被原校验正确拒绝，改用项目既有UUID合同后通过；原失败日志独立保留，不把测试输入错误归因产品缺陷。

最终完整Agent为Windows740／Linux748通过、各保留原2项ignored；两平台严格Clippy通过。Desktop84／83测试及严格Clippy沿相同Rust源码证据复用，最终嵌入构建通过。Windows公网relay原单测有两次失败，原assert只改成同等expect保留底层诊断，生产逻辑没有改变；后续独立单测和最终全套通过，仅证明复验结果，未确定偶发根因。最终命令、负例和产物身份见PM38.25.1及既有compatibility-api-artifacts.json独立qualification，未改绑历史身份。此处不代表可信自动填充实现、媒体语义选择或AG15父项完成；原57=30V／19P／8pending保持，无安装／部署／共享WSL重启或真实用户数据修改。

原连接页仍声称身份重建／缓存清理未开放、Cookie只支持已运行Chromium；当前14路由、原指南和本轮来源完整159实测已否定这些说明。仅替换原中英文案为完整来源与各自权限／独立预览确认要求，并在原两平台实际消费者核对；未增加路由或改变能力判定。68项资源回归Windows49／Linux53通过、分别19／15平台跳过。旧镜像新consumer的cryptography缺失仅在可丢弃层按Dockerfile恢复，首次无包索引失败和11项导入错误仍保留，后续整命令通过；宿主和共享镜像未升级。完整自有41f85a55容器在只余init／sleep后正常stop并独立确认auto-remove；原镜像与命名缓存保留，受保护10files／9869847B未变、没有重试拒删。


## 2026-12-20 AG15 本地密码单字段单次确认闭环

沿PM38.25.2原实施合同，在原vault／tabs run-state／profile lease／Logins内完成本地
顶层当前密码框单次填充；不加依赖、库存、迁移、MCP／HTTP权限或普通type秘密参数。
30秒候选绑定精确环境／运行／标签／origin／文档／URL／节点／描述／焦点，保存原密文
版本指纹；相同明文重存、改回或删除重建也失效。普通敏感表单和团队autofill_only
拒绝保持。原两处读取全部凭据再find改精确原Store读取，旧注释与12语种说明原位替换。

关键取消边界：tabs是clone，撤销bool只留在副本会在协议清理await取消后丢失；原位
共享AtomicBool，await前失效。消费回执同样先共享记unknown，再写协议；真实CDP
夹具在evaluate已发出时断ack或drop实际dispatch future，原运行仍unknown，不重放。
原验证入口又真实关闭发出use的IPC客户端，原UUID再读，两OS／两核独立HTTP观察均
1 input／1 change／0 submit，无网页setter拦截／消息／回执或日志秘密。变更目标、
版本、焦点、过期／撤销及事件重入矩阵保持拒绝／unverified，绝不补写或自动提交。

GTK验证曾在取消重开后保留下拉菜单，改选精确inventory项；真实AT-SPI子树含空child，
原遍历跳过并有内存反例；不是修改产品来迁就测试。原协议负例select同时就绪竞态改
明确屏障。换行密码先拒绝，因为原生password会去换行；cloneNode会保留value，验证
按实际一次input／零change／unverified，不误认空值。原失败日志均保留。

原退出样本固定等待1.5秒并不证明Windows子进程已退；改显式结束并wait自有长活
样本，生产退出链和断言不放宽。并发全套体检取消期限／公网relay超时失败保留，
单项和最终串行均通过，未声称偶发根因已查明。最终Agent Win746／Linux754、原各
2ignored，Desktop84／83、严格Clippy／TS、两OS双核普通表单与原生单次填充均通过。
68项资源回归Windows49／19skip，Linux53／15skip；skip保持真实平台原因。

最终Win47b3f99b／9dcbbe94，Linux62f2151b／8f91ee2e，UI index-BW6e1yqa；完整
命令／hash／日志见PM38.25.2及原compatibility-api-artifacts.json独立qualification，
历史身份不改绑。只恢复自有consumer缺少而Dockerfile已声明的cryptography41.0.7，
无宿主升级、安装／部署、真实凭据清除或WSL／Docker重启。6cf40e9dcdc7…按完整ID／
label／auto-remove核对、仅init／sleep后正常stop，独立确认已移除；原镜像／命名缓存
保留。其它容器未操作；全宿主输出曾截断，不用截断计数声称全部其它状态已相等。

本轮失败体检留下C:/Users/Administrator/AppData/Local/Temp/
fury-health-work-01a291b8-b3d6-7943-8503-9fd2a8865c53，实际3files／539536B；所属
进程已退出，Remove-Item原命令在执行前blocked by policy，保留原位，由宿主／操作者
释放原删除限制；不改工具或move重试。历史Gecko10files／9869847B及原拒删／未知
根保持。成功消费者finally回收，无workspace Agent／Desktop残留；Git与磁盘状态
分开。AG15父项保留团队可信／frame／媒体与站点例外，媒体答复和AG13物理两机等待
原用户回复；全局57=30V／19P／8pending，不把已完成的本地分支冒充全局done。

## 2026-12-20 AG09 控制台脱敏、UTF-8预算和异参回执

旧脱敏器先split_whitespace再匹配含空格的Bearer／Basic，认证分支不可达；普通
键值规则又遗漏带空格、引号及嵌套JSON。旧remote_text／redact先后静默take(4096)，
输出按字符算总预算，既掩盖截断又不等于UTF-8字节上限。控制台回执只绑定UUID，
同UUID异采样时长错误复用结果。原位改为上下文敏感格式保守整条隐藏，普通键值和
无敏感值日志保留；不承诺所有秘密均可识别。单一Sample输出边界负责4096／100000
字节及200条预算、字符边界和limited；count保留字符语义，增加text_bytes。
回执同时绑定归一化时长，省略与2000ms等价，异参拒绝且不重开订阅。

四条新增原断言先红，原Windows真实认证遗漏也保留。修复后专项两平台各8通过，
完整Agent Win750／Linux758、各原2ignored，严格Clippy两平台0；Windows原target
在验收中被其它操作移除，来源未查明，不归因产品。先停相关写入，用户确认后仅在
原目录恢复，严格Clippy和专项重验通过。Windows／Linux的158／159四组合原MCP
入口实际脱敏、Unicode超限、空采样、回执异参／重放、目标与选择保留及清理PASS。
真实产物、命令和日志记PM38.16.3.1；其后仅rustfmt，最终源专项／Clippy通过，
不将历史运行hash改绑新产物。无效分支和重复裁剪删除，英俄帮助及随程序MCP指南
原位同步；test-assistants两项、语法／Ruff／帮助本地链接／diff均通过。

复用Linux镜像的consumer缺Dockerfile已声明的cryptography，首次资源测试11项
导入错误保留；只在自有可丢弃层恢复41.0.7及cffi，68项重跑53通过／15平台跳过，
Windows49通过／19平台跳过，无新增skip。未升级宿主、原镜像或共享缓存。专用
396fb4f26f36edf8538e1c5de114139d65532ed838ef4936f71a05b69e499c06核对完整
ID／label／mount和退出状态后正常stop；auto-remove是异步的，即时查询曾仍见对象，
随后独立确认数量0，不另发强删。其可写层65347584B随容器移除，不声称等量宿主
空闲；原镜像／命名缓存保留，受保护拒删／未知根不碰，无本仓库Agent消费者残留。
不重启Docker／WSL，不安装／部署、不改真实数据。仅完成AG09控制台修复与相关帮助，
Firefox Playwright／完整追踪和AG17整体仍开放，全局57=30V／19P／8pending不变。


## 2026-12-20 AG09 诊断取消不复用授权与共享采样清理

page_request只在返回后保存tabs克隆，原console／HAR的state和receipt随clone复制；
消费或撤销后在协议await取消会丢失状态。两类授权原位共享Arc/Mutex记录，首次
协议await前保存同UUID的unknown；控制台继续绑定归一化时长，HAR继续绑定原字段。
正常返回才覆盖真实结果。Mutex不跨await，授权失效／回放不重开采集。原5条失败
断言保留，新增6条Rust回归均在两平台全套通过；排队取消另证未开始则不subscribe。

原BiDi短时网络／console／HAR共用会话，drop采样future跳过精确unsubscribe／collector。
原位统一到bounded owner，等待者取消只丢接收者；开始后持原锁完成有界采样／精确
清理，之后同会话Cookie可读，最后lease才session.end。不吞协议未知、不承诺必定
cleanup。真实IPC客户端断连并不取消服务端future：必须先观测在途锁再断开，原UUID
回执／MCP重放、新UUID拒绝、独立新授权和run/tab/选择/Cookie完整保留四组合通过。
真实加载Agent Win dc1008f1、Linux e0a003d4，完整hash／命令／证据见PM§38.19.3。

验证器反例也原位修复：console grant不接收sample_ms、HAR状态在log._fury，新增
负例拒绝unknown误判通过；先让原read dispatch取得锁，仍以真实busy为屏障。原独立
关页JS含死Firefox分支与Windows npm路径，替换为已有CDP WS，Firefox网页关页保留。
重启上传重选实际请求的标签；安静页使用data图标并等真实load，不过滤任何网络事件。
CDP标题异步加载须等实际文档，BiDi getTree没有title，不套用该条件。表单无提交在
原文档存活时验证，旧run拒绝不变。原失败均保留，不循环重跑来伪造一次全绿。

Linux普通Firefox关闭依赖EWMH列表，原私有Xvfb未启WM导致asked=false；native_display
显式manager选项仅在自有display启用已声明Openbox，检查真实登记，finally先退出
manager再退出Xvfb。默认／共享桌面不改。原生命周期回归扩展成功／异常／重复及
拒绝共享桌面，69项资源测试Win50/19平台skip、Linux54/15平台skip，无新增skip。
最终Linux同Agent两核六类组合全过程exit0；Windows专项四组合均通过，但最终组合
Chrome Browser.close ack2ms后进程10683ms未退，原ck.cleanupFailed留AG17稳定性，
不放宽产品关闭期限或把kill称正常退出。Windows全Agent两次755过/1公网超时/原
2ignored，精确公网单项曾过；Linux764过/原2ignored、两OS严格Clippy/build通过。
宿主一个example.com AAAA3秒超时，其余AAAA/A成功，与当前顺序连接总预算相符；
只记录该观察，不声称全部偶发归因已定，不改DNS／增加skip。英俄／随程序MCP帮助、
两项助手回归、语法／Ruff／改动块格式／本地链接／diff通过，无新增依赖或待办债务。

只恢复专用consumer的Dockerfile原声明cryptography41.0.7/cffi，未改宿主／原镜像。
46de7b5b729e0cfb962697d210058419764e380a6f11203e5af434c3adbe89d1最终仅init/sleep，
核对完整ID/label/auto-remove/mount后正常stop并独立确认0；原镜像／命名缓存保留，
65,355,776B可写层随对象移除，不声称等量主机空闲。两OS消费者／私有X11／可写夹具
回收；真实安装Agent和原受保护历史路径不碰，不重试拒删。无安装／部署／WSL或
Docker重启。AG09诊断子任务完成；Firefox Playwright／完整追踪及AG17稳定性等父项
仍开放，57=30verified/19partial/8pending不变。


## 2026-12-20 AG17 已解析地址错峰连接与原回归恢复

锁定Tokio1.53.3的TcpStream::connect按地址顺序await；旧connect_resolved把整段
顺序尝试包在10秒内，首项黑洞可隐藏后面可达地址。原代理入口同源。先以等价
串行提取与确定性fixture得到5红，再原位共享一个私有调度：首选家族／家族内顺序
保留，交错IPv6/IPv4、250ms放行、明确失败立即继续，成功／总上限／取消drop所有
候选。没有游离任务或应用数据竞发，已检查地址不再解析，代理不解析目标、不直连
回退；代理DNS+TCP仍共用原10秒。7项新增覆盖双向家族／同家族、顺序、快成功、
错误／空、原候选晚成功、超时与取消释放、真实listener固定地址字节读回。

原公网测试逐字保留：完整Win763／Linux771通过，各原2ignored；最终仅改动块格式
及注释后Win connect_10过、Linux relay::50过，两OS严格Clippy/build exit0。完整命令、
hash和证据见PM§38.26.1，不把当前全部网络失败归于该原因。Windows原双跳网页入口
及Linux同Agent两核六类MCP复合通过，最终Linux两核网络复验通过；最终Windows两核
六类复合也通过。两OS各30次正常退出／0强关，max close_ms1054／805，未放宽上限。
只读observer22次直接stop无失败，1次自有后代样本不构成挂起栈；缺--type的角色改记
unclassified。原ack2ms后10683ms未退失败固定类别保存，历史关闭根因仍未确认。

原两处串行连接／重复超时构造删除，解析器边界注释、英俄帮助原位同步，纠正旧网络
文档把沉默当协议不符的误述；原测试证明沉默只足以判超时。无新依赖、配置、接口、
债务标记或密钥值。帮助本地链接19个、改动Rust块格式、原公网函数未改与diff检查通过。
真实运行hash不改绑：Windows最终dde6921c、Linux最终7b538695；旧格式前的50ad434d
双跳与5f8da7ce Linux复合分别保留其原hash。源码此后不再改变生产逻辑。

专用b8d7b762c199394c9954a49f9eb7d186d4330d41799cccbff16a17f15fe515ed仅init/sleep后，
核对完整ID/label/auto-remove/mount正常stop并独立确认对象0；36,864B可写层随对象移除，
不声称主机等量空闲。无需补包，原镜像fd68170、fury-linux-verify-cache与兼容构建缓存
保留。两平台夹具已退出并清理；历史拒删／未知根及真实安装Agent未动，不换工具重试。
无安装／部署、宿主DNS／系统代理改变、WSL／Docker重启。多地址就绪性子任务完成，
原AG17其余集成／交付、AG09Playwright／完整追踪和原外部条件继续开放，57计数不变。


## 2026-12-20 AG17：最后等待中的正常退出保持正常

原stop在50次先检查／后等待的最后200ms结束后没有再探测即kill，导致实际正常退出
仍按未落盘失败处理。Windows克隆OS句柄、Unix waitid(WNOWAIT)独立确认退出，
暂停时钟下两平台同一第50轮红案稳定重现；第0／1／49轮保持正常。原位补末次
探测，不增加50×200ms预算或OS关闭请求；正常退出短路原无条件kill。原ack但
持续存活仍报ck.cleanupFailed的测试逐字保留并通过。此边界不等于此前真实挂起
的已确认根因。完整证据、最终产物hash与私有Linux会话首败在PM§38.27.1。

最终Win764／Linux772通过，各保留原2ignored；两平台严格Clippy／构建通过。
原Cookie生命周期函数在两OS×158／159实际验证关闭重开落盘、已有环境保留、
取消／失败／两跳租约，夹具全部回收。无依赖／数据格式变化，英俄帮助原位同步，
无安装／部署／Docker或WSL重启；原保护目录保留。57父任务计数保持不变。


## 2026-12-20 AG05：重放响应不复用过期的入场权限

兼容HTTP普通结果返回前复查Token，Replay提前返回跳过该检查。以临时SQLite
的精确Token使用时间触发器，在首次鉴权后真实撤销，Win/Linux同一真实TCP
回归均得到旧HTTP200；修复后撤销／到期401、基础／附加权限收窄403。原位
复用ApiAccess检查endpoint+required_scopes，普通／重放共用，不新增认证器。
原同Token成功／失败回执、参数冲突、旧通配权限和当前run语义保持；拒绝重放
不删除原回执、不重做写入。触发器只属测试根，无生产钩子／延迟／重试。

最终Agent Win765／Linux773通过，各2原ignored；严格Clippy/build两平台exit0。
原双核实际API入口新增四分支断言，与真实两跳、Cookie、组／资料写入、批量撤销、
重启和无秘密回执同时通过。完整命令／源码／产物身份见PM§38.7.4.1，英帮助原位
同步。自有浏览器／Agent／临时数据库／私有会话退出回收；专用consumer
6dd32a150caeeddaea9ac02924e0a7adb3115190674f1fb0caf93e9962d9286d核验完整ID、
label、mount、auto-remove且仅init/sleep后正常stop，独立对象0；36,864B可写层
随对象移除，非主机等量空闲声明。原镜像／命名卷缓存、未知／拒删目录及真实
用户数据保留，无安装／部署／Docker或WSL重启。57父项30V/19P/8pending不变。

## 2026-12-21 AG01／02 原生策略维护获批

用户明确同意维护Firefox原生补丁并做隔离构建验收；此授权不含现有安装、真实数据、
发布或部署。先核对固定159的源码／构建／许可和按环境可信策略，再保留原敏感限制
启动保护直到实际资格完成。不把普通prefs、安装级全局策略或裸BiDi代替限权实现。
原AG04复用和AG09完整追踪选择仍等待各自答复；本次授权不代答这两项。

接续原AG01端点隔离，先完成PM§38.15.16有界普通标记读取：现BiDi先完整读入才
检查大小，两类标记跟随链接。原位修复并以真实启停回归，不另建协议或削弱权限。

## 2026-12-21 AG01 有界端点读取实测

原Linux链接红测实际接受旁环境12345；Windows原红测在创建链接时即报1314，
是夹具权限限制，不是产品红测。共用读取器检查路径及已打开句柄，拒绝末级链接／
非普通文件，读入限额加1；保留1024／5字节、回环、原轮询及原生profile核对。
两平台聚焦20／22与完整Agent767／778（各保留2ignored）、严格Clippy和构建通过。
同最终产物运行原双核Cookie生命周期，两平台exit0；正常关停重开保留、失败／
取消／租约、旧端点恢复及原生系统权限隔离均通过；Windows链接覆盖限制保留。
源码、实际产物与命令证据存既有gecko-endpoint-artifacts.json独立字段，未改绑
历史验收。自有可写夹具已回收，专用容器复用原生策略任务，未重启Docker／WSL、
安装或部署。完成端点边界子项，不关闭AG01／02原生限权或改变57父项总数。


## 2026-12-21 AG01／02：原生策略维护、真实同构建回归与开发入口修复

现有apply.sh原位支持独立Gecko series，保留Chromium默认；版本／公共配置blob／
ChromeUtils哨兵与只读／幂等／冲突拒绝通过，完整MPL和原归属保留。Archive位于
父Git目录时，GIT_CEILING_DIRECTORIES必须设为源的父目录；设源本身仍会发现父库。
继承Git上下文清除，原CI列表修复真实CRLF解析失败并覆盖两引擎；离线19项全通过。

基线与候选在同一固定f24d59ce源码、同一对象目录顺序构建：79m22s／22m04s均exit0，
未减LTO／PGO。原生基线红测仍接受可写prefs，新补丁读取只读进程配置并拒绝畸形值。
Linux真实快捷键、RDP、重开、旁环境、普通内容和正常Quit通过。Marionette的content
ExecuteScript仍处于特权sandbox；真实网页自己记录ChromeUtils／reader均undefined，
不能用诊断sandbox的可见性当网页暴露。模块加载时注册已拒绝，未冒称到达toolbox函数。

原Mozilla stage-package生成隔离运行包并正常strip；其原生摘要与未打包dist/bin分开。
只补原properties.json，不下载字体／语言包；local来源manifest明确不是官方发行包。
原Cookie入口先复现core.damaged：显式FURY_CORE的Gecko命名pin未被版本读取识别。
现只在准确显式路径且bundle身份／必需文件完整时返回命名pin，沿现有选择／使用租约；
原managed归档校验不动。新回归先红后绿，覆盖空文件、错误Name／Version、其他pin、
使用锁、非显式路径与本地manifest仍被官方校验拒绝；两平台完整Agent779／768通过，
各2既有ignored，严格Clippy均exit0。同一staged候选和最终Linux Agent原样通过Cookie
六键／代理／取消恢复、签名XPI管理与保留、saved-prefs／正常重开断言，所有夹具回收。

Windows验证器先将等待入场的launcher纳入自有kill-on-close Job，再准其派生；
原launcher退出后仍有所有后代的准确所有权。成功／失败／重复、启动失败及无关进程
保留2项真实回归通过；完整夹具Win／Linux各71项，分别19／17平台跳过。原Windows
内核策略红测保留，Windows原生候选构建／绿测尚未完成，不以Linux结果替代。
来源、原始失败、最终源码／原生库／日志摘要与命令在原gecko-control-scope-artifacts。
源码／对象／运行包为可复用构建缓存，真实数据、安装及保护目录未改，无服务重启。
本节维护与Linux同构建闭环完成；AG01／02原生其余策略及最终团队集成仍待开发，
四项敏感启动前拒绝保持，57父项30已验／19部分／8待办不变。只按原授权交付用户Fork。

最终Windows Agent还通过原发行Gecko的显式开发入口完整Cookie桥接、六键操作、
端点恢复、取消／租约与普通退出回归；保留原核。该入口实测不替代Windows补丁核资格。


## 2026-12-21 AG01：Windows原生验证输入与交叉构建阻塞解除

继f15fc25完整同步用户Fork后继续Windows缺口，未把Linux资格当成跨平台完成。
原验证器直接复用已有native_click准确PID／遮挡／前台检查，确认没有按住的组合键，
再发送真实F12／CtrlShiftI，异常时释放已按下键。外来前台／已按住键回归零发键；
聚焦3项通过，完整夹具Win／Linux72项分别跳过19／18。原Windows内核允许对照
和单独prefs禁用对照通过，原版真正限权红测仍失败；不把prefs对照算原生资格。
更新后的验证器在同一Linux候选上完整允许／拒绝／RDP／重开／Quit再次通过。

固定上游支持Linux交叉构建Windows，宿主PATH无mozmake不构成外部阻塞。
复用单份源／Clang，显式Windows MOZCONFIG＋独立目标obj，不改原Linux配置。
原win64 PGO按任务／SHA核对，Rust1.95只补Windows std，32位宿主依赖只装自有
容器。首次原get_vs.py配置因微软连接RemoteDisconnected在7m46s退出；
临时下载目录在失败时清掉所有下载，未出现编译失败。保留原失败，按同一固定
vs2026清单／SHA、单份缓存、2并发／2尝试补齐。361包由容器完成，6个失败包
由宿主同地址取得且再次核对同一SHA后直接入缓存，无额外文件副本／新代理。

全部367包通过摘要；原解包器产生12316文件／7067981268逻辑字节SDK和overlay。
第一次内存注入只改下载cache参数，后续extract仍找临时cache而失败；改为仅
让工具临时目录借用已验cache的链接，原源码／解包逻辑不变，成功后临时根回收。
显式WINSYSROOT把完整SDK交原configure重验，Clang22.1.8／Rust1.95／
SDK10.0.28000／Wine／原PGO／LTO全部通过，exit0。未伪造bootstrap索引。
原mach build -j4已启动独立Windows目标；原始失败／最终源码、SDK／命令和句柄
保留既有证据与STATE，编译结果／Windows原生资格尚待该真实构建，不提前关单。
所有4项敏感限制保持拒绝，安装／数据／宿主服务不变。57父项总量保持。


## 2026-12-21 AG01／02：Windows原生候选与同构建集成最终验收

固定f24d59ce源码在Linux容器用显式Windows MOZCONFIG、独立obj、Clang22.1.8、
Rust1.95、SDK10.0.28000、Wine、win64 PGO及full LTO交叉构建；configure和
mach build -j4均exit0，构建约73m57s。lld-link的xul.dll主LTO链接实际完成，
日志记录完整资源和637 compiler warnings；警告未被改成错误，也未降低PGO/LTO。
Mozilla stage-package exit0。stage不自动含Camoufox原properties.json，沿已有Linux
做法补入原dist/bin文件；local qualification manifest准确记录源／补丁／SHA，
没有写官方归档摘要或改managed校验。隔离候选复制到dist-win，仅作运行证据，未安装。

Windows候选第一次原生验收在锁定RDP拒绝处暴露验证器只捕获ConnectionRefusedError，
实际socket TimeoutError被冒泡；保留首轮失败，补捕获有界TimeoutError。最终真实
Windows候选通过允许／锁定DevTools、可写prefs后锁定、F12／CtrlShiftI正负、RDP
允许／拒绝、框架／Browser Console／Server／Startup入口、同profile重开、旁环境、
正常Quit、可执行文件和xul.dll摘要、Job后代清理。Job每轮remaining=0，候选最终日志exit0。

同候选运行现有Agent原入口：Cookie六键／代理／取消／恢复／端点与清理通过；签名
XPI永久安装、篡改／无签名更新拒绝、重启卸载通过；saved prefs默认优先级、失败
保留、两次正常重开和Cookie／LS／IDB保留通过。首轮manifest文件名只写了
fury-local-qualification-manifest.json，原verifier准确要求manifest.json；保留原文件
并补同内容manifest.json，没有改Verifier合同。Windows原生候选和集成结果均写入
原gecko-control-scope-artifacts.json；候选仍不是官方managed archive。

本次关闭的是AG01／02的原生DevTools维护和同构建Cookie/XPI/prefs子项，不关闭父项。
密码／书签导出、可信单次填充、退出擦除及团队双客户端撤权／失锁／取消／加密交接
矩阵仍需各自原生能力和最终集成；Agent四项敏感启动拒绝保持。无安装、真实数据、
发布、外部服务迁移、Docker/WSL重启。原57父项30已验／19部分／8待办口径不改。


## 2026-12-21 AG01／02：原生数据导出限制与双平台最终闭环

沿同一f24d59ce准备树维护0303：system-only ChromeUtils读取不可写进程配置，
缺省／false允许，true及显式畸形拒绝。密码CSV、about:logins记录／消息、侧栏
LoginDataSource、书签HTML／手动JSON、Library重放和整份profile归档实际入口
均受约束；自动Places恢复快照保留。第一次只补CSV／书签的Linux候选通过后，
续核发现侧栏／归档缺口，独立真实红测失败，补齐后最终重新构建／打包并复验；
不把第一版通过当成扩展后的资格。原Agent四项敏感启动拒绝未修改。

Windows命中保护曾先拒绝、后诊断命中目标，合成器延迟仅为假设；有界等待和
改变Library顺序后仍失败，发键前独立观察为外来Chrome_WidgetWin_1覆盖且指针
随后移动。共享native_click有界等待同一标题点归属，不点击遮挡者，不重复发键，
持续遮挡／移指针仍零输入。操作者明确提供独占桌面窗口后原完整图形矩阵exit0，
保护保持；不能由此将延迟假设称作外来遮挡根因，全部先前失败保留。

最终Linux构建27m56s、Windows原生构建25m50s及两端stage-package均exit0；
Windows后续JS-only源变动由原打包器更新，未声称再编译native库。保持原PGO／
full LTO与固定工具链。两端canonical manifest各8文件SHA及原生运行日志5文件
身份一致。原完整图形矩阵各18轮模块／UI、6次快捷键、RDP正负和正常Quit通过；
同候选Cookie／签名XPI／prefs原Agent回归各3条exit0。最终夹具两端78项、
各19平台跳过；离线19项、Ruff、hunk／重复创建、series与嵌入JS解析通过。

原gecko-control-scope-artifacts.json保留第一版、红案、最终manifest与日志摘要，
清掉已结束的active-build字段；不改绑早期证据。旧候选清单
fury-local-qualification-manifest.json与当前manifest.json已不同且无源码调用，
仅移除这份自有过时文件（1173逻辑字节），其历史内容／SHA保留原证据。
夹具已回收；单份源码／对象／候选／Docker缓存继续复用，原拒删根未重试。
子项完成不关闭可信填充／退出擦除／最终团队矩阵，不改变57=30V/19P/8pending，
没有安装、部署、真实资料修改或Docker／WSL服务重启。


## 2026-12-21 AG02／AG17：异常恢复标记明确拒绝且保留原数据

原unsynced::base用ok折叠缺失、读取失败与JSON损坏，真实红案证明会失去恢复屏障。
原位返回Result<Option<i32>>，只接受真正缺失或有界有效标记；团队拉包／启动前、
关闭扩展管理和带状态复制目标在写入前核对。不新增恢复服务、自动删除、基础版本
猜测或失败上传擦除；可信修复后复用原同版本保留／异版本整体另存和正常上传。

Windows实际NotFound还包含父路径为普通文件，须核对祖先目录；相对FURY_HOME
仍支持。错误不含文件内容或系统路径。原真实快照遇到Gecko超长文件名，原位采用
Windows扩展路径并纳入空目录和悬空运行链接；不跳过读不到的文件，两项回归通过。
签名扩展验收旧return会跳过后续恢复，删除该死分支，沿同一验证器完整执行。

Windows770／Linux781 Agent全套通过，各保留2ignored；strict Clippy／build两端
exit0，TypeScript／Ruff通过；夹具80项两端零失败、平台skip19／20。真实两Agent
双端全部恢复／扩展／六键／缺失容器／取消撤权／加密交接exit0，cancel及revoke
均applied25／failed0／not_run975。损坏拒绝保持每个文件／目录和旁环境，可信修复
后同版本恢复及异版本完整另存均独立核对。命令、产物身份、首败及清理见PM38.28.1
和既有gecko-team-pending-artifacts.json新增独立字段，不改历史证据身份。

实际使用官方managed159：本地源码资格manifest不是官方归档，不为通过本次团队
测试修改校验或伪造身份。先前原生补丁资格与本次团队流程不冒称同一组合验收。
同最终WindowsAgent原page-regression双核六类全PASS，30normal／0forced，最大
close_ms1871；保留此前真实挂起，不将本轮通过断言为那次失败的因果修复。

临时PG／数据／浏览器／Agent／server及私有X11／WM／DBus／keyring均退出回收，
安装版与其它Docker服务不动；原consumer7ddaf909及可复用缓存继续使用，历史拒删
路径保持。四项敏感启动拒绝不变，无安装／部署或Docker／WSL重启。完成恢复边界
子项不关闭可信填充／退出擦除／最终原生团队矩阵，原57父任务30V／19P／8pending。

## 2026-12-21 当前用户安装更新授权

用户核对桌面与源码差异后明确要求“都请更新到最新的版本”，本次允许更新本机
Windows 当前用户 Fury 桌面与配套 Agent，目标为自有 origin/custom/main 的已验证
源码 febe1f8。替换先备份并核对空闲，保留数据／配置／凭据／内核和回滚；不扩展到
上游覆盖、远程部署、内核候选安装、真实资料删除或 Docker／WSL 重启。验收见 PM38.29。

本次 Windows NSIS 构建／更新均 exit0；实际新桌面／Agent 已加载。Agent27964ed9
与release／暂存侧车完全相同，安装桌面ba5dafad与release4bd1e00c仅已知UNK→NSS
三字节不同，最终安装包3d340351。所有运行代码源自febe1f8；之后仅文档提交，不
伪造程序已由文档提交重新构建。详细命令、完整SHA与证据见PM38.29.1。

原12表投影／完整环境及内核文件树／设置／系统代理不变；新版本只执行既有增量
schema，添加分组／身份四表及两列。有效API列表按旧快照精确ID集验证，不能把
软删除行计入有效列表而误报丢失。原57项机器凭据摘要一致，vault可读且无坏代理。
原安装字节与自洽SQLite／Local Storage回滚保留，原Docker consumer仍running。

窗口可访问不证明Agent已监听：两次本机冷启动约32–37秒后实际IPC可用；保留早期
未就绪探针，不归因于未验证假设或声称修复。历史被宿主保护的旧assets根继续保持，
不借此安装更新重试删除。新隔离测试根回收，target重复包实际删除164024027B；
最终包和回滚、可复用缓存保留。只完成本机安装子项，不关闭原全局未完成验收。
## 2026-12-21 AG15 媒体规则委托

用户对原“禁视频”的音频／下载／手动播放问题答复“按照你的建议即可”。据此确定：
禁视频阻止视频资源加载（包括手动播放），保留独立音频，不以禁自动播放替代；
明确允许的站点除外。音视频复用资源按视频阻断，不承诺单独提取其中音轨。
该答复解除产品语义等待；实际双核拦截、站点例外与重开验收仍由开发者完成，
不将决定视为功能已实现，不改变凭据和四项Gecko敏感限制的原验收。

## 2026-12-21 Gecko目标模块与OTP原始属性

159将password输入的one-time-code规范化为autocomplete空property，但原attribute
仍标记OTP。旧本地TARGET读property的实测Firefox漏拒绝，原负例仅prepare后改属性
先触发descriptor失效，掩盖入口；修复为getAttribute，并在原双核验证器增加prepare
前负例。新Agent双OS双核通过，不开启普通敏感表单、团队限制或额外秘密库存。

0304以MPL系统模块保存短时原Document／节点授权和无秘密回执；页面export访问
被原生权限拒绝，原生Xray setter一次写入且同轮次observer排空。网页自身获得其
账号字段值是登录行为，不承诺向该网站或任意system代码隐藏密码。旧候选缺模块、
OTP首败和sandbox诊断保留，普通content import包装器本身可返回，不等于可读export。

两OS原native all、同核Cookie／XPI／偏好及本地填充全部通过；Win770／Linux781、
strict0，fixture各80项（19／20平台跳过），具体身份见PM38.15.19。Windows实际
build ID变更引起23m54s full-LTO重新链接，不误报纯JS打包。四项启动拒绝、真实
安装内核／数据、Docker／WSL不动。团队发放消费／wipe／最终矩阵仍为开放验收。

## 2026-12-21 OTP修复本机交付

实现c2d521e已同步自有Fork，并按原“都更新最新”授权完成当前用户安装。Agent
与release／暂存同为d5efb413；桌面c147a0b6仅预期三字节bundle标记差异，最终
包ff2b1d29。UI源／锁／318项前端输入未变，原产物复用与tsc检查，未运行Vite
清空或重试历史assets根删除。原NSIS0、真实原生关于／MCP32／双核填充／快捷
方式重开均通过；全部16表schema／76554环境文件／两核／配置／签名／57凭据／
系统代理摘要不变，详见PM38.29.2及gecko-credential-update-identity。

首轮release Firefox的25秒BiDi命令超时按原合同result_unknown，不重放秘密；
保留失败与runtime，新独立授权夹具及安装版双核完整通过，不将一次超时归因
为已修复代码。原有回滚不覆盖，实际前一安装精确程序／旧包／一致SQLite位于
同根otp-predecessor。无真实环境启动、正式内核替换、团队部署或WSL／Docker重启。

## 2026-12-22 补丁校验跨平台输出编码

本轮Windows补丁套件真实首败：测试子进程输出UTF-8，但subprocess按宿主GBK读取，
重复文件的正确拒绝信息反而触发UnicodeDecodeError，stderr成为None。仅在原
PatchValidationTests.check显式固定子进程PYTHONIOENCODING与父读取为UTF-8，
不改补丁校验结果、标准负例或POSIX入口跳过规则。修复后Windows2项通过／17项
按平台跳过，原Docker内Linux19项全过；首败与最终日志保留，不能用Windows跳过
替代POSIX执行。此修复不改变内核、Agent、正式安装或用户数据。

## 2026-12-22 AG15 Gecko原生资源策略资格

0305按immutable CAMOU_CONFIG在原nsContentPolicy和HTMLMediaElement资源选择
拦图片／视频，独立音频保持，准确加载文档origin例外不继承顶层／资源域名，
opaque不获例外。Firefox159的srcset／picture属于IMAGESET，必须复用
IsImageType覆盖；只比较TYPE_IMAGE会漏拦。blob／MSE／srcObject在消费入口
拒绝，不为拦任意fetch而扩大禁全部网络，也不承诺拆出音视频复用资源的音轨。

原Windows候选禁图真实red保留，两OS原对象与PGO／full-LTO重建／打包后
各28次媒体观察和all、Cookie／签名XPI／偏好复验通过，详见PM38.25.3及原
证据索引独立native_media_policy_qualification。缓存先用同URL同环境预热，
阻断重开时零像素／零视频消费，再放开重开实际命中图片缓存；不是新URL重开。
跨源和opaque iframe、混合畸形／NUL／100／101项和音频保持同时验证。

Windows目录编译的首次exit0明确忽略子目录，不当编译证据；真实目录编译
及最终20m50s原full-LTO均通过。宿主mount的copy2 utime失败仅是元数据
保留不受支持，按内容复制并逐项比对8文件，不触碰历史删除保护或正式内核。
新增双origin夹具部分bind失败不能shutdown尚未serve的server，否则死锁；
仅shutdown已启动线程对应server，所有listener仍close，成功／异常负例通过。

Gecko资格不是双核产品开通，Chromium源码缺BUILD.gn／chrome/VERSION，
Agent／UI与团队凭据、四项限制最终资格保留；不改正式数据、core pin或安装。
Linux本轮含真实快捷键，Windowsall无宿主输入，不宣称重跑Windows快捷键。


## 2026-12-22 AG15 环境资源策略与启动串行保护

资源策略复用MachineOverrides原JSON，缺失／null编辑保留旧值、显式对象关闭；
活动环境先关闭，团队编辑复用profile_identity_lock与启动同事务串行，锁后重查
权限／当前值并按clock_timestamp判断活动租约，普通旧客户端改名不误清策略。
两OS真实PG/API已观察请求等待该锁后owner409；无指纹编辑权仍403，原数据保持。
不另建锁、表、缓存配置文件或第二套原生控制协议。

Shared公开输入必须是object；Serde派生struct可接受[]，url库可接受通配主机，
因此明确拒绝这两者并加入回归。资格仅绑定本地原native成功候选的8文件和
capability1，不给官方archive伪身份，也不声称防本机文件所有者。启用前在代理／
环境写入前核验，默认关闭路径保留。原资格verifier在实际media/all成功且原
manifest未变后原子写入；失败保持原manifest并回收pending。

原Agent媒体验收初版loopback请求被原本机子网保护拒绝，夹具改为仅在自有认证
代理内映射.invalid来源，未放宽产品防护。最终null／旧客户端／clone／Agent
重启与缓存真实重开、音频及旁环境通过；两OS严格检查／真实native原回归通过，
Server70真实PG零skip；保留首败及最终日志，详见PM38.25.4。AG15父验收及四项
Gecko敏感拒绝不因后端子能力而关闭，正式安装／数据／部署／Docker与WSL不变。


## 2026-12-22 AG15 原生媒体编辑与验证器事件边界

原Advanced媒体控件复用原布局／JSON保存，缺省允许，严格来源校验在保存代理前
完成；机型重置保留媒体策略和core pin，避免旧客户端“省略保留”导致伪重置。
两OS原生保存／重开／关闭／清空／恢复及实际资源消费通过，详见PM38.25.5。

X11树枚举遇瞬态下拉窗口销毁会让默认BadWindow终止整个验证进程。仅在原
owned_window中短时XGrabServer保持快照，finally无条件Ungrab／Flush／Close，
不加永久忽略错误或产品窗口补丁。原fixture新增异常释放回归，双平台88项通过
（19／20项平台skip）。GTK原生select的选择在menu子节点；焦点及running行
刷新要等真实UI事件，停止要等可用行证明回执已完结，不把running已删当操作锁
已释放。原失败／最终证据同存；没有重放未知写入或放宽产品operationBusy。

只读debugfs确认旧Chromium源码和旧对象仍在原core/.linux-build.ext4，
原HEAD／158版本与项目记录相同；空core/src是卸载后挂载点，不应重新下载
第二份源码。原镜像未写入／挂载，提权挂载等待用户授权；Docker／WSL不重启。


## 2026-12-22 Cookie原管理器的行内入口

用户询问导入／导出／管理／编辑在哪里，原功能只在恰好单选后出现“网站与数据”。
普通环境行增加原Cookie面板直达，仍用cookieKey完整身份，未选中键盘进入不改变
选择、不启动浏览器或扩HTTP权限。借用列表来自shared而非cookieProfile的profiles，
因此保持原范围，不加无效入口。原样式／翻译扩展，无第二套管理器、CSS或依赖。

原Windows／GTK两宽两主题CRUD、导入／导出／实际保存文件及独立读回PASS，
两OS待启动队列与旧工具栏、原React权限／遮罩／撤权／迟到响应／移除环境回归
PASS，详见EW44.23。旧产物缺按钮red和Linux测试误写英文tab的首败保留；后者
实际截图已显示正确面板，只修验证器标签及指南，不为测试改产品。fixture退出
回收，父任务／四项Gecko拒绝／真实数据／Docker／WSL边界保持。


## 2026-12-22 Cookie入口本机交付与完整保留

4554762已提交／同步Fork后沿原“都更新到最新”授权构建当前Windows NSIS／
sidecar，复用逐项相同的478项前端输入／产物。release与实际安装程序原Cookie
fixture／原生文件保存通过；真实安装普通行控件打开精确环境及管理／导入导出
标签，但不刷新读取或编辑真实Cookie。NSIS0，安装Agent0f544cb5与release／
sidecar相同，桌面b15748f3仅bundle标记UNK->NSS，最终包d9a34449，详PM38.29.3。

原先0环境／设备／计划／AI，先保存完整保留摘要与现有回滚根内有界predecessor，
正常关窗／idle退出及确认的旧安装MCP退出，不动父客户端。before／after的
16表schema及完整行摘要、7棵内容树、76554环境文件／8186000565B、57vault、
配置／签名／系统代理全部相同；最终快捷方式单实例／冷启动与轻量metadata再次
通过。新桌面保留，Docker／WSL／真实core与数据未改，原历史回滚不覆盖。

仅删除退出的本轮capture助手和target重复安装包165487340B，原生LiteralPath并
检查不存在；最终包／必要首败／缓存／回滚保持。历史拒删根不换工具重试。57父项
原范围不变，当前安装使用4554762产品代码，后续文档同步不伪装为重新构建程序。

## 2026-12-23 混合工作区凭据按环境来源路由

源码盘点发现连接团队服务器后，凭据五个Tauri命令仍按全局shell模式判断，
因此同一界面中的本地profile会把列表、保存、删除、TOTP和填充错误地送到团队分支。
保留既有权限和local-only填充边界，原位让桌面API与Logins携带Profile.origin，
后端复用local_for：local走Agent vault，team/shared走团队权限分支，缺省origin才保留
旧的全局模式兼容行为。CSV导入显式标记local。作用域单测、85项Desktop Rust测试、
Clippy、Vite/Release构建及隔离Windows Chromium凭据验收通过；团队在线服务双客户端
验收未在本轮重跑，不能据此声称团队部署完成。

## 2026-12-24 AG15 最小团队权限的原生账号入口

真实团队后台填充两OS两核通过后，沿原GTK两客户端注册／核对码／组织密钥交接
验收发现：view+launch可读取metadata-only凭据并获单次服务授权，但唯一Logins
所在的环境编辑器入口只对edit_profile／edit_fingerprint开放。仅检查Tauri命令
和后端路由会漏掉该成员实际进不去的路径。有效红测为
dist-win/ag15-team-fill-gtk-chromium-rights-red.log，不将之前开发壳／验证器首败
当作产品权限证据。

原环境行对同团队launch／reveal开放现有入口；无环境／指纹编辑权时只开放Logins，
环境保存和其他页禁用，save派发前也返回。账号管理随RevealSecrets、填充随Launch，
不把环境编辑权限等同秘密显示权限，不建第二个账号面板或库存。服务端／Agent
实时权限、原Gecko受限启动拒绝与跨组织密钥边界保持。

原GTK双核实际保存／metadata-only入口／默认独立确认／取消／准确一次写入零提交／
撤权拒绝恢复／正常停止和真实密钥交接通过，原本地双核UI回归通过；详PM38.25.6。
独立HTTP页面只回报匹配和事件计数，秘密未走网页消息、普通字段、日志或本地副本。
AG15记partial而非完成；Windows原生、Chromium媒体及发行原验收继续保留。

## 2026-12-24 AG05/EW21 identity authority after lock waits

The team identity HTTP route authenticated the session before waiting on the shared identity advisory lock, then used that stale caller snapshot through profile/operation reads and writes. A real non-superuser PostgreSQL test held the lock, revoked the request session after pg_stat_activity confirmed the HTTP wait, and reproduced HTTP 200 where 401 was required. Permission removal after a lock wait was the corresponding 403 case. No real application data was used.

Reused the existing `require_live_session` plus effective `View`/`EditFingerprint` checks after the advisory/profile wait, after operation-row reads, before returning a prepared plan/replay, after audit writes and before commit; copy additionally rechecks `CreateProfile`. Status/replay paths use the same live-session boundary. A denied transaction leaves the profile, operation record and audit count unchanged. No migration, permission, scope, UI or team-reset behavior changed.

Windows and Linux real PostgreSQL Server suites each ran 80 tests: 80 passed, 0 failed, 0 ignored. Both built Server processes against owned tmpfs PostgreSQL also passed the actual HTTP identity route wait/revoke matrix (`IDENTITY_TEAM_WAIT_AUTHORITY: PASS`); strict Clippy/build passed on both OSes. Ruff E9/F, Python AST, diff check, and removal of all references to the old autofill-only lock helper passed. The pre-fix HTTP baseline returned 200; after the in-place fix and rebuilding, both current-source Server processes passed. Red/green observations are retained under `dist-win/identity-authority-*`.

Owned fixture containers exited and were removed without volumes. Other Docker containers and WSL remained running. This closes only the identity wait-authority code gap; AG05 remains partial because team-wide reset and other original dependencies remain, EW21 retains its documented Firefox scope, and AG15 Chromium media still awaits the protected ext4 source mount. Global total remains 57 = 30 verified / 20 partial / 7 pending.

## 2026-12-24 AG05 team launch authority after database waits

Continuing the team-reset launch dependency exposed a separate existing defect in `acquire_lock`: it rechecked permission after the identity advisory lock, but not session validity, and retained pre-wait hardening flags/domain lists across lease-row and audit waits. The new real PostgreSQL/Axum regression and the existing actual HTTP verifier both reproduced a revoked session returning 200 instead of 401. The baseline full suite was 80 passed / 1 failed; red runtime/HTTP logs remain in `dist-win/identity-launch-*`.

The maintained handler now reuses one `require_launch_authority` function for the current session, Launch and conditional ManageAccess at admission, after identity waiting, before returning holder details and before commit. Restrictions and domain policy are resolved after database writes; denial rolls back the original lease, profile/identity state and audit. No new permission, dependency, route, migration, UI, reset mode or deployment was introduced. Original duplicate permission branches and pre-wait restriction/policy assembly were replaced, not retained alongside a second implementation.

Windows and Linux full Server suites each passed 81 / 0 failed / 0 ignored against actual non-superuser PostgreSQL, with no database skips; strict all-target Clippy/build passed on both. Both newly built Server processes passed the same actual HTTP identity and launch matrix, including normal/forced/conflicting locks; session revocation, normal/OIDC expiry and disabled accounts; Launch/ManageAccess withdrawal; narrowed export/reveal with current domain restrictions; unchanged denied lease/profile/operation/audit state and independent owner recovery. The HTTP verifier's added independent-owner check initially kept a lease and made project cleanup return 409: it now unlocks the exact returned lease and removes its domain list before emitting final PASS. A concurrent Linux invocation was rejected before allocating anything while Windows owned the shared fixture name; the successful checks ran sequentially. These observations are retained separately from the final exit-0 logs.

Final Windows Server SHA-256 is `053125667c973482ee0cf32ef53e91a0c50dc3bf6873f24f532014e059d7de42`; Linux is `00b239bc39d792a025c8cf1a2927df5601840069499017156a6bea7bd321f1d0`. Owned fixture processes and tmpfs PostgreSQL containers exited and were reclaimed without persistent volumes; existing Docker/WSL, real profile data, installed app and protected historical cleanup objects remain untouched. STATE and PM §38.7.2.2 retain AG05 team-reset generation/old-client fencing as open work. Global totals remain 57 = 30 verified / 20 partial / 7 pending.

## 2026-12-24 AG05 team reset generation fence

The remaining team-reset boundary is now implemented in the existing identity
protocol. `reset_profile` is a new stable permission bit (8192); legacy numeric
grants are not expanded. Preview and confirmation are independent, owner-bound
and version-bound. The server sets `profiles.reset_phase=erasing` before
removing bundle files and rows, pending cookies and leases, then rotates the
fingerprint seed, clears the bundle version and increments `profiles.data_epoch`.
A failed erase keeps the durable barrier and the same receipt for continuation;
an applied reset replays its original receipt.

Every ordinary profile mutation and data transfer checks the barrier. After the
first reset, lock/upload requests from clients missing `data_epoch_supported`
are rejected before a lease is issued. The Agent treats epoch zero as the
compatibility baseline and, when the epoch changes, removes the local browser
tree plus recovery/unsynced markers before core startup. Server credentials and
autofill records remain outside the browser-data bundle by contract.

Evidence: the real disposable PostgreSQL HTTP verifier passed explicit denial,
preview, lease blocking, bundle-file removal, epoch rotation, legacy-client
fencing, modern-client launch and receipt replay (`IDENTITY_TEAM_RESET: PASS`);
the existing identity wait/launch checks also passed. The full real-PG suite
passed 82/82 and reclaimed its tmpfs fixture. Strict Clippy passed for
shared/server/agent/desktop and the Desktop TypeScript/Vite production build
passed. AG05 remains partial until its other original dependencies and global
acceptance are closed; global totals remain 57 = 30 verified / 20 partial / 7 pending.

## 2026-12-24 AG05 team reset erase/replay isolation

The real HTTP red test reproduced a competing prepared reset becoming `erasing`
after another member's reset had committed its durable barrier and failed to
unlink a bundle. Review also found that the original eraser released the
identity advisory lock before reading keys/unlinking files and only reread the
receipt afterward. That ordering could let a late resume touch filenames reused
by the next data epoch. The red observation is retained in
`dist-win/team-reset-isolation-windows-red.log`.

The existing handler now checks the current profile barrier before entering
erase, commits that durable barrier, then keeps one transaction and identity
lock across receipt reread, bundle-key lookup, unlink and final publication.
Current session and `reset_profile` are rechecked after the potentially blocking
bundle read and before each unlink. A competing preview remains `prepared`;
an applied receipt returns before any filesystem work. Confirmation, mode,
operation ownership and both original versions are validated before replay, so
a changed `data_version` returns 409. Removed the unused handler state argument;
there is no parallel implementation, new migration, permission, dependency,
endpoint, UI or production test hook.

The existing HTTP verifier exercises a genuine directory-as-file unlink failure,
competing members, a real bundle-table lock, session and permission revocation,
eight concurrent resumes, invalid-version replay and next-epoch reuse of
`1.bundle`. Revocation preserves bytes and the durable barrier; all resumes
return one immutable receipt. Next-generation fixture bytes and metadata remain
unchanged by late replay; that assertion uses fixture insertion, not an Agent
upload. Both Windows and Linux current-source Server processes passed this
matrix and all existing identity/launch wait-authority checks. Full real
non-superuser PostgreSQL suites passed 83/83 on each OS, without database skips;
strict all-target Server Clippy/build, Ruff E9/F, Python AST and diff checks
passed. Receipts are retained under `dist-win/team-reset-isolation-*`.

Windows Server SHA-256: `b1faefc6e66d22346e3aad3aa5d29d3949530fb7a17b2b34e2c0d33ac087ee2a`.
Linux Server SHA-256: `2633b5049ef0678a97a4746ccdd40af5928ce973868d29c2143bdd69e2917551`.
The HTTP and suite fixtures reclaimed their services and tmpfs PostgreSQL without
persistent database volumes. Existing caches, installed app, real profiles,
Docker/WSL and protected historical cleanup paths remain unchanged. Prior
Agent/Desktop/UI checks were reused, not rerun or presented as native acceptance.
This closes the erase/replay isolation defect, not AG05's remaining original
dependencies, AG15's media/native checks or live service deployment. Global
totals remain 57 = 30 verified / 20 partial / 7 pending.

## 2026-12-24 AG05 fresh-Agent epoch marker and explicit reset-only entry

The real Windows two-Agent run failed on the fresh second home with OS error 3;
the existing epoch-zero test then reproduced the absent-parent failure. The
epoch marker is written before browser startup, so `record_epoch` now creates
only the existing `profiles` parent before writing. The regression asserts that
an unopened profile gets its baseline marker without a browser tree. Existing
epoch-zero data preservation and changed-epoch erasure remain unchanged.
Red evidence: `dist-win/team-reset-agent-windows-red.log` and
`dist-win/team-reset-agent-windows-unit-red.log`.

Review of the maintained permission path found that the project/custom-role
picker omitted `reset_profile` and the row/dialog required fingerprint editing
to enter identity settings. The original picker and entry now admit the explicit
reset right without changing MEMBER_PERMS. Reset-only members open Advanced;
ordinary Save, copy/replacement, recovery and unrelated credential access retain
their distinct rights. All 15 existing language dictionaries have explicit reset
labels. This replaces permission wiring in place, with no new layout, style,
dependency or parallel production component.

The existing identity verifier now optionally uses two actual Agents and the
qualified Chromium/Gecko cores. On Windows and Linux it passed epoch-zero
preservation, encrypted Cookie upload/pull, reset of both clients' old browser
and five recovery roots/unsynced state, next-epoch bundle reuse, old receipt
preservation of that real upload, same-epoch preservation and normal lease
release. A member with only view/reset_profile successfully prepares, applies
and replays its reset but receives 403/missing edit_fingerprint for replacement.
Separate launch/export/site-data/reveal grants are restored only for browser
handoff phases. Both engines and final IDENTITY_TEAM exited zero on both OSes.

Agent suites passed Windows 775/0 failed/2 existing ignored and Linux
786/0 failed/2 existing ignored; strict all-target Clippy and build passed on
both. Unchanged Server code reuses the 83/83 real-PG suites and strict checks;
the latest binaries additionally passed this actual HTTP matrix. Cleanup suites
ran 93 tests per OS: Windows 74 passed/19 platform skips, Linux 73/20, no failures.
TypeScript/Vite production build passed, retaining its existing chunk-size
warning. The new headless React regression passed English/Chinese permission
DOM and the maintained ProfileIdentity's reset default, disabled copy/replace,
independent unchecked consent, keyboard confirmation and exact reset DTO. Its
interactive API is explicitly synthetic, not native or authenticated-service
evidence; the installed Desktop was neither rebuilt nor replaced for this slice.
Ruff E9/F, Python AST, Node syntax and diff checks passed. Evidence is retained
under `dist-win/team-reset-agent-*` and `dist-win/team-reset-permission-ui-*`.

Linux proxy credentials used the existing private D-Bus/Secret Service lifecycle
instead of the host keyring. The shared wrapper marker is FURY_TEAM_PRIVATE_BUS;
no old marker callers remain. The reused image lacked the cryptography package
already declared by its recipe, so it was installed only in disposable consumers.
The qualified consumer ran nonroot with container-local seccomp=unconfined and
browser sandbox enabled; no --no-sandbox, host sysctl, WSL/Docker restart or
weaker product permission gate was used. Earlier environment failures remain
evidence rather than being counted as passing checks.

Finalizers reclaimed services, tmpfs PG, temporary homes, browser children and
private bus/keyring. The exact owned consumer 41a516c was identity checked and
had only init/sleep before normal stop; --rm removal and absent fixture PG were
confirmed. Its image and named cache are reusable cache, logs are minimal
evidence, changed sources/docs are deliverables. Protected historical roots,
real profiles, installed apps, releases and rollback data remain intact.

Current Windows/Linux Agent SHA-256:
`ad86ea23b7eeecb315ed6c740d3720e7a66ee52d0a72691962bceb13f8aef095` /
`8574ea13d2f3a922012b19a8debeb6e8bdb9d178febe3801dbc3d82d65e56a24`.
Actual HTTP Windows/Linux Server SHA-256:
`b1faefc6e66d22346e3aad3aa5d29d3949530fb7a17b2b34e2c0d33ac087ee2a` /
`8b8523c573ea0330c4b69c042d1326ef20f6810f7c682990fd30714628246b5f`.
The prior isolation-only Linux hash remains attached to its older receipt.
This closes this epoch/permission slice, not original AG05/EW21 Firefox identity
replacement/restoration, combined acceptance, AG15 media/native observations or
live service deployment. Totals stay 57 = 30 verified / 20 partial / 7 pending.
