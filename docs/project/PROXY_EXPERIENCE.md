# PX — proxy interaction and experience

## Gateway sessions (PM03.1/PM03.2)

Import preview, the existing inventory, single-entry form and detail drawer share a redacted
session explanation. Requested region and parameter values are distinct from
the measured exit; no countdown or guaranteed lifetime is inferred. The session
filter groups recognized gateway formats separately from other proxies.

Local details expose **Change session**, with bound-profile impact and a
cancel/confirm choice. An active bound browser blocks the action. The operation
keeps the proxy ID, profile bindings, password, account prefix, front route and
other provider parameters; only the session fragment changes. Previous exit and
health observations clear atomically. A repeated old revision or concurrent edit
shows a refresh/review recovery action, not another silent change. After refresh,
focus returns to Change session so keyboard navigation and Escape still work.
Changing the saved identifier never probes or rotates the upstream service.
Team resources retain their existing permission boundary and no such write entry.

## Team supplier import recovery (PM03.3)

Importing a pinned supplier row is one transfer/save/ack operation. Repeated
submissions and retries after a lost confirmation resolve to the first saved
record; the original sealed credentials stay intact. Unconfirmed or denied rows
remain in the preview. A deleted or changed saved record needs a fresh preview.
The team, session and encryption key are pinned before entering the import
queue, so switching teams never sends an already queued import to the new team.
An older team server shows an update message before any proxy is submitted.
Member key handoff, project edit rights and secret-reading permissions retain
their existing boundaries. Verified local native/server evidence and remaining
real supplier observations are in [PM03.3](PRODUCT_MATURITY.md#pm033-团队供应商导入与失败恢复2026-12-02).

Final source and installed native checks pass, including the account-switch
regression. Manager `7e1958e8` matches the packaged build; Agent stays
`b467e023`. Normal new-profile open/cancel and reopen work. All12 user-table
digests and system-proxy digest remain unchanged (4 profiles,46 proxies).
Existing delivery setup `6add718f` and original rollback are retained.

## PV — visual and interaction redesign (2026-11-27, verified local delivery)

User screenshot correction: the current proxy page is visually poor. Redesign
the existing frontend in place, without changing routing, stored credentials,
checks, identity binding or imported data. Use ui-studio and frontend-design.

Direction: a quiet, precise dark desktop workspace, warm Fury accent reserved
for import, compact two-line rows, distinct column roles, restrained badges and
an integrated toolbar. No hero cards, decorative charts, giant banners or new UI
framework. Retain dark/light themes, keyboard access and the 900-CSS-pixel window.

- PV1 design: retrieve AIGC Radar / shadcn dashboard-01 (MIT, pinned
  `3ba91b1cc83e1bbe4ab35a422ff2a694849c5048`), inspect live preview/source.
  Adapt its tabbed inventory / integrated toolbar / bordered table / detail-sheet
  composition to Fury's native React primitives; no Radix/TanStack dependency.
  Reference: https://aigcnews.cn/ui-library/shadcn-dashboard-01
- PV2 implementation: one page heading with import/add actions, one-line route,
  clickable status summaries, compact filters and contextual batch selection.
  Separate identity, verdict/IP, location, timing and assignment into columns;
  put full observations and guarded secondary actions into a detail drawer.
  Import uses an input/settings pane beside preview instead of a tall stacked form.
- PV3 verification: preserve parser/batch/draft/guard regressions; actual native
  clicks, drawer/Escape/focus, empty/filter/selection, cancellation, long content,
  dark/light, 900x560 and 1280x800 layout. Table headers and row actions remain
  reachable when scrolling. No live provider probes/rotation for visual QA.
- PV4 delivery: Windows build/install with current-data/draft backup and readback,
  task-owned local commit, no upstream push. Retain earlier external waits.

### PV observations and regression evidence

- Replaced the old stacked route/filter/count/result layout, not a parallel page.
  Compact verdicts retain the same result semantics; full time, zone, source and
  errors live in the drawer. Country filters now display localized names/flags.
  The `attention` shortcut includes failed, limited and stale; pure tests cover
  each plus a verified proxy that must not match.
- Sidebar width/spacing and active treatment are shared by sibling pages rather
  than changing when navigating from proxies to profiles. Keep the existing
  compact checkbox contract used by the saved-proxy picker. Native navigation
  asserts the same sidebar width and the picker checkbox hitbox.
- Native WebView layout observed at actual window sizes (not emulated metrics):
  1280x800 has a 432px table; 900x560 has a 262px table; rows are 66px. Native
  dark/light toggles, sticky headers, last-row edit buttons, import fixed footer,
  drawer focus trap/Escape and focus return passed. Screenshots use the existing
  `dist-win/proxy-visual-*` paths. Drawer captures wait for the actual animation;
  the first immediate capture was a transition frame, not an opaque-panel defect.
- An immediate reopened profile could briefly show only the unbound option while
  saved choices were still loading. The old QA used textContent (including hidden
  option sizers). The picker now explicitly shows loading/error/retry, disables
  premature selection/save, and verification waits for loaded visible text plus
  an independent agent binding read. No stored binding was assumed from a label.
- The long-name fixture initially exceeded the existing 200-byte saved-name
  contract with Chinese text; the backend correctly rejected it, but the input
  counted UTF-16 units. Added inline name-too-long feedback before saving, without
  widening the backend/data contract. Native checks exercise both this rejection
  and an accepted long multilingual name (save/readback, ellipsis, drawer wrapping).
- Source scope remains frontend/verification/docs; Rust routes, parser,
  dependencies and locks are unchanged. No real provider checks or rotations
  are used for appearance verification. Previous full Rust evidence is reused,
  not presented as a fresh full-suite run.
- Packaged UI QA initially exposed a stale UIAutomation root/rectangle after
  WebView transitions: UIA returned an infinite bounding rectangle and missed
  the restore notice. Native `GetWindowRect` now supplies resize geometry and
  accessibility queries refresh the same window's root. Failure capture is
  fixture-only and records dialog names/counts, not real proxy input. The final
  packaged run (Vite stopped) passed the complete original flow and both sizes.
- Final `npm run app:build -- --bundles nsis`: TypeScript/Vite and native release
  build passed; existing Vite chunk-size and Rust unused-code warnings remain.
  Final bundle is `index-CS3rOFzF.js` / `index-ZRo8ScWL.css`, identity recorded in
  `dist-win/proxy-visual-candidate.json`; actual native tests consumed this package.
- Final packaged native result: `PROXY_IMPORT_RUNTIME: PASS`,
  `PROXY_NATIVE_CDP: PASS`, and both `PROXY_VISUAL_LAYOUT: PASS`; page errors 0,
  console errors 0 and failed requests 0. The last-row edit is exercised after
  actual scrolling, and a saved binding is read independently through the agent.
- NSIS installation exited 0. Actual installed inventory and split import
  controls load; normal close/restart/readback passes. All five stored tables,
  including historical checks and encrypted drafts, match the pre-install digest:
  1 profile, 21 proxies; no real provider request or rotation for visual QA.
  Evidence: `dist-win/proxy-visual-installed.json`; rollback program files and
  SQLite backup: `dist-win/rollback-proxy-visual/`.
- Installed agent SHA256:
  `c942fa8fa37fd0813305479fb26a850d3847d548eaf3b7fb38c2ac4da0e78b1f`.
  Installed desktop SHA256:
  `1c1923e52d279d56772ed016f76622111e9788978eecabef7bb95ec957b6f514`;
  differs from the candidate only at the established three-byte installer marker.
  Source/docs/tests are committed locally; no upstream push. Current installed
  window is open on the redesigned proxy page. Previous external waits remain.

## User outcome and preserved contracts

2026-11-27 request: review all proxy interactions and improve them using
commercial anti-detect browser workflows. Optimize the existing Fury inventory,
not a second proxy manager. No subscription/Pro tier, service purchase, new
dependency, provider rotation, v2rayN rule change or live credential export.
Keep encrypted credentials, custom IP checkers, explicit protocols, local/team
separation, per-profile proxy IDs, existing sharing, no-direct-fallback and the
previous latency corrections. A checker quota error is not a failed proxy.

## Public design references (retrieved 2026-11-27)

- AdsPower [proxy list](https://help.adspower.com/docs/proxy_list): bulk checks,
  connection-status colors, last check time, conditions/filtering.
- AdsPower [tags/random assignment](https://help.adspower.com/docs/Proxy-tag-Random-proxies):
  filtering saved choices, choosing unused proxies, bulk assignment from profiles.
- AdsPower [export/update](https://help.adspower.com/docs/Export-Update-proxies):
  progress and per-row failure feedback; permissions before mutation. Its paid
  update feature and provider sales/billing are not adopted.
- GoLogin [proxy manager](https://support.gologin.com/en/articles/14442381-built-in-proxy-manager),
  [adding/managing](https://support.gologin.com/en/articles/14810002-adding-and-managing-proxies)
  and [proxy page](https://support.gologin.com/en/articles/14810004-proxies-page):
  official references for saved reusable proxies/profile assignment. Claims are
  limited to content actually retrieved, not an assumed pixel-for-pixel clone.
- Dolphin's old help links redirected to an index, not a usable workflow page;
  it is not evidence of a specific implementation.
- AIGC Radar UI search returned only an unrelated spark chart. Reuse Fury's
  existing tables, modal, tokens, Select and icons; no template dependency.

## Journey review and changes

| Journey | Observed gap | Delivery / observable acceptance |
| --- | --- | --- |
| Discover/list | no search/filters; promotion crowds actions | header with route and totals; keyword, status, protocol, country, used/unused filters; filtered empty differs from empty inventory |
| Select/batch | select-all scope unclear; no clear selection | select visible, visible/selected counts; check visible, selected or failed; drain cancellation with progress; no hidden selected deletions |
| Add one | weak port bounds; stale verdict after editing | validated host/port, explicit protocol precedence; edit invalidates test; save vs test separation; credentials masked; unsaved confirmation |
| Import | dense instructions, lost selection/results on checker change, volatile draft | input/settings, preview, summary hierarchy; offline parse; checker changes preserve selection; retry failed; existing encrypted draft restored after window/agent restart; explicit discard |
| Duplicate/error | block-only preview; duplicates found only after save | highlight within-block duplicates; local existing identity recognized when type is known; keep session usernames distinct; line-level reasons and partial-save summary |
| Health/status | import/form/profile/list show different errors; last check volatile | one semantic result renderer: unchecked/checking/verified/lookup-limited/route-failed/stale; time, source, endpoint evidence; local latest observation survives reopening; no credential-bearing logs/history |
| Diagnose/retry | only edit form exposes diagnosis | row retry and diagnosis; error actionable; checker change never changes identity; no probe on typing |
| Edit/delete | mutation not protected against live use; delete hides assigned exit | backend and UI protect running profile routes; delete assigned proxy requires reassign first; selected unused deletion confirmation and partial result |
| Rotate | one icon can change exit for many profiles | explicit confirmation with affected count, disabled while bound profile runs; backend checks too; successful rotate clears old observation then rechecks through same route |
| Profile binding | saved picker hides ownership/usage; inline stale results | used/unused and running badges; assignment by saved ID; shared-proxy warning, stop active profiles before assignment; inline checks use same result semantics |
| Global front | route not visible from proxies; test and saved state confuse | effective route banner and link to current Settings; save requires profiles closed; test explicitly first-hop only; unsaved/error feedback preserved |
| Close/recovery | accidental scrim/window close loses credentials | encrypted local draft, serialized writes and native close flush; keep/discard choices; keyboard Escape/focus handling; vault failure never falls back to plaintext |
| Team permissions | controls can imply local scope | keep server permission/sealing; team draft isolated by server/account; no claim of untested server E2E |

## Data/API design and rollback

Reuse `agent_settings`: encrypted draft keys and bounded latest proxy observation
keys. No new table/column migration. Draft validation bounds bytes/fields but
does not require a complete valid proxy, allowing partially typed input. Draft
is machine-local, keyed by scope digest, never localStorage or server-synced.
Observation contains only whitelisted status/IP/location/timing fields plus
local timestamp and route fingerprint; no password, username, source URI,
rotation link or checker token. Endpoint/auth edits and rotation invalidate it.
Older binaries ignore optional settings keys; rollback keeps existing DB/profile
schema and previous installed binaries. Deleting an in-use record is guarded
rather than silently detaching profiles. Existing proxy-sharing remains allowed.

Mutation/launch/check interactions use the existing route lease: profile launch
and checks take read leases, edits/rotation/deletion take a write lease; edits
check active profile references before writing. No forced route switch occurs.

## Tasks and acceptance

1. PX1 — review/design: complete journey map, reference evidence and risk review;
   preserve the earlier CP/BI acceptance and external waits.
2. PX2 — native correctness/recovery: encrypted draft roundtrip/restart/locked
   vault, safe latest observation, invalidation, mutation guards and regression
   cases. No plaintext draft persistence, no accidental provider operations.
3. PX3 — inventory: route overview, filters, scoped selection, retry/diagnose,
   timestamps/status, confirmed unused deletion/rotation and loading/error states.
4. PX4 — import/forms/profile/front: guided existing importer, secure resume,
   consistent check display, close protection, field validation and binding
   impact warnings. No stale check result may describe changed fields.
5. PX5 — delivery: Node/Rust focused tests and applicable full checks,
   TypeScript/Vite, final Windows installer and actual native controls. Preserve
   real data and encrypted draft, verify same data scope after restart, commit
   only task-owned code locally. No upstream push. Inherited host-rejected CDM
   cleanup stays pending and is not retried.

## Risks reviewed before edits

- Confirmation in WebView uses Fury's `useAsk`, never `window.confirm`.
- Draft auto-save must not overwrite a restored draft before load completes;
  writes serialize, failed vault access stays visible, clear waits for prior
  writes. Old import rows are not re-imported after successful save.
- Retrying checks never calls rotation. Changing checker preserves parse result
  selection, but marks previous network results out of date.
- Latest observations can be stale after time/route/profile changes; expose age
  and invalidate on edits rather than advertising a historical IP as current.
- No real provider credentials are needed for markup/QA; native tests use the
  existing isolated fixture homes and saved data fingerprints.

## 使用说明（本机代理工作流）

- **代理列表**：顶端显示实际前置链路，并提供设置入口。按名称、网关、
  出口 IP、地区搜索，结合协议、国家、状态、已绑定／未绑定筛选。
  “全选”只选择当前可见行；改变筛选会清空勾选，避免误操作隐藏行。
- **批量导入**：粘贴或打开 TXT / CSV 后自动离线解析，最多 100 个代理。
  显式协议优先，未写协议的行可自动识别；预览隐藏账号密码。
  调整查询渠道保留勾选并清除旧检测结果，支持重试失败／查询受限行。
  检测和导入分开：导入只保存选中配置，检测不保存、换 IP 或替换链路。
- **CSV 环境绑定**：代理列可填写已保存代理的唯一名称，或完整代理行。
  按协议、网关和完整账号／密码复用准确重复，不按网关地址合并不同会话。
  同名对应多个代理时明确指出该行未创建，请改名或填写完整代理行；不会
  静默选取其中一个。导入不删除旧代理，也不回写历史环境的绑定。
- **草稿**：原文、协议、查询渠道、名称前缀和勾选由本机 vault 加密保存，
  不写 localStorage，也不发到团队服务器。普通关闭保留草稿，窗口关闭先
  刷新草稿；“丢弃草稿”需要确认。导入成功的行从草稿移除，失败／未选行保留。
- **检测**：“IP 已验证”“代理连通但查询受限”“链路失败”是不同结果；
  HTTP 429 不标成死代理。显示出口、国家／省市、时区、检测耗时和检测时间。
  保存的最近结果超过 15 分钟或前置配置改变，显示历史结果并提示重测。
  耗时是代理链路请求耗时，不是单独 ICMP ping；定位来源为选定渠道或本地库。
- **批量检测**：当前列表、选中行、失败／受限行各有明确入口。并发上限仍为
  3；停止后不再派发新行，已发出的请求完成后反馈实际完成数量。
- **修改与删除**：端口限制为 1–65535，修改网络字段会清除旧表单检测结果；
  放弃未保存修改需要确认。已绑定代理先重新分配环境再删，批量删除仅包含
  未绑定且有修改权限的选中代理；运行中环境阻止其代理被改动或换 IP。
- **环境绑定**：使用已保存代理 ID，显示已有使用情况、可只看未绑定项，
  共享代理给出出口共用提示；运行中环境先关闭再改绑定。保持原有共享能力，
  不擅自把历史共享记录改成独占。
- **前置设置**：检测前置仅验证第一跳，不代表动态出口已验证；离开带有
  未保存前置改动的设置页需要确认。保留现有 v2rayN 配置，不设置直连兜底。

## 验证记录

- `node tools/verify-proxy-batch.mjs`：PASS；并发／取消／异常收敛、URI 编码、
  异步粘贴、统一状态、可见选择、草稿串行和导入后剩余行回归。
- `cargo test -p fury-agent -p fury-desktop -- --test-threads=1`：
  agent 307 passed / 2 existing ignored；desktop 43 passed；0 failed。
- `cargo test -p fury-shared proxy_list -- --test-threads=1`：16 passed。
- 独立代理 IPC fixture：协议／重复／限流／无直连、草稿加密重启恢复、
  历史检测安全保存、前置变化失效、未保存字段检测不污染旧代理和绑定删除保护通过。
- 真实 Chromium fixture：运行中环境的编辑／换 IP／删除／重绑定保护通过，
  显式打开测试页后两跳加载通过。首次依赖冷启动默认 CDP tab 的检查未通过；
  改为使用 `page.navigate` 的明确用户动作后通过，不把启动页选择当成链路失败。
- Windows 原生导入、筛选、鼠标确认／键盘、最小窗口、原生关闭持久化，
  以及最终产品化界面的安装读回均已通过。
- 本轮测试目录 `%TEMP%/fury-front-proxy-836xzdwp` 仅余 2092-byte runtime.log，
  已退出；宿主拦截清理命令，未换工具重试。与既有两个清理等待分别保留。

- Native pointer QA exposed a real confirmation layering defect: equal-z-index
  sibling scrims covered `useAsk` inside the proxy modal. Fixed the shared ask
  scrim above its invoking modal, retained keyboard focus/Escape protection;
  verification clicks the visible button without force or accessibility bypass.
- Native UI automation setup now waits for encrypted restore before editing,
  scopes checker selection through native WebView DOM (inventory and dialog
  intentionally share the same label), and normalizes UIA CRLF on textarea reads.
  These harness differences do not imply application data loss.

## 产品化补充（用户 2026-11-27 明确要求）

- 产品入口围绕“添加／导入 → 检测 → 绑定 → 维护”，默认给出推荐检测方式；
  协议、城市库、并发、隧道和恢复机制不占主操作区域。
- 顶部用“浏览器访问路径”解释前置与出口的关系，具体地址折叠到“连接设置”；
  检测按是否勾选切换主操作，避免同时堆叠“全部／当前／选中”按钮。
- 状态先说明是否可用及该做什么；查询服务出错和代理连接失败分开，
  技术原因放详情。历史结果不冒充当前连接。
- 空列表提供导入入口；空筛选可清除；有绑定的勾选明确显示保留原因；
  完成、部分失败和草稿恢复均反馈用户实际保留／导入的内容。
- 实际鼠标确认、键盘焦点、最小窗口、原生关闭与恢复、安装后沿用真实数据，
  是产品验收；源代码、单元测试和健康检查不代替这些使用动作。
- 原生关闭测试发现 Tauri close listener 成功后执行 `destroy`（不是再次 `close`）；
  现在直接等待草稿刷新并仅开放相应窗口销毁权限，失败时保留窗口和重试提示。

- 导入完成后提供“前往环境绑定”，进入现有环境设置选择已保存代理；
  不自动替换用户环境的代理，也不自动换 IP。产品流回归会保存后重新打开
  环境验证绑定，再回到代理列表验证保护状态。

- 立即重开环境的原生用例曾在 `#p-proxy` 超时：保存回调先关闭对话框再
  刷新主列表，下一次编辑拿到旧对象。现改为等待刷新后关闭，并等待保存回调，
  不用固定延时掩盖；最终原生用例会再次走保存／立即重开／绑定读回。
- 新增删除保护时发现旧批量解绑发送空字符串 ID；最小 IPC 用例实测被误判为
  “代理已删除”。校验现与已有存储语义一致，将空 ID 归一为空绑定；仍拒绝
  已删除的非空 ID，并给出本地化恢复提示。保留空 ID 与 null 两种回归。
- 十个并发 IPC 客户端曾触发 Python CRT 的 EINVAL；原生客户端本来就对
  Windows ERROR_PIPE_BUSY 限时重试。测试客户端现保留原始 Win32 错误码，
  只在发送请求前重试 busy，最多五秒；请求写入后不重放任何操作。

## 最终交付证据（2026-11-27）

- 最终源码重新运行 agent/desktop 完整测试：307 passed / 2 existing ignored，
  43 passed，0 failed；未改动的共享解析器复用 16 passed 的同源证据。
- 最终构建的原生产品流程通过：导入交接 → 选择已保存代理 → 保存环境 →
  立即重新打开核对 → 回代理列表确认删除保护；确认按钮实际点击，Tab 与
  Escape、未保存设置丢弃、筛选空态、溢出与对比度通过；页面／控制台错误、
  失败请求均为 0。侧栏“代理”与表格排序同名，测试现明确在 navigation 内
  定位按钮，不修改产品语义或强制跳过点击保护。
- 原生应用关闭前写入未完成文本和前缀，窗口正常关闭、agent 重启后，从同一
  加密数据目录和 WebView profile 读回完全一致；最后显式丢弃并退出。
- `verify-front-proxy.py` 在实际已安装 Chromium 上通过两跳页面访问及运行中
  编辑／换 IP／删除／换绑保护，并断言错误携带可翻译的恢复提示代码。
  一次错误的 core 根目录参数导致启动失败；定位真实 `core.bundle/Fury/chrome.exe`
  后通过，没有创建第二份浏览器内核。
- NSIS 安装返回 0。实际安装程序打开代理页读到 21 条、正确前置路径和导入
  控件；普通关闭、重新启动后再次核对一致。当前运行的是 `%LOCALAPPDATA%/Fury`
  下的 desktop 与 agent，不是源码或测试目录的程序。
- 独立 SQLite 只读摘要及 IPC 读回：1 个环境、21 条代理、前置设置和草稿均
  与安装前一致。完整摘要为 `dist-win/proxy-ux-installed.json`；无真实凭据输出。
  agent SHA256 为 `ff4735f817c72e17828694bb4199591d8634218864c60d1bd1a289f54faa0074`；
  desktop 仅有既定 Tauri `UNK`／`NSS` 三字节安装渠道差异。
- 保留 `dist-win/rollback-proxy-experience/` 中旧程序及原备份；安装前的最新
  SQLite 一致性备份为该目录的 `before-install.db`。无数据库 schema 迁移。
- 本机功能已交付；团队服务器联调、原十条真实供应商测速及继承的宿主拦截
  清理等待仍按 STATE 保留，未把本地模拟吞吐当作商业代理速度或团队验证。


## PV5 — responsive import and automatic exit groups (2026-12-01)

User reported disabled API extraction controls, unresponsive clicks and a manual
paste stuck at parsing/saving. The old real Windows release issued **674 proxy
list reads in two idle seconds**. `useI18n` recreated `say` on every render;
`Proxies.load` depended on it, so each completed read triggered the next read.
Native IPC observation established the loop; directly reading the same agent's
preview took 14 ms, so parsing or supplier latency was not the cause of that loop.

- Stabilize translation/error/language callbacks until the language actually
  changes. Keep the one existing list, parser, vault and transport.
- Configuration reads never lock Close, source-mode selection or import settings.
  Read-only draft/source/preview waits expire after five seconds with retry;
  writes and supplier requests are never automatically replayed. Preserve stale
  response/unmount guards and explicit supplier-quota confirmation.
- Draft writes keep one active write and one coalesced latest snapshot, including
  clear. Pending older saves never resurrect a cleared draft or build a typing
  backlog. Importing does not require a network health check when the protocol
  is explicit.
- The saved inventory automatically groups by the last observed exit country,
  preserves the existing sort within each region, and shows unobserved or unknown
  regions separately. Account `region` parameters are not measured locations.
  Country filters and group checkboxes respect the filtered inventory; rechecks
  move rows into their observed group without rewriting proxy IDs or leases.
- User additionally confirmed protocol recognition must be automatic. API imports
  now default to `auto`, like paste/file; reopening an older draft resets its
  protocol fallback to `auto` without changing its text or any explicit URI
  scheme. A deliberately selected override has a clear consequence hint. The
  existing native shared parser/protocol resolver still owns recognition.
- A later user screenshot showed 6-second HTTP failures on a newly supplied
  gateway. One bounded unmodified check reproduced that; auto-check identified
  SOCKS5 and returned HTTP200 in3084ms. User approved automatic correction of
  unbound/non-running records only. Ten eligible records were independently
  detected, updated only in protocol, and checked again:10/10 succeeded, all SG,
  2500–4965ms final checks. IDs/account/password/session/other records preserved;
  no supplier fetch, rotation, direct fallback or running-environment change.
  Encrypted rollback DB and redacted result metadata stay in ignored dist-win.
- Verification: pure queue/filter/group/deadline/draft recovery and TypeScript/Vite
  pass. The initial fixed release passes 100-line native parsing612ms/import525ms,
  idle0listreads/2s, group selection/SG→US/regroup/restart, 5s stalled-source
  close/reopen, themes/minimum sizes and keyboard. Full native import covers
  profile assignment/readback/delete guards, draft persistence and layout:
  1280x800 table353px,900x560 table256px,66px rows;console/page/network errors0.
  Final auto-default/legacy-draft/delayed-preview/language-switch rerun passes:
  preview421ms/import596ms,0idlelistreads/2s; scheme-free API row independently
  read back as SOCKS5. The installed executable passes the same full journey:
  preview413ms/import581ms, no source/network/console errors. Normal user data
  scope also opens/parses the retained draft and API configuration with auto
  selected, usable Close and ordinary navigation; no supplier fetch or inventory
  mutation is submitted by that smoke check. The delayed-preview test exposed focus
  being left on its removed Retry button; retry now focuses the live input before
  replacing its content so Escape and keyboard navigation remain inside the modal. Evidence reuses `dist-win/proxy-responsiveness-*` and
  `proxy-regions-*.png`; screenshots contain task-owned local fixtures only.


### PV5 delivery identity

- Final Windows manager installed in the existing `%LOCALAPPDATA%/Fury` location:
  SHA256 `ce81af680a26ee0f3cd17dc762cf45a543f44ae79ecf1f6a59ce53f44571ee56`,
  equal to the built/bundled executable. Agent remains byte-identical
  `b467e0233362aff6f95b7de67a5014c93db03626105006627503f84421343e88`.
- Latest12 user-table hashes were identical across replacement; SQLite integrity
  was `ok`. The final manager closed normally, reopened at normal entry PID73716,
  and its real local import/API/grouping smoke passed. Runtime data may continue
  changing through normal operator actions; no historical table snapshot is
  restored over them. Deliberate protocol correction is separately recorded.
- NSIS package at `dist-win/fury-0.7.3-windows-x64-setup.exe`:
  SHA256 `3c8249126508cdb3b78ba70d3f5a9b61722af1ba43033f5df73ba4cf5cf32fad`.
  This session applied manager-only replacement, not the installer-wide kill
  hook. Original manager/package and encrypted pre-correction snapshot remain
  in the existing task-owned rollback directory. No OS proxy, Agent, browser
  environment, cloud device, automatic supplier fetch or upstream branch changed.
- Evidence: `proxy-responsiveness-{native,installed-native,normal-user,installed-
  identity,provider-correction,frontend-build,windows-build,windows-package}.*`,
  focused model output and region/source/import screenshots in ignored dist-win.
  The first unknown-route missing-core layout failure, network-tab-only theme
  selector failure, delayed transport test release race, retry-focus failure and
  Windows bundle-in-use failure are retained with causal corrections. Thresholds
  and business assertions were not weakened to pass those checks.

- Final installed full manual-import/profile-binding/draft/permission/visual suite
  also passes (`proxy-responsiveness-final-import.log`):900x560 table256px,66px
  rows, native close/restart and original guards; page/console/request errors0.
  Both source/native and installed/normal-user evidence establish loading and
  behavior separately from the Git source delivery. This completes PV5, not the
  original14-product-task external observations.


## PV6 — grouped saved-proxy choice in environment settings (2026-12-01)

User screenshots show the inventory grouped by exit country but the environment
editor still exposes a flat, repetitive gateway list. Replace that picker in
place; keep proxy IDs and the existing local/team/running/binding rules.

- A country/region filter with counts precedes the saved-proxy selector. Default
  All displays optgroups matching the inventory's measured-country contract;
  unknown stays separate even if the account requests a country. The same
  groupProxiesByExit/proxyExitCountry helpers define both surfaces.
- Localized region headings and redacted two-line choices expose session digest
  (or stable short record ID), gateway/protocol, last exit IP and assignment.
  Raw usernames, passwords and rotation URLs never enter these labels.
- Search matches group names, codes and option metadata. Region and unused-only
  filtering never change the chosen proxy ID: a current selection outside the
  filter is retained explicitly. A zero-match country remains visible with0.
  Switching local/team origin resets only the country filter before loading its
  existing data scope. No automatic proxy check, rotation or assignment.
- Extend the existing Select's optional descriptions/optgroup search and popup
  viewport positioning, rather than build another picker. Preserve ordinary
  selectors, keyboard Escape/Tab/arrows, portal scrolling and focus return.
- Acceptance verified: native region/unknown/search/selection retention and
  save/reopen/independent binding read, same-gateway distinction, both themes
  and actual900px layout. Final installed identity and normal user read/cancel
  preserve all12 user-table hashes; evidence reuses dist-win/proxy-picker-*.


PV6 native progress: country/unknown filters, localized group-name searching,
no-result recovery, same-gateway choice uniqueness, current selection outside
another region/unused-only filter, save/reopen and independent Agent binding
read all passed; desktop dark/light screenshots show the intended two-line
optgroups. Initial verifier failures were a React-render timing/overbroad option
locator, stale UIA geometry after resize, and a cached HWND before the second
resize; the verifier now waits the actual empty state/native bounds and refreshes
its process handle. No business assertion or layout threshold was relaxed.
The fixture now waits for its exact WebView profile owner to exit before cleanup.
One earlier failed-run root `fury-proxy-import-cntyjbx7` received a host rejection
for the native scoped Remove-Item request; it is retained, not retried via another
shell/tool. Owner host/operator releases that original cleanup operation.


PV6 focused native acceptance passed at actual1280x800 and900x560 WebView
sizes using the existing DPI-aware window helper. Both runs execute the same
profile-binding journey reused by the broad import verifier, not a second page
or mocked API: countries/unknown/search/empty/recovery, current selection outside
filter, unused-only preservation, save/reopen/independent IPC read, two themes,
Escape/focus and popup bounds all pass with zero page/console/network errors.
The broad verifier's first transient failures remain evidence; these focused
runs cover the affected acceptance without weakening its actual-size assertions.


### PV6 local delivery and identity

- Manager `%LOCALAPPDATA%/Fury/fury-desktop.exe` SHA256:
  `4317da7ec3764c25cc05934bd7179e8fe98304ef7d5576955e8e57da6d41ec01`,
  byte-identical to the final bundled build. Agent remains unchangedb467e023.
- Existing normal manager closed gracefully only after checking that no user
  profile/import/network editor was open; only the manager was replaced. All12
  user-table hashes and SQLite integrity stayed unchanged, including after the
  real normal-user editor/country-selector/read/cancel smoke. No binding save,
  proxy check, supplier fetch, lease change or environment stop was submitted in
  that normal-user verification. Normal entry reopened visibly at PID308236.
- Both source and actual installed executables passed the shared focused picker
  journey at1280x800 and900x560, dark/light, with zero page/console/network
  errors and independent persisted binding readback in isolated data. Source
  extraction regression, queue/group/identity models, syntax, tsc/Vite and build
  pass. The original broad harness's intermittent UIA/resize/draft failures are
  retained, not called a full-suite pass.
- NSIS at the existing `dist-win/fury-0.7.3-windows-x64-setup.exe` is
  `58d532149f5c15f3a36bfeda469e6b371ac94304b27275fd92b2a4066c818a61`.
  The old manager/package remain in `dist-win/rollback-proxy-picker`; the actual
  update used manager-only replacement, not the installer-wide kill hook.
  No Linux binary was built or installed for this Windows screenshot task.
- Commit/push uses the existing owned Fork `custom/main`; no upstream merge,
  PR, release or global product-completion claim. Host-rejected temporary-root
  cleanup remains explicitly pending with its original owner/release condition.


## PV7 — automatic import and truthful handshake failures (2026-12-03)

Two new screenshots reopen dependency-ready repair: ten scheme-free rows fail
identification and print the same English reason in a global paragraph; one
saved SOCKS5 session is labelled a protocol mismatch after a slow handshake.
Do not silently change saved protocols, guess a working exit or restore an old
user database. Keep encrypted drafts, selections, bindings, explicit schemes,
no-direct-fallback, provider quota and the current front route.

Acceptance: automatic import must identify an authentication-only HTTP gateway
through the configured front without requiring manual protocol selection or an
IP-checker GET. Timeout/early close must not assert a protocol mismatch; only
positive contradictory protocol bytes do. Independent health checks remain
separate from import. Local and team import use the same native resolver.
Show localized failed-import reasons on the affected rows, a compact count
summary, retained unsaved selection and a check/retry path; no repeated raw
English wall or stale failure after a user changes the input. Prove these with
real local TCP/front/Agent fixtures, native desktop flows and the installed
program, with user-table/config hashes and rollback. Actual provider failure
remains observed failure rather than a claimed repair of an external gateway.


### PV7 source and native evidence

- The RED local authentication-only HTTP fixture accepts a real credentialled
  check but originally rejects automatic import. The resolver now uses that
  row's actual credentials and the selected checker's CONNECT host/port through
  the same front route, without any checker GET, supplier extraction or direct
  fallback. Prefer SOCKS5, then HTTP/TLS only on ambiguous failure; one bounded
  15-second sweep per gateway, reused across the batch. Explicit URI protocols
  and successful preceding check results remain authoritative.
- Replaced silent/EOF WrongProtocol assumptions in the actual relay, import
  checker and diagnostic classifier. Timeouts and early close are separate
  observations. A received contradictory protocol response still produces the
  genuine mismatch verdict. Auto checks retain the first interruption instead
  of replacing it with the last TLS guess; saved protocols are never rewritten.
- The existing row renderer translates import codes using the same dictionary
  as checks. Each failed row has one localized reason, with only counts and a
  recovery sentence in the footer. Recheck failed rows includes import failures.
  Unsaved row selections/drafts survive close/reopen, partial saves remap line
  numbers, and edits clear stale error/restore-selection state. Pending rows
  distinguish queued from active; Stop drains active checks, clears queued
  markers and restores dialog keyboard focus for Escape.
- Agent full tests468 passed/0failed/2ignored; desktop57 passed/0failed. Original
  import IPC, source extraction IPC, queue/group models and front failure/429
  handling pass. Dedicated real native900x560 dark/light acceptance passes all
  listed repair states and independent persisted readback, page/console/network
  errors0. Verification remains on the actual Tauri WebView and loopback routes.
  Early verifier timing/duplicate-locator observations are retained, not a
  claimed application regression. Native acceptance additionally found/fixed
  the restored-selection omission and lost focus after Stop.
- The actual user's draft and one saved screenshot row were read-only checked
  via the existing front using an isolated candidate Agent: both time out.
  No evidence establishes a wrong SOCKS5 protocol or working provider exit.
  All12 user-table digests remain unchanged; no save, binding change, rotation,
  supplier API extraction or OS proxy edit was made. The actual gateway health
  remains separate from local product-repair acceptance.
- Evidence reuses dist-win/proxy-protocol-*; current final package/installed
  acceptance and ordinary reopen are recorded in STATE, not inferred from these
  source checks. UI lookup through AIGC Radar returned only an unrelated number
  field; existing Fury row/status/alert primitives were reused without a visual
  dependency or parallel dialog. Cleanup regressions23 pass with11 platform
  skips; task-owned superseded frontend intermediates are reclaimed after use,
  historical host-rejected assets/roots remain protected.


### PV7 installed delivery

Final Windows manager `0e45daee883ae5277f29a2cb76f4d945094afa95cb01eb37918f06edcfb828a9` and Agent `bc5692be29446e81a4efbb7d3e2a0023d5d51d7ac5d7574a3e0fda8f251cb379` are installed in the
existing local Fury directory, byte-identical to the final build. Agent also
matches the exact external sidecar. NSIS `dd41fbd6175a1f4bcd5786f81e5bee4f1138cdca8937ec2e9747fb2ab298faa5` reuses
`dist-win/fury-0.7.3-windows-x64-setup.exe`. The original manager7e1958e8,
Agentb467e023 and setup6add718f remain in rollback-proxy-protocol; no installer
kill hook was used. Close was graceful with zero running browser environments.

The final installed pair passed the complete protocol-failure900x560 native
journey (dark/light, compact localized failures, draft/selection/partial-save,
auth detection/import, queued/cancel/focus/Escape, independent persisted read,
page/console/network errors0) and the two-client real team authentication-only
source-import/retry/permission/account-switch flow. Normal user entry confirms
proxy/import controls enabled, new-profile form/cancel and visible ordinary
restart. All12 table/ciphertext/draft digests match the pre-update baseline,
SQLite integrity is ok and the system-proxy digest is unchanged:4 profiles,
46 proxies. No actual provider record was imported, rotated or rewritten. Old
historical observations keep their timestamps; rechecking uses the new honest
classification. The two actual sample probes remain timeout observations,
not established provider recovery. All new fixture roots/containers reclaimed;
required evidence, reusable caches, original rollback and historically rejected
cleanup stay protected. Final source delivery uses the owned Fork only.
