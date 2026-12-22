# EW — 环境工作台、Cookie 与站点数据管理方案

日期：2026-12-04。研究基线：main@0dd8b96。所属仓库：Fury，而非相邻 PiBrowse。
关联：[全局方案](PRODUCT_MATURITY.md) · [实时状态](STATE.md) · [决策记录](DECISIONS.md)。

**性质：本文件保留详细设计、任务定义与验收，不代替功能交付证明。** 首次 f1a38aa 仅交付规划；2026-12-04 用户明确“开始推进任务”，现已授权进入实现。实时执行进度只在 STATE.md；已获得的能力验证与原型证据见§19，尚未证明的真实业务能力继续保留原验收。本专题为用户新增范围，不改变原 PM01–PM14 的 14 项总数及 11 项已验收／3 项部分完成状态。

## 1. 需求、边界与关键语义

用户来源：本次连续提出的 Cookie 编辑／导入／导出、已访问网站、单站点 Cookie 与缓存清理、一键切换指纹环境、环境分组与排序，以及“以上需要详细方案和任务清单”。沿用产品化、中文、全开源、无订阅／Pro 锁、保留现有用户数据的约束。

| 需求 ID | 用户可见结果 | 明确边界 |
| --- | --- | --- |
| EW-R01 | 按站点查看、搜索、新建、编辑、删除 Cookie | Cookie 值默认遮罩；不是直接编辑加密数据库 |
| EW-R02 | 自动识别 Cookie 格式，预览后导入，按范围导出文件 | 不静默丢分区、域或有效期；导入不隐含清空 |
| EW-R03 | 看到环境实际保留的访问网站及最近访问 | 区分当前标签与浏览器历史；不把启动网址当历史 |
| EW-R04 | 对指定站点清 Cookie、缓存及可选站点存储 | 清理范围可预览；共享域／第三方分区单独说明 |
| EW-R05 | 一键激活已运行环境，或启动并切到未运行环境 | 保留各环境指纹、代理、Cookie；默认不停止当前环境 |
| EW-R06 | 重新生成当前环境指纹作为独立操作 | 已有 reseed 原位完善；与切换环境、更换内核分开 |
| EW-R07 | 项目内按业务分组、批量移组、查看数量 | 分组不授予权限；跨项目移动不是普通移组 |
| EW-R08 | 组排序与组内环境排序独立、稳定、可持久化 | 手动顺序不被筛选、运行状态和异步刷新偷偷改写 |
| EW-R09 | 本地／团队／共享、敏感权限和并发均有闭环 | UI、Agent、Server、HTTP 同一规则，不只隐藏按钮 |
| EW-R10 | 在紧凑、明暗主题、键盘可用的界面完成操作 | 支持取消、部分成功、恢复、性能和真实错误反馈 |

### 已确定与拟议默认

- 已确定：最初仅规划，现已按用户“开始推进任务”进入实施；保留正常环境、代理链、已有项目权限、个人视图和原始历史。
- 用户已明确回复“两者都要”：快速切换已有环境，以及明确确认后重新生成指纹。两项都进入必做范围；前者是保留登录态的高频动作，后者是独立身份变更。
- “两者都要”的回复先确认产品范围，后续“开始推进任务”授权实施；现有 reseed 原位完善，EW21 不再等待语义确认。
- 本专题不扩展为账号密码库、会话买卖、跨用户 Cookie 自动同步、手机完整桌面功能或新内核维护项目。
- 自动识别格式、站点归类、状态刷新可以自动；导出敏感数据、清理、关闭页签、变更指纹仍是用户明确动作，不做隐式后台操作。

## 2. 代码现状与原位复用

以下为源码检查事实，不等于新增能力已通过运行验收。

| 领域 | 已有基础 | 本次补齐与替换位置 |
| --- | --- | --- |
| Cookie 界面 | [Cookies.tsx](../../desktop/src/components/Cookies.tsx) 以文本框导入／导出为主 | 原位升级为管理面板；保留必要的高级文本输入，不另建第二套 Cookie 管理器 |
| Cookie 执行 | [cookies.rs](../../agent/src/cookies.rs) 经 CDP 读写；已有格式归一化和加法导入 | 补精确键、分页投影、编辑／删除、批次预览和真实逐条结果 |
| Firefox | [bidi.rs](../../agent/src/bidi.rs) 已有 Cookie 读写转换 | 验证分区及删除支持，不用删字段换“兼容成功” |
| 生命周期 | [ipc.rs](../../agent/src/ipc.rs) 现有 Cookie 操作复用 launch／stop | 统一操作锁和启动所有权，保留团队拉包／锁／推包及代理租约 |
| 缓存 | [usage.rs](../../agent/src/usage.rs) 支持关闭环境后的整体可再生缓存清理 | 保留“环境缓存”原语义；新增精准范围执行，不将其包装成单站点清理 |
| 历史 | 未发现完整的环境访问网站管理界面与适配服务 | 读取浏览器实际保留的历史，当前标签另列，不新建永久监控库 |
| 项目／分组 | 现有项目与 project_id 同时承担组织和团队 ACL | 项目内增加轻量业务组；沿用现有项目系统与跨项目确认 |
| 展示偏好 | [profileWorkspace.ts](../../desktop/src/profileWorkspace.ts)、[useProfileWorkspace.ts](../../desktop/src/useProfileWorkspace.ts) 有收藏、视图、列、排序和作用域隔离 | 扩展原偏好结构及迁移，不建立第二份环境库存 |
| 排序／大表 | [sort.ts](../../desktop/src/sort.ts)、[ProfileTable.tsx](../../desktop/src/components/ProfileTable.tsx) 有自然排序、空值末尾、稳定排序、虚拟列表 | 在同一排序与虚拟化链路中加入分组，保留按 ID 选择 |
| 快速入口 | [CommandPalette.tsx](../../desktop/src/components/CommandPalette.tsx) 已有 Ctrl／⌘K | 修正 [App.tsx](../../desktop/src/App.tsx) 中运行项主动作是停止的语义：主动作激活，停止单独显式操作 |
| 重新生成指纹 | [ProfileDialog.tsx](../../desktop/src/components/ProfileDialog.tsx) 及 profiles.reseed 已有确认和运行保护 | 独立风险操作，不在切换入口调用 |
| 权限 | [rbac.rs](../../shared-rs/src/rbac.rs) 有固定权限 bit，ExportCookies 也约束完整 CDP | 保留旧 bit 与完整 CDP 边界；新增窄权限、显式迁移及后端校验 |

## 3. 信息架构与视觉方案

不增加顶层“Cookie 工具”“历史工具”“分组工具”三套入口，统一放在环境上下文中。

~~~text
环境                         [搜索环境…] [保存视图]       [+ 创建环境]
项目／团队范围               分组：全部   状态：全部       排序：最近使用
  收藏视图                   已选 3 个 → 移组 / 更多
  项目 A
    全部环境 (42)            ▼ 运营组 A (12)             组内：名称 ↑
    运营组 A (12)            名称 / 代理出口 / 状态 / 最近使用 / 操作
    测试组 B (26)            环境 01   美国   运行中          [切换] […]
    未分组 (4)               环境 02   日本   未运行      [启动并切换] […]
                             ▼ 测试组 B (26)

选中环境详情：概览 | 网站与数据 | 指纹 | 自动化
网站与数据： [访问网站] [Cookie]
站点列表 → 站点详情：当前标签 / 历史 / Cookie / 存储与清理
~~~

- 主列表只放高频信息；Cookie 值、完整 URL、指纹参数进入详情。一次只呈现一个主要任务，不叠多层模态框。
- 分组树沿用侧栏项目上下文；选定组后主区为该组列表，“全部环境”可折叠分组；不复制同一环境到收藏组和业务组。
- 详情优先用侧抽屉；900×560 时用同一组件的全宽面板，返回时恢复原搜索、滚动、选择。导入预览和不可撤销确认才用专用对话框。
- 沿用现有橙色强调、图标和样式变量；明暗主题一致。行高约 44–52px，正文 13–14px，帮助文本至少 12px，操作列固定且图标有文字提示。
- 点击后 150ms 内给出反馈；超过 300ms 有真实加载／排队状态。取消反馈立即出现，完成以执行器真实回执为准；不显示猜测的百分比。
- 对比度正文至少 4.5:1，控件边界至少 3:1；焦点可见、Tab 顺序完整，Esc 关闭非执行态面板，减少动态效果设置有效。
- 危险操作使用文字区分“删除这 2 条 Cookie”“清理此站点数据”“清理整个环境缓存”，不都叫“清理”。
- 无权限、内核不支持、环境被占用、读取失败各有原因和恢复入口，避免整页灰色且无说明。

### 必须设计的四态

| 面板 | 空态 | 加载态 | 正常态 | 错误／部分成功 |
| --- | --- | --- | --- | --- |
| Cookie | 无 Cookie／尚未读取分开 | 保留站点选择、显示读取范围 | 表格、筛选、选中数、遮罩 | 标出失败项、旧数据时间、重读／仅重试失败 |
| 网站 | 无保留历史≠从未访问 | 分页与聚合进度 | 站点汇总、当前打开标识 | 历史库忙、权限缺失、来源不完整 |
| 清理 | 尚未选择数据类型 | 计划生成／执行阶段分开 | 影响范围和能力说明 | 不支持／被重建／失败单列 |
| 分组／切换 | 未分组、无环境、无匹配分开 | 组保存中／环境启动中 | 当前激活项、稳定位置 | 冲突保留本地意图，启动失败留原环境 |
| 指纹重建 | 尚未生成变化预览 | 生成预览／验证恢复点／提交分开 | 变化字段、副本或替换选择、确认范围 | 版本冲突保留原配置；失败读回核对／恢复，不假称全部回滚 |

可打开的 [EW 交互原型](prototypes/environment-workspace.html) 已按此合同制作；它只有独立示例数据，标明演示、禁止外部连接，不是已安装的 Fury 业务界面。原型覆盖四态和主要操作，其浏览器检查见§19；生产 UI 仍按后续任务原位实现。

## 4. Cookie 管理闭环

### 4.1 列表与编辑

1. 进入“网站与数据 → Cookie”，展示环境、内核、运行状态、数据更新时间与读取范围。
2. 默认按站点聚合；表格列为名称、值（遮罩）、域、路径、到期／会话、Secure、HttpOnly、SameSite、分区标记。长值按需查看，不一次渲染全部内容。
3. 支持按站点／名称／域搜索、会话／持久筛选、单选／多选；排序不改变已选 ID，刷新后失效选择明确移除。
4. Cookie 的身份键是环境作用域 + name + domain + path + 完整 partition 标识；不能仅用名称，也不能丢失 hostOnly、祖先链或 userContext 语义。
5. 新增／编辑用结构化字段；高级字段渐进展开。校验 domain／path／expires／SameSite／Secure／前缀规则与目标内核能力；不自动把过期 Cookie 改成长效。
6. name／domain／path／partition 变化是“创建新键＋删除原键”，不是普通字段覆盖。协议缺少事务时逐步骤回执；失败恢复只作用于本操作且未被网页再次改写的原键，结果不明显示“需核对”。
7. 删除前展示准确条数、域与分区；共享父域 Cookie 可能影响多个子域必须单独提示。HttpOnly 仍可管理，但不让页面脚本接口承担特权读写。
8. 保存后从内核读回核对键与值摘要，UI 只显示允许披露的字段；网页随后改写要呈现新观测，不将其归因于未保存。

### 4.2 自动导入

- 支持：CDP／Puppeteer 数组、包含 cookies 数组的 JSON、现有 Cookie-Editor 常见字段、Netscape cookies.txt（含 #HttpOnly_）、Cookie 请求头或 a=1; b=2。
- 文件内容检测优先于扩展名；按结构识别，不让用户手动选择“这是哪家格式”。请求头缺域时必须选目标站点，不能猜成全局域 Cookie。
- 复用 cookies.rs 的归一化；新增格式在那里接入，前端不维护第二套解析规则。expiry／expirationDate、SameSite、会话语义、partitionKey 等有明确映射。
- 预览分“可导入／需补信息／不兼容／重复／无效”；完整秘密不进入错误文本。混合文本中多段记录逐项定位，不把两个条目拼接后误报为一个条目。
- 同身份键重复拟按最后一个有效输入生效，预览必须列出覆盖关系；与当前环境重复显示新增／更新，不默默清空其他记录。
- 默认全选有效项，用户显式点击“导入 N 条”；部分有效时按钮和结果说明具体成功／失败／未执行数。
- 内核的单域／全局 Cookie 容量与逐出策略单独验证，批量写入可能影响旧记录时提前提示；不能只统计新写入成功而忽略旧记录被逐出。
- 以预览版本和内核能力版本提交，输入更改使旧预览失效。任务取消只阻止未派发项，已导入项保留，不能展示“全部撤销”。
- 初始产品限额拟为 10 MiB、10,000 条，分批校验／渲染；超限就地解释并允许拆分，不让主线程长时间卡死。最终限额按 EW23 实测调整并记录。

### 4.3 导出与敏感数据

- 范围为选中 Cookie、当前站点或整个环境；确认页展示准确范围及是否包含其他站点的共享 Cookie。
- JSON 为默认保真格式；Netscape／请求头仅在其字段可表达时提供，发现分区等字段会丢失则要求改用 JSON，不静默降级。
- 正常路径是系统文件保存对话框；高级复制仍可用，但不自动写剪贴板。导出前明确文件含登录凭据风险，不将 Cookie 值或文件正文加入日志、审计和遥测。
- 提供加密文件时复用现有经验证的备份加密封装和口令流程，不自造密码算法；加密适配未完成前只标明现有导出格式的真实性质。
- 会话 Cookie 的关闭／重启持久性按两核真实验证；不把旧注释当统一保证，也不为“持久化”静默修改到期时间。

## 5. 访问网站与当前打开网页

- “当前打开”来自实际标签页；“访问网站”来自浏览器保留的访问历史。两者分别标记，显示数据来源、读取时间和时间范围。
- 站点汇总默认展示规范化主机、协议／端口明细、最近访问、可确认的访问次数、当前打开数。IP、localhost、IDN 和非 HTTP(S) 项有独立规则，不能用字符串截断当可注册域。
- 进入站点可按时间查看保留的页面记录；默认隐藏 URL 查询、片段和可能的凭据。完整 URL 仅有权限且显式展开时显示，不被搜索日志记录。
- 初始默认看最近 30 天，可切换 7／90 天／全部保留记录；范围影响计数并明确标记。“全部”要处理完整游标分页，不能拿 history.search 默认 24 小时／100 条当全部。
- 拟用单一历史读取服务及 Chromium History／Firefox places.sqlite 适配器，读取一致性只读快照，正确处理 WAL、版本和活跃锁；验证失败时提示关闭后读取，不强行写库或损坏活动库。
- 快照优先内存；确需临时文件时采用用户作用域访问控制、最小字段和操作结束回收。不会留下另一份永久 URL 监控档案。
- 浏览器清除历史后下次读取如实反映；匿名浏览、未记录、已删或同步不完整不能推断为“从未访问”。站点数据可存在于无历史记录的站点。
- 访问记录说明浏览器记录了导航，不保证页面成功加载、网络正常或账号已登录；不能把“最近访问”改名为“最近成功使用”。
- UI 分页和取消；不每次进入主列表都遍历全部 Cookie／历史，也不通过访问目标网站补历史。
- 历史删除是额外选择，默认清 Cookie／缓存不删历史。若实现“删除该站点历史”，需独立确认和逐 URL 范围验证。

## 6. 单站点数据清理：精确范围而非大按钮

### 6.1 产品范围

| 类型 | 默认勾选 | 范围和用户解释 |
| --- | --- | --- |
| Cookie | 是 | 显式 host／domain／path／partition 集合；登录状态可能丢失 |
| HTTP 网络缓存 | 能力已验证后是 | 指定 origin 集合；不是整个环境的 Network.clearBrowserCache |
| CacheStorage | 是 | 指定 origin／storage key，可能含离线网页资源 |
| LocalStorage／IndexedDB | 否 | 站点应用数据、草稿可能丢失；清 Cookie 不自动清它们 |
| Service Worker 注册 | 否 | 可能影响离线与推送；与 CacheStorage 分开 |
| 访问历史 | 否 | 从浏览器历史单独删除，不影响其他历史 |
| 整个环境缓存 | 不在此处勾选 | 原独立入口，明确全环境，沿用原关闭环境要求 |

选择一个域并不等于一个 origin。计划必须列出协议、端口、子域和存储分区；“包含子域”“包含共享父域 Cookie”“包含嵌入的第三方分区”均显式选择，不按供应商域名或公共后缀误扩展。

### 6.2 清理旅程

1. 从站点行点“清理数据”，显示“将影响哪些站点／哪些登录态”、数据种类、能力状态、是否有活动标签。
2. 先生成只读清理计划：plan_id、环境和内核版本、精确目标集合、共享项、可完成项／不支持项及确认摘要。
3. 有目标站点标签时让用户选择先关闭目标标签后清理，或保留标签并接受数据可能立即重建；默认不关闭任何页面。其他站点标签始终保持原样。
4. 执行前再校验权限、运行所有权、内核、目标和计划有效期；配置变化、网页改写或共享项集合变化需重算，不扩大旧确认范围。
5. 每类型独立回执：已清理／部分完成／不支持／已取消／需核对；没有字节数的接口不编造“释放了多少 MB”。
6. 删除后再次读取 Cookie／存储，缓存由可复现命中探针验证。活跃页面再次写入标为“检测到新数据”，不伪装全空。
7. 不可恢复删除不提供假“撤销”。可逆的 Cookie 编辑与不可逆清理分开；操作前的可选加密导出只有用户明确要求才创建。
8. 不支持的单站点项目保持未完成并说明，不自动升级为全环境清理、不换直连、不改代理和指纹。

### 6.3 双内核能力与验证责任

| 能力 | Chromium 已有／可用基础 | Camoufox／Firefox 基础 | 实施验收状态 |
| --- | --- | --- | --- |
| Cookie 读取／写入 | 现有 CDP Storage 路径 | 现有 BiDi 转换 | 本项目已有基础；新增精确管理待验证 |
| 精确 Cookie 删除 | Network.deleteCookies 有域／路径／分区参数 | BiDi storage.deleteCookies 有 partition 模型 | EW01／EW05 校验实际内核字段与隔离 |
| Origin／storage-key 存储清理 | CDP Storage 按类型清理 | 需逐类型核实实际接口或受控实现 | 每类型独立能力，未知不标支持 |
| 单 origin HTTP 缓存 | CDP clearBrowserCache 无 origin；Chrome browsingData 为待验证候选 | 文档中的 hostnames 不代表按站点 HTTP 缓存能力 | EW12／EW13 的真实 PoC 是硬依赖 |
| 历史读取 | History SQLite 一致快照候选 | places.sqlite 一致快照候选 | EW09 验证旧记录、完整分页、锁与保留规则 |
| 扩展助手 | 已有加载扩展基础，尚非本专题能力证明 | 当前 gecko.rs 明确限制 spec.extensions 为空 | 不承诺同一个助手直接覆盖双核 |

Chromium 候选应是固定 ID、源码随仓库、最小权限且只处理 Agent 白名单命令的受控内置组件，不接收任意网页消息；manifest、权限、完整性和包内安装均需验收。仅在原生协议确实缺能力时采用，不增加常驻外部服务。

Chrome browsingData 清 Cookie 可能扩大到整个可注册域，故 Cookie 仍用精确删除路径，不能因清缓存方便而共用大范围 Cookie 删除。Firefox 若需要内核接口或上游补丁，需记录版本、维护和退出成本；EW13 在同等范围隔离通过前保持未完成。若决定缩小某内核的 HTTP 缓存承诺，需用户批准范围变更，不能自行改验收为“显示不支持即完成”。

## 7. 一键切换环境与重新生成指纹

### 7.1 高频动作：切到已有环境

- 已运行环境主按钮“切换”；未运行显示“启动并切换”；启动中显示真实状态，重复点击复用同一次请求，不启动第二个进程。
- 点击行不隐式停环境；Ctrl／⌘K 搜索结果的主动作同样是激活／启动。停止进入独立按钮或更多菜单，破坏性动作没有模糊的开关语义。
- 激活已运行环境不修改 fingerprint seed、Cookie、代理出口、内核 pin、启动网址或当前工作页，不默认关闭上一个环境，也不申请新租约；未运行目标启动时按原规则申请它自己的租约。
- 未运行环境按原代理和权限正常启动；池耗尽、系统前置异常、内核缺失、团队被锁分别提示。失败后原环境保持原状，保留搜索与选中项。
- 激活目标由受控 profile→process→window 映射确定。Page.bringToFront 只证明页签前置，不等于 OS 窗口获得焦点。
- Windows 验证实际前台 HWND；Linux 分 X11／Wayland 及桌面激活限制。焦点策略不允许抢焦点时显示“环境已运行，窗口待激活”，不把进程成功当窗口切换成功。
- 环境多窗口时拟记最近实际激活窗口；该窗口关闭后选现存窗口，全部不存在则返回可解释状态，不激活另一个环境。
- 切换器显示最近使用、收藏、项目／组、运行态和代理出口。最近使用只记环境引用与时间，不记访问 URL；重命名／移组不打断引用。

### 7.2 低频风险动作：重新生成指纹

- 单独命名“重新生成指纹”，放环境详情高级操作；不叫“一键切换”，不复用启动按钮。
- 已有运行保护和两步确认保留；提示身份连续性、Cookie 与站点风控关联，不能暗示换 seed 一定消除站点关联。
- 拟先展示变化字段预览；优先“创建新身份副本”，默认不复制登录数据。若用户确需带入 Cookie，走§4受权导入／导出，不直接复制整个会话目录。替换当前身份需再次明确确认并采用既有备份／恢复能力。
- 操作要求 EditFingerprint，新建副本另需 CreateProfile；读取源 Cookie 和写入目标分别校验 ExportCookies／ManageSiteData。运行时引导正常停止而非强杀；团队锁和版本冲突阻止改写。
- 确认页必须选择“新建身份副本”或“替换当前指纹”。副本默认不带 Cookie／站点存储，可显式选择复制哪些基本配置；代理绑定按资源池租约规则重新申请，不复制活跃租约。
- 替换当前指纹前生成可验证的原配置恢复点，列出保留的 Cookie／站点数据与可能的身份关联；用户可选择保留或在独立清理计划中删除。默认不借换指纹清数据，任何数据删除都沿用§6的范围确认。
- 生成使用既有画像约束：同一内核／系统／设备画像保持一致，随机字段与稳定字段变化可预览；用户锁定的外部信息、代理、项目、分组和内核 pin 不被随机改写。全局唯一 seed 不等于不可关联或检测通过保证。
- 修改以 expected_version 提交，一次确认只应用一次；失败保留原配置，结果不明先读回核对。恢复只恢复本操作的配置，在后续已被改写时不自动覆盖；不声称能撤销站点端观察。
- 此新增体验属于已确认必做的 EW21。更换 Chromium／Firefox 或内核版本仍留在原内核管理流程，不混入此操作。

## 8. 环境分组模型

### 8.1 推荐模型：项目管权限，分组管业务

- 一个环境属于一个项目作用域内的零或一个业务组，标签继续多选；首期不做多级嵌套、同环境多组和自动改 ACL。
- 项目／团队已有权限边界原样保留；分组名、数量、成员查询先按当前权限求交集，不泄漏不可见环境和团队总量。
- 系统组“未分组”承接旧环境、被删除组的环境以及导入未识别组；固定在业务组末尾，不允许删除或改名。
- 删除组只解除组关联、保留环境／Cookie／代理／历史；确认显示可见且可操作的影响数量。存在无权移动成员时整组删除拒绝，不部分遗落。
- 新建环境默认当前明确选中的业务组；在“全部环境”则默认未分组。批量导入预览可统一选组，不凭站点历史推断业务身份。
- 组名拟限制为去首尾空白后 80 UTF-8 字节，同作用域规范化名称唯一；防控制字符、不可见混淆和 HTML 注入。颜色是可选辅助，必须保留名称。
- 同项目移组是元数据操作，可在环境运行时执行，不触发重启或改代理。跨项目移动沿用原权限、团队锁与同步确认，不开放为普通拖拽。
- 环境组与代理出口国家分组是两个概念；现有代理按实测出口归类继续保留，不重复实现。想“只看美国出口环境”用基于现有代理观测的智能筛选／保存视图，不能随出口变化偷偷移动业务组。
- 收藏与保存视图是个人偏好；团队业务组、成员和手动顺序是共享元数据。个人显示排序改变不重排同事的视图。

### 8.2 移组与批量

选中后显示“已选 N 个（含当前隐藏 M 个）”；可选择仅本页、全部匹配或显式集合，危险确认回显实际 ID 集合和环境名摘要。按 ID 操作，不用当前可见行号。

移组前预览来源／目标／不可操作条目；每项 expected_version。部分失败保留原组并给重试，成功结果可在版本未变化时撤销；撤销冲突不覆盖他人的后续操作。切换账号、组织或项目取消未提交草稿并重新求权限。

## 9. 分组与环境排序合同

### 9.1 排序层级

1. 作用域：本地／团队／共享与项目不混排，跨项目总览按项目分区。
2. 组顺序：支持自然名称 A→Z／Z→A、创建时间、手动；“未分组”固定末尾。
3. 组内环境顺序：支持手动、自然名称、最近使用、创建时间、代理出口、运行状态；同一排序状态可应用当前组或本视图所有组，范围必须可见。
4. 稳定 tie-breaker：业务排序键 → 持久手动 rank（存在时）→ 不变 origin/profile ID；空值升降序都在末尾。同名不会因刷新抖动。
5. 筛选作用于权限可见集合，然后计算组计数／排序，最后展平组头与环境行供同一个虚拟列表渲染；选择和展开状态按 ID。

### 9.2 默认与行为细节

- 首次迁移保留旧环境列表默认顺序和已保存排序；有组后默认组名自然升序，组内沿用当前视图排序。不会一升级就打乱用户现有工作台。
- 旧环境的稳定顺序初始化为可恢复的手动序列，同名项依此保序；不能拿无显式排序的数据库偶然返回次序作为迁移依据。
- 手动拖动组显式切换本视图“组排序＝手动”；拖动环境只切换目标组的组内排序为手动。切换回名称等排序不删除手动 rank。
- 活跃搜索／筛选、部分分页未加载、隐藏成员不可见或非手动模式时，重排拖拽禁用并说明；仍可用“移到分组”操作，不猜隐藏行的位置。
- 键盘可“上移／下移／置顶／置底”，与拖拽同一后端命令。组内置顶是手动顺序，不复制成收藏行。
- 新组／新环境在手动模式默认尾部；移组同样放目标组尾部。名称等模式则按排序自然落位；不因导入顺序覆盖排序偏好。
- 缺少可靠创建时间的旧环境显示未知并按空值规则排序，不把首次扫描或最近启动时间伪造成创建时间。
- 删除、运行态变化和异步代理检测不改 rank。按状态等动态字段排序时只在一次完整观测更新后稳定计算，交互／拖拽期间冻结可见位置并提示待刷新。
- 分页或惰性加载组计数注明“可见匹配／权限可见总数”；未加载不当成 0，折叠状态按用户和作用域保存。
- 手动共享 rank 变更影响其他正在使用手动模式的成员，提交前明确；个人名称／时间排序只是本人的视图偏好。

### 9.3 持久化与冲突

- 本地实体进现有 SQLite，团队实体进现有 Server/PostgreSQL；localStorage 只扩展 WorkspacePrefs，保存显示偏好，不成为分组真相源。
- rank 拟用稀疏整数、事务内有限区间重排；同 scope 的 rank 和 revision 由后端生成。请求用目标邻居 ID 与 expected_revision，不信任客户端直接写 rank。
- 同时拖动冲突返回 409 和最新 revision；UI 保留移动意图、读回最新序列再让用户重试，不自动用旧全量数组覆盖。
- 视图升级兼容现有 version 1；未知／损坏组引用回到“全部／未分组”且提示，禁止默默删除原收藏与视图。
- 旧客户端兼容要在 EW03 验证：未认识分组字段的编辑不能清掉新字段；能力缺失则新写操作禁用并提示升级，不能降级整包覆盖。

## 10. 数据、命令与 API 提案

以下是拟议契约，不是已存在的路由。实现前由 EW03／EW22 固定请求模型和能力版本。

| 数据／结果 | 核心字段与所有权 | 保留规则 |
| --- | --- | --- |
| EnvironmentGroup | id, scope, project_id, name, normalized_name, rank, revision, timestamps | Agent／Server 真相源；无 Cookie／URL |
| Profile 分组扩展 | group_id?, group_rank?, membership_revision | 只在同作用域引用；移项目显式处理 |
| WorkspacePrefs 扩展 | groupOrder, groupSortOverrides, collapsedGroups, selectedGroup, recentProfileRefs | 操作者＋来源＋组织作用域；延续已有收藏／视图 |
| SiteSummary／VisitPage | origin集合、site_key、最近访问、观测计数、cursor、completeness | 按需读取／短期内存；无永久影子历史库 |
| CookieDescriptor | 精确身份键、字段、能力、value 的受权投影 | 浏览器是源；不复制成明文 Cookie 数据库 |
| ImportPreview | preview_id, input_digest, version, counts, row_results | 有界短期草稿；敏感字段复用既有加密策略 |
| SiteCleanupPlan | plan_id, profile_ref, core/run/revision, exact_targets, types, impacts, expires | 不含 Cookie 值；过期或范围变化重算 |
| OperationResult | operation_id, per_item/type status, applied, failed, cancelled, unknown | 复用现有任务与审计，不复制另一个调度器 |

- 桌面沿用 React → api.ts → Tauri commands → Agent IPC；本地 HTTP 沿用既有 Token、Host／Origin、loopback、ETag、限流、幂等框架。共享命令走同一领域服务。
- 命令族拟为环境 focus；Cookie list／preview／apply／export／delete；site list／visits／cleanup.preview／cleanup.apply；group CRUD／membership／reorder。现有 Cookie import／export 原位扩展并更新全部调用点，不长期保留两套实现。
- HTTP 的拟议资源为 /v1/profiles/{id}/cookies、/sites、/focus、/site-cleanups 与 /v1/profile-groups；清理只用显式写方法，不让 GET 产生副作用。
- 读取支持 cursor／limit、范围、snapshot_revision；写入带 expected_version、idempotency_key；同键重试返回已知结果，不能重复清理或重复启动。
- 重复导出不进入后台自动任务；文件写出由明确授权的受信边界完成。请求与错误不回显完整 URL、Cookie、凭据或原始第三方响应。
- 错误码至少区分 permission_denied、profile_busy、core_unsupported、plan_stale、version_conflict、partial_applied、cancelled、outcome_unknown。前端用本地化原因＋恢复操作，不把异常栈给用户。
- 活动环境／团队锁、请求取消、进程崩溃归属接入现有生命周期与任务中心；不为本专题新建第二个 scheduler。

## 11. 权限、隐私、并发与恢复

### 权限提案

| 动作 | 拟要求 | 防越权细节 |
| --- | --- | --- |
| 组／环境基本列表 | 现有 View | 先 ACL 再计数／聚合；不可见 ID 不回显 |
| 激活／启动环境 | 现有 Launch＋可见范围 | 窄 focus 命令，不把原始 CDP 地址交给调用者 |
| 访问网站／Cookie 元数据 | 新 ReadSiteActivity＋View | 不凭 View 自动披露用户浏览行为 |
| Cookie 值查看／复制／导出 | 现有 ExportCookies＋View | 保留完整 CDP 的同等级敏感约束 |
| Cookie 导入／编辑／删除／站点清理 | 新 ManageSiteData＋View | 不因有导出权自动获得破坏性写权 |
| 分组定义／共享手动顺序 | 新 ManageGroups＋范围可见 | 分组无授权能力；移动环境另需 EditProfile |
| 重新生成指纹 | 现有 EditFingerprint；新副本另需 CreateProfile | 团队版本与停止状态二次核验；Cookie带入另校验源导出和目标写权限 |

新增权限名是提案，旧 bit 1–512 不重编号。旧成员的数值权限集和保存策略原样迁移，不用“all() 扩展了”暗中增权；同时审查角色默认值、角色上限、邀请模板、SSO 准入、Token scope、服务端映射。角色上限不是自动授予。团队旧 Token 不自动获得新 scope，本地本人保留正常可管理能力。

### 生命周期与失败恢复

- 默认不因查看详情就启动关闭的环境。需要内核参与时说明“临时启动读取／管理数据”，由用户确认后沿用正常 launch、代理校验、资源池和团队锁。
- 临时启动只停止本操作实际创建且仍拥有的会话；用户另行启动／接管或另一任务占用时不能停止。原来已运行的环境始终不由面板关闭。
- 同一环境的 Cookie 写入、站点清理、备份、reseeding、内核切换、关闭／推包互斥；轻量元数据移组无需强锁运行进程，但必须有自己的 CAS。
- 权限在开始、真正执行及团队提交前复核；撤权后不让正在排队的后续项继续写，必要的安全释放／正常同步由现有生命周期处理。
- 读操作可有限自动重试；有副作用操作在结果不明时只核对，不盲目重放。取消只取消尚未执行项。
- Cookie 编辑可在版本与值摘要未变化时补偿；站点清理和历史删除默认不可逆。崩溃后呈现已知／未执行／需核对，不造出“已完整恢复”。
- 审计记录操作者、环境、动作、类型、数量、范围摘要、结果、时间和 request_id；不记 Cookie 值、完整历史 URL、导入原文。受控历史审计也不反向变成可检索浏览档案。
- 日志、截图、崩溃报告和支持导出均验证敏感遮罩；生产前端不把环境数据塞入调试 console。

## 12. 迁移、回滚与交付边界

1. 本轮没有迁移。实施时沿用现有版本化本地与团队迁移机制，新增组表／可空关联／索引／revision；先备份并在隔离库验数据。
2. 原环境全部保留，在没有明确组映射时为未分组；原项目、标签、代理、收藏、视图、指纹 seed、内核 pin、Cookie 和历史不改。
3. 组命名重复、孤儿引用、跨项目引用、权限缩减及旧客户端写入均需迁移与约束测试。团队上线／远程库迁移保留独立授权，不借桌面安装自动部署。
4. 回滚优先回兼容的旧程序、保留扩展元数据；确需降库先独立备份和明确批准，不静默删除新组数据。站点清理不能靠程序回滚恢复。
5. 复用已有构建、更新、签名和备份路线，不创造第二条发布通道。仍未验收的发行签名和物理恢复继续属于原 PM14。
6. 实施后的桌面安装、环境关闭和真实数据变更按该次明确授权执行；这份计划本身不触发安装或接管用户运行会话。

## 13. 性能目标与验收方法

以下是待测目标，不是本轮实测结果。记录机器、内核、数据量、冷热状态和 p50／p95；发现目标不合理先用证据修订，不能删掉慢样本。

| 场景 | 数据集／方法 | 目标及失败条件 |
| --- | --- | --- |
| 分组列表 | 10k 环境、100组；搜索、折叠、组内排序、连续移组 | 点击反馈≤150ms；排序／筛选 p95≤300ms；主线程无>200ms长任务 |
| Cookie 导入 | 10k条／10MiB、含重复和无效项 | 本地预览 p95≤2s；解析分片／工作线程；取消反馈≤150ms |
| Cookie 列表 | 10k Cookie 的协议读取与前端渲染分别计时 | 首屏渲染 p95≤500ms；内核读取超过1s显示真实读取态 |
| 历史站点 | 100k访问记录，跨WAL、重复时间和IDN | 首批站点 p95≤1s；全量后台游标可取消，不阻塞主列表 |
| 已运行环境切换 | 多窗口、最小化、桌面激活限制 | 受支持平台前台窗口核验 p95≤500ms；不修改身份／停其他环境 |
| 启动并切换 | 冷／热、代理池耗尽／前置异常／团队锁 | 150ms反馈；总启动时长按原链路记录，不承诺忽略下载和网络的固定秒数 |
| 清理 | A／B／C独立站点＋共享父域＋第三方分区 | 每类型真实回执、可取消；B／C数据与命中行为不变；不伪造字节数 |
| 视觉／键盘 | 900×560、1280×800、150%／200%、双主题 | 无遮挡／焦点丢失／只有灰按钮；正文与控件对比度达标 |

## 14. 必须通过的真实测试矩阵

### T01 — Cookie 全生命周期
两核分别覆盖 JSON／Netscape／请求头、session／expires、HttpOnly／Secure／SameSite、__Host-／__Secure-、hostOnly、同名不同路径／分区、无效字段、重复、内核容量／旧记录逐出、关闭重启和真实读回。Netscape 等不可表达字段必须显式阻止有损导出。编辑失败／网页同时改写不得删除错误原键。

### T02 — 单站点隔离与缓存命中
使用本地 A／B／C 三个可控站点，预置不同 Cookie、HTTP 缓存、CacheStorage、LocalStorage、IndexedDB、SW 和历史；另加共享父域子站、不同协议／端口、CHIPS／userContext、嵌入第三方、IP／IDN／公共后缀边界。清 A 后验证 A 目标类型、B／C原值、登录态及服务端请求计数／缓存命中；浏览器进程存活不算隔离证据。

### T03 — 历史真实性
有安装前历史、超过100条、跨30／90天、并列时间、WAL活动写入、历史被用户清空、未记录模式与读取中取消。当前标签／启动网址不混入“曾访问”计数，查询／片段默认脱敏，全部记录分页不漏不重。

### T04 — 分组／排序稳定性
组名数字／中文／大小写、空排序值、同名环境、100组／10k环境、筛选后选中、虚拟列表、折叠、刷新／重启／切账号、导入、删除组及移组。双客户端同时拖动、修改／撤销／撤权、旧视图迁移和旧客户端写入均覆盖，不出现覆盖他人顺序或权限泄漏。

### T05 — 切换、指纹重建与身份连续性
两个环境各有不同指纹 seed、代理／租约、Cookie、网页和窗口；切换前后逐项一致，OS实际前台归属正确，原环境不停止。覆盖最小化、多窗口、目标退出、失焦策略、重复点击、启动失败、被锁与键盘入口；运行项不能误执行 stop。

另用独立测试环境验证重新生成：预览与最终变更一致、seed更新且画像约束有效；运行时禁止、权限／版本冲突、取消零写入、重复确认只提交一次、失败原配置可读；恢复点有效、恢复不覆盖后来变更。新副本默认没有原Cookie／存储／活跃租约；替换时所选保留／清理范围真实读回，项目／分组／代理／内核 pin 不被随机改写。

### T06 — 权限与中断
Owner／受限成员／撤权成员／旧Token，UI＋Agent＋Server＋HTTP逐层验证；只读成员不能清理，有 Launch 不等于有完整CDP或Cookie读取权。执行中断、崩溃、取消、网络断开、团队锁丢失后没有重复写、越权重试、错误关闭或未释放的自有临时会话。

### T07 — 原生交付与回滚
Windows与Linux真实管理器、实际Chromium与Camoufox内核验证，Linux明确X11／Wayland能力与剩余观察；源码、构建、安装进程身份分别核对。保留原数据基线、明暗／缩放／键盘证据、安装失败恢复与兼容回滚；模拟协议不替代实际Cookie、缓存和窗口切换。

## 15. 任务清单与依赖

以下是 26 项任务的稳定定义，**不是已完成列表**。用户已确认 EW20 快速切换与 EW21 重新生成指纹均需交付，并已授权实施。EW01 的资格研究和 EW02 的演示验收不等于后续生产功能已完成；EW13 的能力结果由实证决定，未验证部分不以“显示不支持”冲销。状态只在 STATE.md 更新，不在此另设进度副本。

| ID | 任务与产出／主要位置 | 前置依赖 | 完成验收 |
| --- | --- | --- | --- |
| EW01 | 双核能力资格验证：Cookie分区／删除、存储、缓存、历史、窗口；输出实际版本能力矩阵 | 无 | T01／T02关键最小用例；未知／不支持保留证据和维护成本，不改真实用户数据 |
| EW02 | 实际可点击原型：环境列表、分组、切换、指纹重建、Cookie、网站、清理四态；沿用现有样式 | 无 | §3四态、双主题、900×560、键盘可达；标明设计模拟，先审交互后编码 |
| EW03 | 固定数据／命令／权限合同、组与偏好迁移及回滚；shared-rs／store／server | EW01, EW02 | §9–12；旧bit／旧视图／旧Token不增权，隔离库升级回滚与旧客户端兼容 |
| EW04 | 统一环境数据操作生命周期／锁／所有权／取消；Agent既有IPC和任务 | EW01, EW03 | T06；团队拉包／锁／推包、代理池、运行环境和临时会话边界不回退 |
| EW05 | Cookie精确列表／编辑／删除与两核适配；原cookies.rs／bidi.rs | EW04 | T01精确键、字段保真、读回、冲突与非事务补偿 |
| EW06 | Cookie多格式自动识别、归一化、预览与分批提交；复用原解析路径 | EW05 | T01所有格式／重复／无效／取消；10k预览不阻塞，无第二套解析器 |
| EW07 | 范围化导出、文件保存与敏感字段保护；必要时复用备份封装 | EW05 | JSON保真；有损格式显式阻止；权限、剪贴板和日志不漏秘密 |
| EW08 | 原Cookies.tsx升级完整管理面板与导入导出旅程 | EW02, EW05, EW06, EW07 | T01正常／空／加载／部分失败、遮罩、选中范围、离开草稿与重开读回 |
| EW09 | 单一历史／当前标签读取服务与双核适配；一致快照、分页、聚合 | EW01, EW04 | T03；真实旧历史、WAL／锁、全部分页、脱敏、临时快照回收 |
| EW10 | 网站与数据页面：站点汇总、历史详情、当前标签分离、入口联动 | EW02, EW09 | T03；范围／来源／不完整明确，可跳Cookie和清理，不冒充完整历史 |
| EW11 | 精确清理计划／执行器：Cookie、分类型存储、可选历史 | EW04, EW05, EW09 | T02／T06；计划校验、精确目标、取消／部分成功，无全环境回退 |
| EW12 | Chromium单站点HTTP缓存实现资格与受控集成；必要时最小内置助手 | EW01, EW11 | A清缓存、B／C继续命中；扩展来源／权限／消息／打包验证，Cookie不走扩大域删除 |
| EW13 | Camoufox单站点HTTP缓存／缺失存储接口验证和实现路线 | EW01, EW11 | 同EW12隔离目标；需要内核工作则记录实际缺口，未通过仍未完成 |
| EW14 | 清理预览、活动页签处理、分类型结果与重新检测UI | EW02, EW11 | T02／T06；各核仅开放已由EW12／EW13验证的缓存项；不支持与未知不绿 |
| EW15 | 项目内业务组CRUD、成员关联、约束、团队权限与同步 | EW03 | T04／T06；删除组保留环境，跨项目保护、不可见计数不泄漏 |
| EW16 | 共享手动rank、邻居重排、CAS、稳定排序，扩展原sort.ts链路 | EW15 | T04；两客户端冲突、名称自然顺序、空值末尾、rank不被状态刷新重写 |
| EW17 | 侧栏分组、折叠、批量移组、拖拽及键盘重排；复用原列表 | EW02, EW15, EW16 | T04；筛选／隐藏／未加载时重排约束，10k虚拟化与选择按ID |
| EW18 | WorkspacePrefs／保存视图升级，分组排序、组内排序、MRU作用域 | EW16, EW17 | 原v1迁移／损坏恢复，账号／组织隔离，不丢收藏，不复制环境真相源 |
| EW19 | 受控focus命令与Windows／Linux窗口映射和激活 | EW04 | T05；核对OS前台窗口，失焦策略真实回执，窄权限不泄完整CDP |
| EW20 | 一键切换按钮／Ctrl或⌘K／最近使用；替换运行项stop主语义 | EW02, EW18, EW19 | T05；已运行切换、未运行启动、重复点击防重入、失败原环境不变 |
| EW21 | 既有reseed独立风险体验、变化预览／副本／恢复点及版本化提交 | EW02, EW04 | T05／T06；运行保护、EditFingerprint、一次确认一次提交、失败恢复、无隐式登录数据复制，与切换／换内核分开 |
| EW22 | 同一领域服务的HTTP／Tauri／IPC适配和契约文档 | EW03, EW05, EW06, EW07, EW09, EW11, EW15, EW16, EW19 | §10–11；Token／权限／ETag／幂等／限流／错误一致，无平行执行器 |
| EW23 | 聚焦回归、并发／权限／敏感信息与性能测试 | EW08, EW10, EW12, EW13, EW14, EW18, EW20, EW21, EW22 | T01–T06＋§13实测；可先测就绪部分，双核缓存与指纹重建均验收后才能完整关单 |
| EW24 | 双核Windows／Linux实际用户流、原生视觉／键盘／缩放验收 | EW23 | T07；真实Cookie／历史／缓存／窗口，记录平台未支持项，不能用mock关单 |
| EW25 | 原位替换收尾、死代码／重复类型／过时文档清理及帮助更新 | EW24 | 旧Cookie管理入口／重复解析路径归零；切换主动作不再stop，正常停止入口保留；无临时shim |
| EW26 | 经授权的打包、兼容回滚、本机交付和用户Fork同步 | EW24, EW25 | 源码／产物／运行身份、数据基线／回滚、remote SHA；未授权安装保持待交付 |

表中依赖是完整关单条件，不妨碍先验证已就绪部分。EW14／EW23 的普通存储清理可独立推进；HTTP 缓存分别依赖 EW12／EW13，单核等待不冻结另一核、分组或切换。EW23 明确依赖两项缓存验收，防止最终交付绕过未证实能力。完整“所有新增任务完成”仍要求原目标与两核范围均验收，或取得用户明确范围修订，不能借子任务完成关掉整体。

## 16. 分期、估算与执行顺序

人日为实施粗估，不是承诺日历；按已有代码复用、单名开发者顺序推进估算，不默认增派代理、购买服务或外部部署。双核HTTP缓存若需维护内核补丁，另计有证据的成本并重新评估，不能藏在估算内。

| 阶段 | 交付价值与任务 | 粗估人日 | 进入／退出条件 |
| --- | --- | --- | --- |
| A 合同与资格 | EW01–EW04 | 4–7 | 实施授权后开始；能力、权限、生命周期与原型明确 |
| B 日常数据管理 | EW05–EW10 | 7–11 | Cookie完整闭环＋真实访问网站；不依赖未证实缓存 |
| C 精准清理 | EW11–EW14 | 5–10＋潜在内核成本 | 类型化计划与隔离实测；双核HTTP缓存缺口不得淡化 |
| D 分组与排序 | EW15–EW18 | 5–8 | 可在B／C等待期间依赖就绪后推进，原偏好迁移通过 |
| E 切换与指纹重建 | EW19–EW21 | 3–5 | focus保真闭环；EW21预览／副本／替换／恢复验证，两入口分别验收 |
| F 集成与交付 | EW22–EW26 | 5–8 | 真实流、权限、性能、清理、回滚与授权交付齐全 |

已知范围合计约 29–49 人日，含产品原型和真实双核验证；不是将所有工作堆到最后一次安装。可先形成“Cookie管理＋访问网站”，再“分组排序＋快速切换”的可用里程碑；完整单站点HTTP缓存保留独立硬验收。

依赖就绪顺序：EW01／EW02 → EW03／EW04 → Cookie／历史与分组 → 快速切换与精准清理 → 接口一致性 → 原生完整验收 → 原位清理／交付。用户已授权开始执行，实际已验证项和未完验收只在 STATE.md 更新。

## 17. 需求追溯与范围完成判定

| 用户需求 | 实施任务 | 验收 |
| --- | --- | --- |
| EW-R01 Cookie编辑管理 | EW04, EW05, EW08 | T01, T06, T07 |
| EW-R02 自动导入／导出 | EW06, EW07, EW08 | T01, §13性能 |
| EW-R03 曾访问网站 | EW09, EW10 | T03, T06 |
| EW-R04 单站点Cookie／缓存 | EW01, EW11, EW12, EW13, EW14 | T02, T06, T07 |
| EW-R05 一键切换 | EW19, EW20 | T05, T07 |
| EW-R06 独立重新生成指纹 | EW21 | T05, T06；用户已确认必做 |
| EW-R07 环境分组 | EW03, EW15, EW17 | T04, T06 |
| EW-R08 排序 | EW16, EW17, EW18 | T04, §13性能 |
| EW-R09 权限／隐私／恢复 | EW03, EW04, EW22, EW23 | T01–T06 |
| EW-R10 产品化／视觉／交付 | EW02, EW08, EW10, EW14, EW17, EW20, EW24, EW25, EW26 | §3, §13, T07 |

本轮方案验收：需求有落点、现有实现有复用、能力未知有验证任务、依赖无环、文档链接有效、任务ID唯一、原14项状态不变。文档检查只证明这些结构条件；不证明原型、业务代码、真实窗口焦点、历史完整性或站点数据隔离已实现。

实施完成：任务逐项满足原始用户结果，源码测试＋真实内核＋原生用户流＋经授权交付证据齐全；计划写完、按钮出现、mock通过、显示“不支持”均不等于全部功能完成。

## 18. 参考资料与明确未解决项

源码证据见§2；以下官方资料用于约束候选路线，不把文档参数存在当成本项目运行证据。

- [Chromium CDP 协议原始定义](https://raw.githubusercontent.com/ChromeDevTools/devtools-protocol/master/json/browser_protocol.json)：Cookie、Storage与无origin参数的Network.clearBrowserCache。
- [Chrome browsingData](https://developer.chrome.com/docs/extensions/reference/api/browsingData)、[Chromium删除实现](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/extensions/api/browsing_data/browsing_data_api.cc)：按origin过滤候选和Cookie可注册域扩大范围。
- [Firefox RemovalOptions](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/API/browsingData/RemovalOptions)、[浏览器兼容数据](https://raw.githubusercontent.com/mdn/browser-compat-data/main/webextensions/api/browsingData.json)：跨浏览器正文与兼容表需一同核对，hostnames不等于站点HTTP缓存。
- [WebDriver BiDi](https://w3c.github.io/webdriver-bidi/)：Cookie partition语义；改变缓存行为不是清除已有缓存。
- [Chrome history](https://developer.chrome.com/docs/extensions/reference/api/history)、[Firefox history.search](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/API/history/search)：默认范围和结果上限不能冒充全部访问历史。

待决／等待：
1. 开发者：EW01／EW12／EW13证明实际两核的精准缓存、存储及扩展边界；这是待实施技术工作，不要求用户提供工程方案。
2. 开发者：EW19核对本机Windows及Linux目标桌面的实际窗口激活限制；失败要区分已运行与已激活。
3. 原全局外部观察仍由STATE.md所列负责人解除：真实供应商出口、实体Android手机、发行签名／实体恢复／WSLg交互及历史宿主拒绝清理。本专题不取消、不重复计数，也不把它们转成新增业务代码阻塞。

本专题产品范围的切换／指纹重建歧义已由用户回复解除，且已获实施授权；上述技术事实仍需按原验收验证，不再重复询问同一语义。

## 19. 资格验证与原型的证据边界（2026-12-04）

入口：[双核资格验证](../../tools/verify-environment-data.py)、[验证器回归](../../tools/test-environment-data.py)、[原型浏览器验收](../../tools/verify-environment-workspace.mjs)。执行只使用可控 loopback 站点和新建的临时浏览器目录；没有连接个人 Agent、读取真实 Cookie／历史、修改系统代理、下载内核或安装程序。

| 实际内核 | Cookie 隔离观察 | 存储／HTTP 缓存观察 | 历史／窗口观察与剩余验收 |
| --- | --- | --- | --- |
| Fury Chromium 158.0.8127.89，exe SHA 6494e2de | 精确 name/domain/path 删除保留另一同名路径与另一主机；CHIPS topLevelSite A删除后B保留 | origin清理LocalStorage／IndexedDB／CacheStorage不影响另一origin；两站HTTP缓存仍命中；全浏览器缓存清理后两站均重新请求 | 关闭后原生History读取两个访问origin；可发现windowId。活跃WAL完整分页、SW、完整第三方分区及OS真实焦点尚未证明 |
| Camoufox 159.0-beta.43，exe SHA 47527daa | 同样验证精确键与主机隔离；两个BiDi userContext隔离删除通过；不把此结果当作CHIPS已通过 | 实际BiDi不接受CDP Storage命令；setCacheBehavior可设为bypass，但不证明站点缓存已删除 | 关闭后places.sqlite有两个访问origin；可发现clientWindows。精确站点缓存、原生存储适配、活跃WAL和OS焦点仍需下游任务 |

验证中实际发现目标会话边界：Network.deleteCookies需要page session；本机内核Storage.clearDataForOrigin在browser级返回内部错误、page session执行成功。错误记录保留，后续执行器不能根据命令名称推断连接层级。

原型验证：7页面×4状态×2主题×3尺寸（900×560／1280×800／640×480）共168组合；另验150%／200%缩放、键盘与模态焦点、双主题正文对比度、示例存储重读、分组安全删除／筛选隐藏选择、Cookie三格式自动识别／编辑／范围导出、清理计划失效／他站保留、切换与独立指纹重建／恢复。页面／console错误0，外部请求0。截图保留于dist-win/environment-workspace-{environments,cookies,cleanup}-{dark,light}-900.png；这是原型证据，不是生产Cookie或真实OS焦点证据。

执行中修复的验证器生命周期问题：Python sqlite3连接的with语句只结束事务，不保证close，导致真实History文件被本进程持有。已用contextlib.closing原位修正；回归测试在保留连接对象且禁止GC时确认连接已关闭。最新真实双核运行正常回收当前浏览器／socket／服务和临时目录。早先失败根目录的宿主拒绝清理单独保留于STATE／DECISIONS，不换工具重试。

## 20. EW03 首批权限与命令合同

### 20.1 已落实的稳定权限边界

- 共享权限新增 read_site_activity=1024、manage_site_data=2048、manage_groups=4096；旧1–512不重编号。管理站点数据不授予Cookie值读取、完整CDP、环境移动或授权他人能力。
- 旧显式权限1023在Manager／Member上仍没有这三个新位；无grant的Member仍无权。原Owner／Admin的隐式全权政策保持，角色上限仍不等于对普通成员授予权限。本地本人权利从共享序列化枚举派生，删除桌面维护的第二套字符串清单。
- 旧API通配符权限固定到原有15个scope；devices及未来Cookie／sites／groups／focus scope都要求显式授权。新scope在相应端点交付前不加入创建凭据界面或校验白名单，避免死入口。
- 这批变更是源代码合同与回归保护，不是新管理命令已经可用。角色编辑界面、端点和数据库的新增能力按后续任务接入；不在当前生产界面显示尚未实现的选项。

### 20.2 后续实现必须遵循的请求边界

| 命令族 | 读／写与必要字段 | 版本、权限和恢复 |
| --- | --- | --- |
| 环境focus | profile_ref、expected_run_id；未运行时显式允许启动 | Launch＋View；成功区分running／activated；不返回原始CDP；重复启动按既有幂等处理 |
| Cookie list／export | filters、cursor、limit、snapshot_revision、projection | 元数据需ReadSiteActivity；value／export另需ExportCookies；浏览器是源，响应不写日志 |
| Cookie preview／apply | 输入版本、目标站点、完整Cookie身份键、显式覆盖集合 | ManageSiteData；预览失效或目标内核变化重算；旧import／export路径原位扩展 |
| sites／visits | 明确时间范围、游标、来源与completeness | ReadSiteActivity＋View；默认脱敏；不把当前标签或启动网址变成历史 |
| cleanup preview／apply | 内核与run身份、exact_targets、types、plan_id、idempotency_key | ManageSiteData；执行前复核计划／权限；没有全环境fallback或假撤销 |
| group CRUD／reorder | 项目scope、邻居ID、expected_revision | ManageGroups；成员移动另需EditProfile；409保留意图不覆写他人顺序 |

### 20.3 持久化设计及尚未完成的验收

组和环境关联采用独立元数据存储，而非让旧Profile表单回写group_id：组定义、项目级顺序revision、profile→group/rank关联分别有唯一键与作用域约束；这样旧客户端保存名称、标签和原配置不删除未知组信息。新字段不塞入fingerprint overrides或代理备注。

关联校验环境与组属于同一项目；本地无项目作用域单独处理，团队org／project从受权上下文取得，不信任前端传来的组织ID。删除组将关联转未分组且保留环境；跨项目移动仍是显式原业务动作。已有稳定顺序在迁移中保留，未知创建时间不伪造。

现有WorkspacePrefs外层version1保持旧客户端可读，在同一结构中增加独立版本的grouping显示字段；localStorage不存共享组库存。数据库、回滚／旧客户端写入、双客户端CAS、实际受限团队权限与偏好兼容的证据见§21，不以权限单测替代。组管理业务接口、完整UI和同步仍归EW15–EW18／EW22，基础迁移完成不等于这些功能已上线。

## 21. EW03 迁移与兼容实证（2026-12-05）

本地实现：[SQLite模式](../../agent/src/profile_groups/schema.sql)由[Store原有迁移入口](../../agent/src/store.rs)事务调用，[模式回归](../../agent/src/profile_groups/store.rs)使用隔离数据库。团队实现：[0024迁移](../../server/migrations/0024_profile_groups.sql)追加到既有链路，[真实PostgreSQL验证器](../../tools/verify-profile-group-schema.py)只创建本机Docker Desktop带任务标签、tmpfs存储、随机loopback端口的独立容器；退出时验证删除自有容器，无新持久volume。

- 三类侧表记录scope/revision、组定义和profile关联／rank；不把group字段加到旧Profile写入DTO，不重写原Cookie、指纹、代理或项目数据。
- SQLite验证事务回滚、重复启动迁移不重排、旧环境稳定初始化、同名组键唯一、跨scope拒绝、旧客户端常规编辑保组、跨项目移动清关联且返回不复活、删组保环境、删项目转本地未分组、回收站恢复保组，以及两连接CAS一胜一负。
- PostgreSQL使用真实非superuser的数据库所有者应用全部迁移。0024在单事务持锁期间暂免项目／环境的owner FORCE约束以完整初始化两个组织，提交前恢复FORCE；事务回滚后没有半套表或遗留宽松策略。提交后对源表和新表逐一核对ENABLE＋FORCE。
- 团队新表的RLS按组织及有效项目权限执行。旧1023权限不获得新组管理权；显式4101允许组管理＋环境移组；到期后不再看到项目组；跨组织／项目关联被拒。旧View＋CreateProfile129仍可创建未分组环境，旧EditProfile5仍可跨项目移动，旧DeleteProfile257仍可处理回收站并推进revision，不要求旧操作先购买或获授新能力。
- 两个真实独立PostgreSQL客户端同时使用同一expected revision，只有一个写入成功；旧版本请求不改动状态。后续API仍需统一错误与逐项结果，不能直接把SQL诊断交给用户。
- 偏好沿用原key／操作者scope，新增grouping只存稳定引用与排序／折叠／最近使用。旧v1收藏／视图／列／排序保留；保存视图携带分组显示偏好，旧视图缺失该字段时不擦当前偏好。分组偏好损坏只恢复该部分并提示，不自动丢收藏或原视图；运行状态和写盘数据使用同一次规范化结果。旧排序只在本地工作台键缺失时迁移，写入失败可重试，损坏原文保留至明确重置。跨端备份及控件验证见 [PM14 §28](PRODUCT_MATURITY.md)。降级旧程序可读原偏好，旧程序保存时可能舍弃新增显示偏好，但共享组、成员和rank在数据库中保持。

实际PostgreSQL服务器全套69测试通过，未跳过RLS验收；本地Agent及桌面完整回归与最新计数见STATE。前一次PG验证夹具误用不足8字节的seed，被原fp_seed约束拒绝，修正夹具后通过，原失败保留；SQLx0.9拒绝动态DROP标识符测试代码后，限定只来自隔离库的字母数字／下划线名称再使用AssertSqlSafe，没有放宽生产SQL边界。原型与已有真实双核结果未因本次迁移重复运行。

交付层级：源码、隔离模式迁移与兼容验收；没有安装新版或迁移用户本机／外部团队库。下一依赖就绪任务是EW04统一数据操作生命周期；分组CRUD／排序／界面仍按EW15–EW18接入，原PM外部观察不变。

## 22. EW04 生命周期、权限、取消与真实交接验收（2026-12-05）

原位扩展原来的Opening租约为ProfileOperation，只有一份registry；常规launch／stop持有至启动登记或正常关闭／推包完成，缓存trim、reseed、pack及原内核切换参与同一互斥。备份沿用原backup_lock和操作registry，Cookie交换不另造调度器或隐藏启动路径。

原IPC内联Cookie交换被替换为[同一生命周期下的工作函数](../../agent/src/ipc/cookies.rs)：工作函数拥有一次操作租约，并复用普通launch／stop；等候客户端离开只丢弃waiter，不中断必要清理。运行中的环境不归该交换关闭；临时启动的环境在解析endpoint失败、Cookie交换失败等路径也正常关闭／推包。清理／回传失败显示“可能已执行，请核对”，不再仅写日志却返回成功；协议等待有30秒边界，超过时显示结果待核对，不盲目重放。

desktop仅为Cookie命令覆盖普通launch＋交换＋stop的IPC上限，status等普通读取仍30秒。现有面板原位显示准备／启动／权限检查／交换／确认／收尾阶段；只有交换前开放取消，接受取消与不可逆派发共用同一原子边界，已派发写入等待真实结果。status／cancel同时匹配request_id与操作者摘要，不让陈旧请求或其他会话干预。主表3语言与12套完整locale补齐文案；取消不会显示虚假的全部撤销，会话Cookie仍按内核实际重启结果说明。

正常启停、Cookie、trim／reseed／pack、内核切换、解包／浏览器数据导入、上传、复制、移动、保存、回收站恢复／彻底删除及项目导入导出共用原租约／路由边界；批量租约去重且全取或全退，不等待另一个长启动才返回busy。轻量注释CAS仍保留。备份、idle与显式Agent退出均保护尚未登记running的工作；唯一reaper复核退出条件，不保留另一个延时强退入口。

团队环境先通过正常桌面启动取锁／拉包，Cookie交换不另造静默团队启动。Agent在执行前及返回敏感结果前，使用当前桌面会话向Server的data-access窄接口复核View／Launch／ExportCookies；导入另需ManageSiteData，并核对同一操作者仍持有未过期的运行锁。服务器不可达／旧版本／跳转／过大或身份不匹配的响应均不授予操作。临时本地启动与团队环境分开，CSV／原厂导入入口显式传local，避免登录团队后本地导入走错授权上下文。

每环境最近20个请求回执通过既有加密local_value保存，只有请求ID、操作者摘要与complete／cancelled／needs_review／running状态；无Cookie值、请求正文或会话Token。重复已处理请求不重放；重启遇running显示结果需核对。协议错误也不回显上游可能带Cookie值的message／data；体检仅用类型化ContextChanged重试新标签只读就绪检查，不重放实际探测或写入。

本次真实运行暴露并修复两种停止回归：Windows无调试启动返回时还没有主窗口，Gecko还会先显示MozillaDialogClass启动窗口。只发送一次WM_CLOSE会误走强杀；现在在原10秒边界内每秒向本会话窗口重试正常关闭。Headless Chromium通过Browser.close正常刷盘。若仍被强制结束，返回明确失败／保留本地待同步标记，绝不把未确认落盘的目录覆盖团队上一版本。最初失败及后续检查中发现的体检文本匹配回归均保留在命令记录，修复后再验收。

验证结果：Agent完整`481 passed; 0 failed; 2 ignored`；desktop59及真实PG69的匹配证据复用；`npm --prefix desktop run build`和ruff(F/E9)通过。`verify-cookie-lifecycle.py --agent … --core … --gecko-root …`实际Chromium158和Camoufox159分别通过临时导入／关闭／重开读回、运行环境保持、缺通道报错、交换前取消／拒绝旧请求重放、Agent退出保护，以及真实两跳池独占／取消和临时操作归还／运行操作保持同一租约。`verify-profile-metadata-team.py … --cookie-lifecycle --handoff`通过实际Server／PG／两台隔离Agent和原生桌面双向Cookie交接、撤读写权、会话撤销、强抢锁、密钥轮换和团队登录下显式local导入读回。无mock invoke或DOM改值冒充交接。

`verify-cookie-panel.mjs`验证真实React组件的权限／显式团队启动／阶段／取消／重试、2主题×2尺寸、可访问名称与键盘；page／console／network错误0，属于模拟transport的UI证据，不替代上述原生与双核证据。产物身份：Agent SHA256前缀e4135cfe、Desktop f0160516、Server932bb451；完整来源和摘要见dist-win/environment-data-access-identity.json，日志为environment-data-access-agent、environment-cookie-two-engines、environment-cookie-team-native、environment-cookie-panel。新夹具、浏览器、socket、服务／PG容器均已回收，原桌面偏好和所用内核摘要保持；没有安装新版、读取用户Cookie／历史、启停用户环境、改系统代理或迁移外部团队库。

EW04源码与隔离／原生生命周期验收完成；EW总26项＝4已验证、22待实施。完整Cookie精确CRUD／字段保真／多格式预览／范围导出／新管理界面仍为EW05–EW08，历史／站点清理、分组排序、切换和跨平台交付各自保留原任务验收，不因本节生命周期通过而提前关单。

## 23. EW05 字段保真与分区边界首批修复（2026-12-05）

在同一cookies.rs／bidi.rs适配器原位修复，不增加第二套解析器。BiDi写入前先构造整批原生命令并校验所有非默认userContext存在，后项不兼容时前项尚未发出；跨内核的partitionKey／不透明分区／native partition及不能保真的高级字段、分数秒到期时间不静默降级。expiry原本已有别名映射，最初新断言误将整数与JSON浮点类型差异当数值丢失，改用数值比较后保留覆盖；真正新增修复是session:true／expires:-1保持会话语义，而非编造持久化到期时间。

真实Camoufox159暴露字节往返缺陷：base64输入字节128／129／254／255会被内核返回为同值Latin-1字符；直接按BiDi string回写变为194／128／194／129／195／190／195／191。适配器现在把该原始字节序列保存在native base64值封装，ASCII仍是普通字符串；超出字节范围的未知表示不作有损替换。显式BiDi base64响应也保留类型，导入不把编码文本当Cookie正文。模拟协议覆盖两种返回形态，真实内核核对导入、导出、明确目标下再导入、再次导出的字节／expiry／HttpOnly／SameSite一致。

分区实测否定了原先“无partition即默认”的假设：不指定partition返回所有userContext和sourceOrigin；只指定default userContext仍聚合该上下文的多个sourceOrigin。默认读取现显式限定default userContext，不混其他上下文；响应标为complete:false，面板15语言明确不是完整环境导出。更重要的是，没有每条sourceOrigin证据的记录带partitionKeyOpaque:true，导入整批预检会阻止直接重放，不伪造未分区归属。明确指定userContext／sourceOrigin的原生写入已通过两个sourceOrigin同键不同值的独立读回；这不等于已完成全分区枚举或CHIPS祖先链映射。

真实验证器使用Agent SHA前缀8c566ff4，C158／Gecko159均验证不兼容尾项零写入；Gecko验证字节往返、未知来源记录直接重放被阻止、显式目标保真、丢失userContext在任何写入前阻止、不同上下文及两个sourceOrigin隔离。该命令同时继续覆盖EW04关闭／运行／取消／两跳池租约与回收。证据为dist-win/environment-cookie-fields-{identity.json,agent.log,build.log,runtime.log,team.log,frontend.log}和同一cookie-panel日志／截图。完整Agent485PASS／2既有ignored；组件浏览器检查、TypeScript／Vite生产构建和Python F/E9通过。前端现有大bundle警告保留，未改阈值掩盖。

EW05仍部分完成：精确键列表／新建／编辑／删除、读回冲突／非事务补偿、完整partition provenance及其正式管理UI尚未验收；未知来源不可直接重放是保护边界，不是把缺口标完成。下一可执行验收仍是EW05精确管理和完整分区资格，再接EW06–EW08。EW总26项为4已验证／1部分／21待实施，原PM外部验收不变；源码与隔离产物已交付，不代表安装版已加载。

## 24. EW05 Chromium精确管理、原生界面与团队权限实证（2026-12-05）

在既有Cookie领域服务中增加精确管理请求，不另建Cookie数据库或调度器。环境作用域HMAC身份／版本、完整CHIPS祖先位、host-only域与路径参与定位；默认元数据投影不带value，显式查看值另需ExportCookies。创建／编辑／改键／批量删除均预检旧版本，写后从真实内核读回；改键失败的补偿仅删除未被网页再次改写的新键，部分结果显示需核对，拒绝盲目重放。

原Cookies.tsx已原位替换为管理表格，支持搜索、域与会话筛选、遮罩／按需查看、结构化编辑、选中删除、分页、关闭草稿确认与冲突保留草稿。原导入导出入口仍复用现有服务；多格式预览／文件范围化导出和完整面板验收仍属EW06–EW08，不因基础管理表格通过提前关单。

- Agent全量：493 passed、0 failed、2既有ignored；精确管理8个测试覆盖旧版本零写入、重放、同键冲突、混合批次预检、逐出／读回异常、权限变化及非事务补偿。桌面59 passed；真实PostgreSQL下Server69 passed。
- `python tools/verify-cookie-lifecycle.py --agent target/debug/fury-agent.exe --core <现有158> --gecko-root <现有Camoufox159>`：真实Chromium创建、编辑、改键、删除、读回、分页游标失效与同名其他路径／域／CHIPS分区保留；既有双核生命周期、取消和两跳池租约回归。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --core <现有158> --desktop target/debug/fury-desktop.exe --cookie-lifecycle --handoff`：真实两Agent／两原生客户端、元数据权限不泄值、显式写权保存读回、撤权和强制失锁、双向加密交接、原生正常管理控件读改删、签入团队时本地来源隔离。
- `node tools/verify-cookie-panel.mjs`：真实React组件的遮罩、查看／编辑／冲突／删除、草稿保护、权限变化、两主题／两宽度和键盘；console／page／network错误0。TypeScript／Vite构建通过，现有大bundle警告保留。

原生验收构建明确使用`cargo build --locked -p fury-desktop --features tauri/custom-protocol`。一次普通多包debug构建覆盖了产物槽并走devUrl，隔离客户端signup检查因此失败；未把它算作业务通过。恢复custom-protocol后重新验证，失败证据保留在environment-cookie-manage-native-devurl-failed.log。

构建身份、命令结果、最小截图保留在dist-win/environment-cookie-manage-*及environment-cookie-panel-*，源码与实际产物分层记录；没有安装新版、操作真实环境或迁移用户库。

Firefox精确管理仍未通过：当前BiDi响应没有逐条sourceOrigin，故保留只读行，不把默认userContext聚合当完整身份。隔离159内核确认webExtension.install可接受自有临时包，但getTree／getRealms未暴露其页面；固定UUID后browsingContext.navigate明确返回unsupported operation（moz-extension导航被禁止）。三次不同假设的夹具均正常退出／回收；这些事实不等于扩展路线已交付，也不说明内核永远缺少能力。后续需要实际可验证的全分区适配方案，EW05继续部分完成。EW15仅依赖已完成EW03，先推进组CRUD／成员关联／团队权限与同步，不让该分区缺口冻结独立工作。

## 25. EW15 业务分组领域服务、权限与同步（2026-12-05）

沿EW03既有表与触发器落地组创建／改名／删除、批量成员分配和一致快照，不给Profile DTO另加可被旧客户端覆盖的组字段。组名按UTF-8字节限额、空白归一化与大小写键去重；每项目最多200组；分配最多1000个显式环境。组删除只解除成员关系，保留全部环境与浏览器身份。组和新成员的手动初始rank在服务端生成，不接受客户端直接指定；正式邻居重排与稳定显示排序仍归EW16。

同一`fury_shared::profile_groups`请求模型供Agent SQLite与Server PostgreSQL使用：
- `profileGroups.list`／`profileGroups.edit`（Agent IPC）以及`profile_groups`（Tauri）严格按local／team／project来源路由；shared来源不借用当前登录团队。浏览器开发传输沿原api.ts接入。
- 团队`GET /v1/projects/{project_id}/groups`读快照，`POST`接收`expected_revision`与create／rename／delete／assign变更；不把GET变成写操作。SQLite先取得写预留；PostgreSQL锁定scope，单语句读取revision／组／计数／成员，成功后事务提交。旧版本冲突、跨项目或混合不可写批次不部分提交。
- 读取先View；组定义写入再ManageGroups；成员分配逐环境另查EditProfile，提交前复核权限。组权限不会赋予启动／Cookie／指纹／授权他人的能力。计数只含当前可见、未删除的环境。

非超级用户数据库实际API验收揭示原0024成员写策略遗漏“项目ManageGroups＋直接环境EditProfile”的组合：API允许而RLS拒绝。新增0025只修正成员写权限条件，仍要求项目View＋ManageGroups及本组织资格；旧数字grant、组可见性及窄CreateProfile兼容不扩权。真实迁移事务回滚恢复原策略；应用后保留FORCE RLS。验证器改用NOSUPERUSER／NOBYPASSRLS实际服务所有者，不再以postgres连接掩盖策略缺口。

团队原有权限界面现在显式列出已实现的ReadSiteActivity与ManageGroups，15语言标签齐全；新权限默认未选中，不修改现有授权。正常控件的授权／撤权读回另见原生验证日志。侧栏分组、拖拽、视图偏好和完整用户旅程仍按EW17／EW18／EW24验收，本节不冒充这些UI已交付。

已运行证据：共享合同146PASS；Agent496PASS／2既有ignored；桌面59PASS；真实非超级用户PG迁移／回滚／旧客户端／CAS及Server69PASS。分组领域7个SQLite测试含两个独立连接一次胜出、持久重开、同组不改rank、混合失败回滚、跨项目、垃圾箱计数与删除保留环境。真实API覆盖组CRUD、两客户端冲突、直接环境权、撤权、移动项目不复活旧组、无权者及外组织无泄漏；原Cookie／任务等回归保持。TypeScript／Vite构建与Python F/E9通过，原bundle大小警告未掩盖。最终`verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/release/fury-agent.exe --core <既有158> --desktop target/debug/fury-desktop.exe --cookie-lifecycle --handoff`退出0：真实Tauri本地CRUD／删除保留环境、团队写入由独立HTTP读回、普通权限复选框键盘授权／指针撤权及UI读回、新权限默认关闭、原双客户端加密交接均PASS；截图environment-groups-native-permissions.png已目检。

本轮发现构建身份陷阱：Tauri构建会将binaries中的侧车复制到target/debug/fury-agent.exe；旧侧车bc5692be覆盖了刚编好的调试Agent，Cookie的拒权回归正确检出不匹配。正常beforeBuildCommand本就先运行desktop/scripts/sidecar.mjs。本轮恢复使用该正式侧车流程，并把原生验收Agent绑定到不被桌面构建覆盖的target/release产物与SHA-256；不改安装版、不关闭用户环境。失败证据与实际产物身份保留在dist-win，测试进程和自有PG／profile夹具在退出时回收。

原生权限复选框是受控表单，等待服务端保存后回显；验证器原先用Playwright check()立即断言状态造成误报。已改为普通Space／点击输入，然后分别等待服务器与界面读回，未注入DOM状态或绕过控件。构建身份environment-groups-service-identity.json绑定正式Agent SHA前缀5bdbaf970a6e与桌面5a732201962e；测试前后摘要一致。Cookie旧管理界面已原位替换，新组服务无第二套表／调度器；本轮已失去HTML引用的自有index-RB_6blzG.js实际删除2851865B，当前前端、复用缓存、最小失败证据和回滚包保留，历史拒删项未重试。EW15领域服务验收完成；分组产品界面仍EW17／EW18，不代表已安装。

## 26. EW16 共享邻居重排与权限隔离首批实现（2026-12-05）

沿EW15同一请求／事务增加reorder_group与reorder_profiles，不接受客户端直接写rank；请求给出移动ID、组ID及移除移动块后的前后邻居与expected_revision。服务端针对完整当前序列校验邻居必须相邻，隐藏／过滤行导致的缺口不猜位置。常规重排只改移动块稀疏整数rank；无空整数时有限窗口重排，只有空间不足才扩大窗口；最多50k源记录／1000移动项，rank限制在JavaScript精确整数范围。没有顺序变化时为真实no-op；其他分组、成员归属、浏览器指纹与运行状态不被改写。

共享算法在fury_shared::profile_groups中供SQLite／PostgreSQL两处实际调用，不维护第二套前端数值分配器；本地仍先取得scope写预留，团队仍锁定scope，事务中重排，原有scope revision随实际更新递增。过期expected_revision或不再相邻的完整序列返回冲突；团队409增加current_revision，不用一个旧全量ID数组覆盖其他成员的变化。

新增0026将“共享顺序需View＋ManageGroups”与“改变所属组还需该环境EditProfile”分开：RLS只开放管理组者的rank更新，BEFORE触发器保护group_id变化；既有复合外键、profile_group_validate、组删除SET NULL和旧客户端跨项目移动合同保留。真实非超级用户SQL验证仅有管理组权限可改rank，但直接SQL修改所属组仍拒绝；普通API重复验证该边界。迁移在事务回滚后恢复策略和原函数不存在状态，再应用通过，FORCE RLS保留。

已验：共享算法3PASS，覆盖10k序列只写一个移动项、不相邻／已选邻居／跨范围／重复ID、密集及重复rank的100次重排；SQLite领域8PASS，含真实双连接重排一次胜出、持久读回、错误缺口零写入、所属组和指纹不变。真实非超级用户PG/API的组／环境重排、无EditProfile时只改顺序、独立读回及409最新版本通过；原Server69PASS与旧客户端／窄创建者／跨项目／组删除回归通过。类型检查与原生重排验证使用同一正式侧车流程继续，不使用会被Tauri覆盖的裸debug Agent槽作为身份依据。

本节只记录EW16领域服务与权限证据；后续完整前端稳定排序链和原生工作台的验收见§27。EW17／EW18各自剩余验收仍按原任务保留，不以API重排通过冒充全部产品界面已可用。源码交付不等于已安装。

最终原生验收退出0，产物身份environment-group-order-identity.json：Agent631aa04f8430／桌面310f15518b31／Server e41a9bc1d4d1。正常Tauri传输完成本地环境邻居重排、团队组邻居重排和独立API读回；Cookie管理、两客户端锁／加密交接与普通权限控件继续PASS；临时PG和profile夹具已退出回收。一次在实际Server尚被夹具持有时重建遇到Windows文件占用，未终止用户服务；待该自有夹具正常退出后构建和完整原生回归通过。

测试回收补修已验：Fixture在成功和panic时先关闭同一SQLite pool，再释放TempDir；仅多worker不够的原失败已保留。`cargo test --locked -p fury-agent profile_groups`修复后9PASS；同命令再运行9PASS，目录集合前后比较新增根0。此差异只在cfg(test)，生产产物身份未改变。此前11个已确认归属的单测目录共5050240B，原生递归删除请求被host policy拒绝，未换工具／路径重试；精确ID和owner/release在DECISIONS.md，保留不计回收。

## 27. EW16稳定排序与EW17–18分组工作台首批原生验收（2026-12-05）

沿原ProfileTable、sortRows、WorkspacePrefs和EW15–16唯一领域命令原位扩展，没有第二张环境表或本地分组影子库存。排序先按业务键，再按同来源／项目的持久rank和不变ID；业务键降序不反转同名环境的rank。自然数字、大小写等价ID、NaN／缺失时间、空代理均有逻辑回归；空值升降序都末尾。已保存的列、收藏和排序偏好仍沿version1兼容读取。

项目侧栏可新建、改名、删除、选择全部／未分组及业务组；同一表格展平组头与环境行，折叠后不渲染隐藏环境。组名／创建时间／共享手动顺序、独立组内排序与折叠偏好可重开读回；删除组保留环境和全部浏览器身份。批量移组经过数量／目标确认，完整未筛选的手动范围开放上移／下移；缺成员、筛选或来源不一致不猜邻居。组头显示匹配／权限可见总数；未分组固定末尾。新文本有中英文，其他语言复用英文fallback，不称全部语言均已翻译。

冲突回归实际检出5秒轮询自动清除写冲突的缺陷：现在失败写入保留草稿与错误，暂停该scope的自动确认，必须显式刷新核对再提交；刷新途中不提前开放保存。另一客户端通过真实IPC创建组后，普通保存返回冲突，等待超过一轮轮询仍保持禁用，刷新后正常重试成功。再次新建／改名不会替换现有草稿。页面、项目和保存视图切换统一处理未提交草稿，取消保留文本；Sidebar不再分别触发异步onSelect与同步onView，避免确认完成前就切页。保存视图更新包含grouping，取消应用不把下拉框误标为已应用。

项目权限使用Server实际解析集合，经UiProject传递；本地显式全权，旧服务缺字段不推导新权。真实第二客户端使用正常分组控件完成创建与共享排序，由Owner独立API读回；撤回ManageGroups后新建入口消失、重排及已打开草稿保存禁用，草稿可显式取消；绕过UI的旧请求仍403。按操作者／来源／项目隔离缓存，旧请求generation不回填新scope，拒权清除组元数据。原环境列表也绑定读回scope与request generation，切项目不短暂显示前一范围，首次读取显示加载而不是0条。

已运行的隔离验收入口：
- `node tools/verify-profile-workspace.mjs`：PROFILE_WORKSPACE_LOGIC／GROUP_PRESENTATION_LOGIC PASS，覆盖偏好迁移／损坏恢复、持久tie、完整scope和邻居计算。
- `npm --prefix desktop run build`：tsc与Vite通过；原bundle大于500kB警告保留，不调阈值掩盖。
- `cargo test --locked -p fury-desktop --features tauri/custom-protocol`：59通过、0失败；后续仅React与验证器变化，复用同一Rust测试证据。
- `python tools/verify-profile-workspace.py --agent target/release/fury-agent.exe --desktop target/debug/fury-desktop.exe --groups`：真实Tauri／Agent／SQLite普通控件CRUD、冲突恢复、移组／删除保留、同名稳定顺序、筛选禁重排、明暗／900×560／键盘、实际重启与100个真实组／10004环境的单列表验收。
- 同一命令去掉`--groups`：原收藏／视图／列、批量冲突／取消／重试／撤销、空态、存储失败恢复、跨操作者偏好、1k／10k虚拟列表原生回归通过。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/release/fury-agent.exe --core <已安装158内核> --desktop target/debug/fury-desktop.exe --cookie-lifecycle --handoff`：真实非超级用户PG、邻居重排／CAS、普通成员授权撤权与分组UI、双客户端Cookie管理／加密交接／失锁／撤销会话回归通过。临时Server／PG／原生窗口及WebView在finally正常退出回收，不改真实配置。

证据保留在dist-win/environment-groups-workspace-{identity.json,frontend.log,desktop-tests.log,native.log,regression.log,team.log}及明暗截图。首个reload定位器未重新选择项目的失败日志保留；随后scope清除使旧测试的即时断言过早，改为等待真实读取，不注入DOM或凭据。最初的轮询冲突失败另保留environment-groups-conflict-before.log。最终构建身份、实测规模耗时与清理字节见STATE及DECISIONS，生产实现冻结后才做最终读回核验。

EW16领域服务与完整稳定显示排序链收口；EW17和EW18只完成上述首批产品路径，仍部分完成。后续拖拽／键盘、总览、移组恢复与动态交互冻结证据见§28；创建／导入默认组和EW18的MRU／失效引用／多账号旅程仍沿原任务验收。EW05 Firefox全分区CRUD保持部分；AG新增17项只有方案落盘，尚未当成实现完成。本节交付是源码和隔离原生验证，不是安装新版或用户库迁移。

## 28. EW17排序、移组恢复与分区总览（2026-12-05）

本轮沿同一环境表和领域命令补齐以下产品闭环，不增加共享rank写入口、第二套清单或另一套调度器：

- **拖拽与键盘**：组／环境使用同一ProfileOrderControl。手柄可拖动或打开置顶／置底菜单；聚焦后↑／↓／Home／End共用完整持久序列上的邻居计算。仅完整、未筛选的手动升序范围开放；逆序显示仍保留且不开放歧义重排。组只在当前项目内排序、环境只在当前组内排序，跨组用显式移组。拖动中保留起始revision，过期时展示未保存意图，显式刷新核对后才重新按目标邻居提交；没有旧全量数组覆盖或默默切回直连等旁路。
- **交互不跳行**：表内焦点／拖拽期间冻结可见身份顺序，但行内容与权限继续取最新数据；有待应用的顺序变化会提示。离开列表后释放排序；改变筛选、分组或显示排序不沿用旧作用域。重排焦点按不变ID跨虚拟切片跟随，而不是跳到其他环境。
- **移组预览与恢复**：原目标下拉直接进入正常预览面板，显示实际环境名／编号、原组／目标、改变／不可操作数量；组权限和逐环境编辑权分开。确认前快照revision被保留，冲突不写且可显式刷新核对；成功逐项读取返回成员关系。恢复原分组使用自己最后一次成功写入的revision，后续修改即暂停，不因刷新覆盖他人操作。恢复按各原分组追加到手动序列末尾，界面确认明确说明，不声称恢复原rank。多组恢复每批原子、逐批展示完成项，遇失败保留剩余项；关闭结果明确结束本次会话的恢复入口。
- **跨项目总览**：沿原master list按本机／团队、项目／未归项目分区，项目头不重复渲染环境行；折叠／筛选／选择仍按origin:id。只读元数据最多4个并发、整轮结束后再轮询，不每个React render发请求。缺失或错误元数据显示“分组待核对”，不假装未分组；拒权清除旧元数据。总览不借一个项目的权限开放跨范围写入，进入具体项目后继续同一控件。

普通用户入口：从项目内的“环境排序”选择手动顺序，再使用行末手柄；移动所选环境时先勾选，再选目标组，核对预览后确认。恢复只在结果面板尚未关闭、分组范围未被后续修改且当前权限仍允许时开放；Cookie／代理／网页和运行环境不因这些元数据操作改变。

原生实测已定位并修复两个恢复／回归问题：写冲突后工具条把“刷新分组”也一并禁用，现在将恢复入口与写入可用性分开；总览加入组头后，无匹配条件曾只剩空组头，现在仍显示原有空筛选提示和清除入口。视觉检查还纠正了一条记录预览继承通用700px模态高度造成的大块空白，改为内容高度和有界滚动，标题／说明分行，短编号辅助区分同名环境，完整编号保留在悬停／无障碍名称。

验证以同一冻结生产源码和实际Tauri产物为准：`verify-profile-workspace.mjs`覆盖完整序列上的移动／无操作／缺失目标、跨组拒绝以及总览无重复／折叠／未知元数据；`verify-profile-workspace.py --groups`用真实控件验证拖拽、键盘、过期手势、动态状态更新、移组预览／冲突／恢复与后续版本保护、两项目＋未归项目总览、明暗／窄窗、真实重启和100组／10004环境。额外千成员组做五次End／Home往返，每次先由独立Agent读回实际持久位置，再验DOM和焦点。早期实测揭示请求尚未提交时的虚拟range更新会过早消耗焦点目标；改为写成功后才生成焦点恢复代次，定位不以旧虚拟切片为准。读刷新不会短暂禁用已有完整快照上的重排；写入使旧read generation失效，CAS仍由实际后端判定。最终证据与尚未通过项只在STATE记录，不以某次通过掩盖后来的失败。

普通工作台回归和真实非超级用户PG／两原生客户端交接继续沿原验证器；新团队路径验证ManageGroups不等于EditProfile、已打开预览／恢复随实际授权撤权更新、独立Owner读回及本地／团队来源分区。生产Agent和Server未修改，复用既有身份与Rust回归证据，不把旧桌面二进制结果冒称本轮加载。dist-win/environment-group-interaction-{identity.json,frontend.log,build.log,native.log,regression.log,team.log}及预览／总览截图保留；首次恢复入口、空筛选和虚拟焦点失败单独保留最小证据。

**创建／导入默认组**也沿原入口原位接入：单环境、批量创建／复制、CSV和7供应商导入共用一个CreatedProfileGroup步骤，不增加另一套创建器。选中项目业务组时默认该组，全部／未分组默认未分组；导入预览可显式更改统一目标。创建仍沿既有接口，归组是明确的第二步、不是数据库跨系统事务；批量每次最多1000个成员，返回结果核对后继续。归组失败会保留已经创建的ID并停用再次创建入口，显示“仅重试归组”，显式关闭保留环境。重试核对成员仍未分组或已在原目标；其他成员已移动的记录不覆盖，目标被删除不替换同名新组。表单打开期间撤权仍保留用户原目标意图，由实际接口拒权而非静默改为未分组；重新授权后仅对同一已创建ID恢复。

实测补修还包括默认组引用竞态：前一批保存与分组快照刷新尚未对齐时，原先从可渲染section取默认值会暂时退为未分组；现在从持久的选中组引用和权威组列表直接匹配，不依赖渲染就绪。创建验证器原先用仅在某标签／创建前存在的输入定位整个对话框，切标签或提交后定位器失效；改为稳定标题，未注入DOM状态。`verify-profile-workspace.py --group-creation`用普通控件完成单环境／两环境批量／CSV／本地AdsPower协议夹具导入，独立读回五个环境及不同seed；删除原目标后再次创建仅产生一个已知环境，重试不重复创建、不替换同名新组。实际供应商外网接入没有被该本地协议夹具冒充。团队验证另以真实撤权／重新授权制造归组失败与恢复，独立Owner读回而非mock。

EW17所有就绪源码路径与最终原生证据由STATE收口；EW18的MRU与多操作者／组织偏好不以总览源隔离通过代替，后续完整验收见§29。EW05及AG原任务不变。上述是源码与隔离验证，不是本机安装；实际身份、最终运行结果和本轮清理量见STATE／DECISIONS。

## 29. EW18 个人工作台连续性与恢复（2026-12-05，已验证）

本轮保持原WorkspacePrefs外层version1和独立grouping显示结构，不增加环境库存、窗口激活命令或第二套切换器。沿当前启动入口，只在明确启动成功后记录最多50个带origin的环境引用；附加可选使用时间，旧引用缺时间则保持未知，不推测访问网站。现有命令面板优先列出当前可见的最近环境并标识，运行项原停止语义暂保持到EW19／EW20完成，不宣称已支持窗口切换。

保存视图只保存筛选、列、排序与分组显示选择，不保存或恢复使用历史；旧视图中的历史字段读取时剥离。账号／组织／服务器沿原scope隔离，作用域切换即使切回同一账号，也废弃之前尚未完成的偏好回调。重命名视图等异步确认采用最新偏好的函数式修改，不覆盖期间新增的收藏或成功使用记录。

失效分组引用仅根据同来源／项目成功取得的权威快照清理，覆盖当前显示与保存视图，保留未分组／项目折叠引用。连接失败、权限不足、共享端点失败及其他项目的局部列表不成为删收藏或历史的依据；命令面板始终只与当前可见环境求交集。分组结构损坏只恢复分组显示，明确提示且保留收藏、列和视图基础内容；完全不可解析的原偏好仍保留原有显式重置路径。

验收：旧v1／缺时间／旧视图迁移、损坏范围恢复、50条边界、同ID不同来源、失败启动不记使用、保存视图不回滚历史、项目删除组恢复、异步旧回调零写入；真实原生窗口中用普通控件启动／重开读回，并在同一窗口实际退出与登录两个账号／组织验证隔离及原偏好恢复。测试数据、服务和浏览器均为隔离夹具，不改用户安装或真实环境；源码、构建身份、原生旅程与外部验收分别记录。

同窗口A／B／A／B验收实际发现旧Rust密钥防回退记录只按服务器计数：A组织撤成员后世代升高，B组织首次创建看似正常，返回A后再登录B的正常世代1却被拒。这不是代理或密码故障。原位升级同一记录为`[服务器,组织ID]`键；口令与OIDC都先用本次回执Token读取受权`/v1/me`核对组织，再保留会话；运行中的钥匙轮换继续单调推进同一组织记录。新成员加入不再重置原组织基线；仅本机实际创建的新组织建立自己的初始记录，也不降低同ID组织已有基线。

旧标量／裸服务器条目只作保守迁移：旧文件没有充分证据指认原组织，因此保留服务器旧高水位，作为尚无精确组织记录的保护基线；一次登录、更换邮箱或成员加入都不消费、重归属或降低它。只有本机实际创建首个密钥对的新组织可以建立独立初始值；已知同ID组织仍不回退。存在归属不明旧高水位、且既有组织的世代较低时，仍需原记录对应的组织证据／备份核对，不以自动清零换取登录成功。新格式回写仍沿原settings文件；降级旧桌面不认识复合键，不把它视为新版多组织回退保护验收。没有迁移真实用户配置；更新交付需使用匹配版本与原有回滚／备份边界。

另一个测试先失败再修复的恢复缺陷是自动MRU写入覆盖完全不可解析的原偏好：现在在显式重置前拒绝偏好写入，正常启动／停止仍可进行；原字节留存。`WORKSPACE_UNREADABLE_ORIGINAL_NATIVE`用真实损坏localStorage、正常浏览器启动及独立读回证明，只有用户明确点“重置工作台偏好”后才替换；分组局部损坏则走“保存恢复的分组偏好”，保留收藏、列与视图基础内容。

已执行证据：
- `node tools/verify-profile-workspace.mjs --hooks`：逻辑与真实React／StrictMode／Edge hook测试PASS，覆盖v1、缺时间、旧视图去历史、50条边界、精确项目恢复、A→B→A旧回调、卸载、并发函数更新、配额失败／重试与坏原文保护。
- `npm --prefix desktop run tauri build -- --debug --no-bundle`：正常正式侧车流程、tsc／Vite和原生桌面构建通过；原bundle警告保留。
- `cargo test --locked -p fury-desktop --features tauri/custom-protocol`：61通过／0失败，包含跨服务器／跨组织独立单调高水位、旧标量与模糊归属保守保护、本机新组织与同ID不降级。
- `python tools/verify-profile-workspace.py --agent target/release/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <已安装158内核> --continuity`：实际成功／拒绝启动、记录与时间、旧视图不回滚、分组删除修复、真实重开、明暗／900×560／箭头键、两类损坏恢复全部PASS。各阶段直接核对已加载的当前前端entry，不以编译成功代替加载。
- 同入口无flags与`--groups`：原工作台、视图／收藏／列、批量冲突／重试／撤销、存储恢复、100组／10k、拖拽／虚拟焦点回归PASS。最终10k读取626ms／18环境DOM，搜索滚动137ms；100组／10k交互934ms／70环境DOM。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/release/fury-agent.exe --core <已安装158内核> --desktop target/debug/fury-desktop.exe --cookie-lifecycle --handoff`：实际非超级用户PG、两客户端权限／组／加密Cookie交接、同一个WebView的A→B→A→B→A正常退出／登录与各自收藏／视图／MRU恢复PASS；账号和组织由真实Server解析，不注入伪造scope。
- `python tools/verify-oidc.py --server target/debug/fury-server.exe --desktop target/debug/fury-desktop.exe --agent target/release/fury-agent.exe --core <已安装158内核>`：真实Keycloak26.8.2 HTTPS、原生配置／SSO／解锁／撤销／成员交接及签名／声明／JWKS轮换／发现源边界PASS。仅进程内TLS信任，未改系统证书。

最终workspace原生产物为Agent ba179722ef55／Desktop34f77478d165／Servere41a9bc1d4d1，前端index-fSjwwweD.js；同一正式release Agent与侧车匹配。账号／OIDC原生证据使用桌面1bd0229b7041，其Rust指纹与最终产物源码完全一致；之后只加坏原文写入保护，由最终hook／原生／完整工作台回归覆盖。identity JSON明确记录该复用边界，不把两个桌面哈希混为一个。

最小证据：dist-win/environment-workspace-continuity-{identity.json,auth-identity.json,build.log,desktop-tests.log,hooks.log,native.log,regression.log,groups.log,team.log,oidc.log}与明暗／账号隔离／分组恢复截图；初始组织世代失败和坏原文覆写失败另保留。4个本轮无引用中间assets实际删除11602662B，当前前端／编译缓存／最小证据／必要回滚包保留；自有workspace／team／OIDC临时根及PG／Keycloak均退出回收，历史拒删对象不重试。EW18源码验收收口，不等于安装新版、EW19／EW20窗口切换、Firefox完整分区CRUD或AG实现完成。

## 30. EW19／EW20真实窗口激活与快速切换（2026-12-05，已验证）

实现沿Agent现有Running／生命周期锁、原platform-rs和Tauri命令，不增浏览器库存、不开放CDP来换取focus。每次启动生成独立run_id；focus可带expected_run_id，过期请求不激活重启后的运行。只有受控本地或当前团队同服务器／会话与租约的运行项能激活，团队实时复核View＋Launch，不要求Cookie导出或完整CDP。

Windows用持有的Child进程身份和同exe／创建时间校验的直接launcher子进程定位可见顶层窗口，按实际Z序选择最近窗口，关闭后自然选另一个现存窗口；原停止路径复用同一进程识别。初方案将前台资格转交Agent，在管理器实测中重复请求仍被Windows拒绝，主线程转交也未消除该失败，因此该路径已替换。最终由同一focus领域校验取得仅Rust适配层可见的PID／创建时间／窗口身份，Tauri原生主线程用同一platform激活实现直接请求，并读回实际前台HWND；内部ticket在返回WebView前剥离，WebView从不接受或指定任意PID／HWND。纯IPC沿同一平台实现由Agent直接请求，失焦如实回执。不附加输入线程、不模拟按键、不篡改系统前台超时。Linux X11按运行PID、同exe子进程和_NET_CLIENT_LIST_STACKING映射，发标准_NET_ACTIVE_WINDOW请求，再核对WM活动窗口。Wayland未提供通用跨客户端激活Token时明确返回未支持，不把XWayland页签或进程成功当作桌面激活成功。

focus结果区分activated／awaiting_activation／no_window／headless／unsupported，未运行与run变化是明确错误；不改变网页、Cookie、seed、内核pin、代理、租约或团队锁。EW20复用正常launch作未运行目标启动，然后同一focus命令；已运行不再申请新租约。正常按钮与Ctrl／⌘K同义，停止独立保留；即时ref防同一点击帧重复请求，实际激活后才记成功使用，待激活提示保留运行状态。失败不关原环境、不自动接管同事锁。

验收使用自有双核Windows与Linux真实窗口、最小化／多窗口／关闭窗口／过期run／headless／无显示／Wayland回执、正常原生控件和键盘、团队授权撤销与跨账号／跨组织拒绝；独立读取OS前台窗口并核对身份／页面／Cookie／代理不变。来源依据为Microsoft SetForegroundWindow／AllowSetForegroundWindow限制与freedesktop EWMH1.5§3.8，不引入不相关项目或新窗口管理框架。

实证与交付边界：

- Windows最终Agent `85895267fb02f00c`／Desktop `244c64dd1f5a0d6d`／Server `7a18f51d537aacde`；实际WebView核对`index-C4vhCigk.js`。`python tools/verify-focus.py --agent target/debug/fury-agent.exe --core <现有158> --gecko-root <已安装Camoufox159>`双核PASS：真实前台窗口、独立同伴保留、最小化恢复、多窗口关闭后回选、run过期拒绝、源／Cookie／seed不变、headless与重启。
- `python tools/verify-profile-workspace.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --switching`原生控件／真实输入PASS：同帧重复点击只产生一个run，启动／切换／独立停止、Ctrl+K、原环境保留、失败恢复、明暗、900×560无页面横向溢出、真实退出重开MRU保留。原点击夹具按系统DPI猜坐标的路径已删除，按实际client rect／WebView viewport映射；新增是否命中目标可信事件的断言，避免空点击伪装成业务失败。
- Linux复用既有`fury-cargo-target`与已安装1.100.0工具链构建最终release，未升级系统Rust。最终Chromium／GTK-WebKit／AT-SPI／独立X11前台核对、正常启动／切换／停止PASS；此前同一X11激活实现的双核RPC实证保留在`environment-focus-linux-native.log`，不重称该旧Gecko实证来自本轮最终二进制。私有X11／WM／DBus／keyring／浏览器与临时数据均退出回收；Wayland无token／无显示诚实回执的已通过单测保留。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --core <现有158> --desktop target/debug/fury-desktop.exe --cookie-lifecycle --handoff`最终PASS：真实非超级用户PG、两Agent／两原生客户端、View＋Launch独立于Cookie导出、撤权／错操作者／失锁拒绝、加密往返交接、原生实际切换才记MRU、同WebView A→B→A→B→A账号／组织隔离。验证码异步加载先于内容就绪的夹具竞态改为等待真实值，不放宽验收。
- Rust回归Agent498通过／2个既有忽略、Desktop61、Platform18、Shared148；`tsc --noEmit`／Vite、JS语法、真实API适配逻辑PASS。开发浏览器仍走原鉴权lock接口，明确返回lease_acquired而非伪造本机激活；拒绝路径单测保留。新Python窗口验证器完整Ruff通过，既有紧凑脚本按F规则通过；默认样式检查的E701／E702失败保留，不冒充全仓格式零问题。
- 删除旧打开／停止主动作相关60条闲置翻译、废弃前台转交留下的agent_pid字段；停止与激活共用持有句柄的进程身份／创建时间实现，两个UI调用点共用当前切换集合，两个原生验收入口共用坐标映射。旧onLaunch／cmd.openProfile／cmd.closeProfile／row.opening／row.close活调用归零；Cookie专用显式启动与正常Stop保留。未新增平行执行器或兼容shim。
- 最小证据位于`dist-win/environment-switch-{identity.json,native.log,team-native.log,rust-tests.log,workspace-tests.log,build.log,frontend.log,linux-final-build.log,linux-final-native.log}`及明暗／最小窗口截图，双核窗口细节另见`environment-focus-windows.log`。旧失败和新的可信输入／异步等待修复证据如实保留。新验证scratch／PG容器已回收；历史宿主拒删对象不重试。2个本任务过时JS（index-wgto0PXE.js与index-BJNRFVEm.js，共5807430B）的原生删除请求也被宿主策略拒绝，实际释放0B；保留原位，owner为宿主／操作者解除原请求限制。

EW19／EW20源码验收收口，EW26原总量为10已验证／EW05部分1／待办15；原PM14项与AG17项定义不变。未覆盖本机安装版、未改系统代理、未关闭用户环境或迁移用户数据。下一依赖就绪项EW21仍须独立的变化预览／新身份副本／配置恢复点／版本化提交与权限验证；其旧两步seed按钮不算新体验已完成。Cookie、站点、缓存和AG独立任务继续保留原验收。

## 31. EW21 指纹身份重建实施合同（2026-12-05，执行中）

沿原profiles.reseed替换为同一领域prepare／commit／status／restore；旧裸重掷实现删除，不另保留无版本写入口。共享DTO／画像派生复用现有Persona、MachineOverrides与seed十六进制序列化。预览基于已保存配置，独立operation UUID、expected_version及拟用seed在SQLite／PG事务内保存；确认只提交operation＋版本＋明确ack，不接受网页指定seed或恢复点内容。原子提交同时保存可核对的前后配置恢复点／结果，重复确认返回同一回执；断连先查询status，不盲目重生成。新恢复点保留最近20个已提交操作，预览30分钟到期；当前配置变化后旧恢复点不得覆盖，正常启动／停止不冒充配置编辑。

配置revision由本地／团队数据库触发器推进，辅以完整非秘密配置摘要，防止旧客户端改写与ABA；不重写用户原行，新增字段／表／触发器采用可回滚加法迁移。Agent复用profile_operation和运行保护；PG身份变更与正常取锁共用按profile事务锁，消除校验“未运行”后其他客户端抢启动的窗口。每次团队预览／提交／查询／恢复重算View＋EditFingerprint；创建副本另验CreateProfile，不扩大ExportCookies／ManageSiteData／CDP，不接管现存运行锁。未授权／跨操作者／来源／项目、过期、并发变更、失败事务均保留原身份。

首选“创建新身份副本”：同画像／同内核pin，独立seed，不复制任何Cookie、站点数据、凭据文件、历史或活跃池租约；归原项目未分组。普通用户可选保留代理绑定、地区语言、启动网址与备注标签；未选代理则默认需重新配置，不隐式直连。替换模式只改seed，保留代理／项目／分组／设备画像／内核／Cookie／存储；再次明确确认关联风险。恢复只恢复本次seed且要求应用后版本完全吻合，不称撤销站点端观察，不执行清数据。

原环境详情Machine里的两步裸seed区删除，Advanced原位放独立身份面板：选择方式→预览变化／稳定字段→明确确认→结果／查询／恢复。运行时只提示正常停止，不自动强杀；计划错误保留用户选项，结果不明提供“核对操作结果”，不重放写入。中英完整文案，其余语言沿现有英文fallback；复用主题、表格、字段与焦点规则。AIGC Radar · aigcnews.cn检索并读取Base UI close-confirmation原始MIT模板；其黑白Tailwind／Base UI依赖与现有批准设计不匹配，只参考独立确认交互，不引入新库或复制其视觉实现。项目检索无可复用的本项目恢复合同，不换内核或采纳其他管理器。

验收：共享／SQLite回归覆盖预览无写／失败不改／10路并发回执／版本冲突／ABA／恢复冲突／最近20份／过期／配置选项；真实PG＋受限成员验证授权撤销、actor与tenant隔离、取锁竞争及迁移回退；Windows／Linux双核启动后实际噪声与保留Cookie／存储／代理、无登录副本、恢复后实际同一身份；原生正常控件／明暗／900×560／键盘／重开。源码、产物身份、加载和用户流单独记录；未完成观察保留EW21在途，不用单测替代。

### 31.1 实证修正与已确认交付范围

实际双核实验：Chromium替换后Canvas摘要变化，恢复同一配置后实际摘要回到原值；Camoufox159虽然恢复seed，Canvas摘要仍与原值不同，源Cookie／localStorage／设备／语言均保留。核对其properties.json，canvas:seed、fonts:spacing_seed在156代已移除；当前原生隐私随机化不接受Fury seed作为可恢复输入。用户2026-12-05已确认先交付真实可用范围：Firefox无登录新身份副本；原环境确定性替换／恢复保留缺口，服务端与Agent拒绝并解释，不把界面禁用算作完整EW21关单。原EW总量不变，EW21保持部分验收。

另确认验证产物链问题：Tauri标准build会把externalBin侧车复制到target/debug/fury-agent.exe，直接混合cargo build会覆盖刚生成的Agent槽。旧槽因此曾返回unknown profiles.identity，未计通过。现在沿原desktop/scripts/sidecar.mjs构建并暂存本次源码Agent，再构建桌面；验证记录侧车／release Agent／实际进程路径与哈希，不增第二套构建脚本或使用旧包作新功能证明。

### 31.2 事务、回执和构建链收尾

恢复点／预览的排序采用事务内单调operation_order，而非秒级时间加随机UUID：实证同秒多次请求会让UUID排序误删最近恢复点，因此按同一profile／操作者串行分配序号，完成时推进。保留最近20条已完成回执与20条未过期预览；TTL仍按plan.expires_at判断，不拿排序值当时间。当前活动运行中的完成回执仍可只读重取，不因重试改变seed或关闭浏览器。

SQL提交异常、连接丢失与5xx属于结果未知，Agent返回identity.unconfirmed；界面保留按账号／来源／profile隔离的请求指针（仅ID／动作，不存秘密），先读真实回执。普通4xx或明确领域拒绝保留原配置；原生验收向实际提交之后注入一次回复丢失，核对读回只创建一个副本。指针损坏／回执已不在保留范围时允许在成功读回当前配置后明确返回新预览，不自动重放旧写入。

现有侧车脚本原位改为消费Cargo的compiler-artifact executable，复制后核对SHA-256，不按固定profile路径猜产物，也不在未报告新产物时打包旧侧车。Windows／Linux复用原编译缓存与已安装工具链；未新增平行构建入口。环境编辑器复用原modal焦点／Tab／Escape机制，身份操作忙时保留窗口；新面板输入控件限制为自然宽度，避免继承通用输入的满宽导致单选文字挤到右侧。

### 31.3 最终原生与回归证据

- `python tools/verify-identity.py --agent target/debug/fury-agent.exe --core <现有158> --gecko-root <已安装159> --desktop target/debug/fury-desktop.exe`：Windows真实Chromium噪声改变／精确恢复、Cookie／localStorage／设备／语言保留、两核无登录副本及Agent重启回执PASS。普通编辑／预览／独立确认／恢复、提交完成后丢失回复再核对仅创建一个副本、同帧重复提交、明暗／900×560／Tab与Escape全部PASS；读取实际打包entry，不注入成功状态。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --core <现有158> --desktop target/debug/fury-desktop.exe --identity-only`：真实非超级用户PG／RLS、操作者与组织隔离、窄指纹权限／额外创建权限、撤权、8路同回执、正常取锁竞争、ABA／到期／历史限额、迁移回滚和团队原生预览／副本／替换／恢复／丢回执读回PASS。源加密会话保留，临时PG退出回收。
- Linux复用原私有X11／WM／DBus／keyring夹具和同一验证器：最终release Chromium实际噪声替换／恢复、无登录副本、GTK／WebKit／AT-SPI正常控件读回PASS；浏览器／桌面／Agent与可写数据均正常退出回收。该日志不冒充最终Linux Gecko完整身份重建验收，Firefox缺口保持原样。
- 最终Rust回归Agent502通过／2个既有ignored、Desktop61、Platform18、Shared150；`node tools/test-sidecar.mjs`、`node tools/verify-profile-workspace.mjs`、Python Ruff、JS语法、tsc／Vite通过。大bundle警告保留。旧裸reseed实现／适配器／两步控件及90条闲置翻译已删除，旧符号仅留历史说明。

最小证据复用dist-win/environment-identity-{native.log,team.log,team-native.log,linux-native.log,rust-tests.log,frontend.log,sidecar-tests.log}及明暗／最小窗口截图；实际产物摘要与验证边界记录于同目录的artifacts.json。构建修复已独立提交，源码交付不等于安装新版或迁移用户库。EW原26项为10已验证／EW05和EW21部分2／待办14；下一独立就绪项EW09真实历史与当前标签服务，不以Firefox等待冻结历史读取工作。


## 32. EW09真实历史与当前标签读取实施合同（2026-12-05）

只增加同一按需只读服务，不建立永久URL档案，不把启动网址当历史。Chromium读Default/History的visits＋urls，Gecko读places.sqlite的moz_historyvisits＋moz_places；SQLite只读连接和单一读事务读取包含WAL的已提交一致版本，不复制活动数据库文件、不忽略WAL、不修改用户表。读取结束关闭源连接；缺失历史、未知schema、锁／损坏分别明确说明，空保留结果不推断从未访问。

快照只在内存保留两分钟，最多四个／每个64MiB投影，最多两个并行读取，达到限额明确要求缩小7／30／90天范围而非截断冒充全部；支持全部保留记录。逐批扫描／聚合与共享环境操作锁结合，取消只释放读取，不关闭用户浏览器；关闭或到期回收内存，退出不留下临时文件。分页固定快照和偏移，按访问原生时间＋不变记录ID稳定排序，跨页不漏不重。当前标签来自受控CDP／BiDi元数据且独立标明观测时间，不导航页面；未运行／无受控连接／协议失败不假装为空。站点以规范化精确主机分组，单列origin／可注册域，IP／localhost／IDN／非网页来源不混算；当前标签计数不增加保留访问次数。

默认返回去凭据、查询及片段的地址；完整查询／片段仅显式请求，凭据与data/javascript/file内容始终不返回；错误／日志不回显数据库路径、SQL、URL或网页标题。读取通过现有IPC／Tauri传输，不开放新公共HTTP scope（EW22单独验收）。本地必须有真实本地环境行；团队必须是本机当前受控运行和有效同操作者租约，每次开始／分页／返回前校验当前View＋ReadSiteActivity，不用ExportCookies替代新权限；团队未运行提示沿正常入口启动，不自动拉包／启动或读取来源不明缓存。

验收保持T03：真实两核导航与正常关闭后的旧历史、超过100条／并列时间／30与90天范围、活动WAL写入和用户清空后重新读取、只读源保留、分页／聚合／脱敏／取消／限额／过期。100k合成保留记录测性能，明确不冒充真实旧记录；团队正常租约和撤权／跨操作者回归。此任务只交付服务，网站产品面板仍为EW10，整体安装与EW24–26不提前关闭。


### 32.1 服务验收与活动库锁修正

`cargo test --locked -p fury-agent -p fury-shared -p fury-platform`：Agent510通过／2既有忽略、Shared150、Platform18；`cargo test --locked -p fury-server -p fury-desktop --features tauri/custom-protocol`：Server69、Desktop61通过。新增8个实际SQLite测试覆盖双schema、提交WAL／并列时间／范围／清空、来源只读、当前标签不计访问、精确主机分页、未知schema／损坏／取消、64MiB限额、四快照／操作者／运行作用域／主动到期、独占锁恢复。单独按最终代码重测100k保留记录首批站点三样本898／902／907ms，p95=907ms；合成数据不冒充真实浏览记录。

`python tools/verify-activity.py --agent target/debug/fury-agent.exe --core <现有158> --gecko-root <已安装159>`：Windows双核真实140余次导航、活动标签分离、正常停止后真实保留历史、跨页不重不漏、默认脱敏／显式完整地址、Agent重启后旧历史、45天记录范围和原库清空后重读PASS。没有复制活动数据库、逐出Cookie或访问额外站点。Linux复用原Cargo缓存、已安装1.100.0、同一Python验证器及私有X11／DBus／keyring夹具，最终release Chromium同路径PASS；本节不把Windows Gecko证据说成Linux Gecko验收。

活动Chromium实证使用原生独占历史锁。原先读库忙会使当前页签也丢失；现把history_state明确标为busy，保留访问数为null而非0，访问记录页明确拒绝，现存受控标签可独立读取。正常停止后重读恢复完整保留数据。不为解除锁强行关闭环境或更改journal_mode。可读WAL由真实SQLite双连接提交／一致读覆盖；原生独占锁行为与WAL读取不是同一种能力证明。

`python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --core <现有158> --cookie-lifecycle`：真实非超级用户PG／RLS、两Agent与正常运行租约；View＋Launch＋ReadSiteActivity无Cookie导出权可以读当前网页，只有ExportCookies、撤销活动权、错误操作者或租约均拒绝读取／分页。原Cookie管理、组、邻居排序、加密交接与失锁回归通过；新增权限没有扩大旧Token或HTTP范围。

验证器发现Python sqlite3.Connection的with只提交、不关闭，导致夹具本身持有places.sqlite。改为contextlib.closing并在所有退出路径显式关闭连接；完整双核运行重复通过且新临时根为0。首个失败根fury-activity-_8yocz3a虽已无浏览器／Agent／Python消费者，原生递归删除请求被宿主策略拒绝；34637152B／61文件保留原位，不换工具重试，owner宿主／操作者解除原请求。最小证据复用dist-win/environment-activity-{rust-tests.log,adapter-tests.log,performance.log,runtime.log,linux.log,team.log,cleanup-before.log}。


## 33. EW10网站与数据原位产品界面实施合同（2026-12-05）

沿现有Cookies.tsx对话框和选中单环境入口原位扩展为“网站与数据”，保留原Cookie管理／交换，新增“访问网站”。在同一来源／账号／环境作用域内呈现站点汇总、访问记录和当前网页三个视图；按用户选择的7／30／90天或全部范围读取，不把当前网页计入历史。点站点后只分页该精确主机，展示实际origin／记录数／最后访问和当前打开数量，能跳到同一Cookie管理器的主机搜索；该搜索不冒充完整站点Cookie集合或清理范围。不增顶层工具页、不呈现尚未实现的清理按钮。

首开按需读取、不自动启动或停止；历史忙时明确保留页签观测且历史数量显示待核对，不显示0或绿色成功。关闭环境可在原列表正常操作后重读；不强迫开启完整CDP。保留来源、观测时间、范围、临时结果到期，前后页只读同一快照；默认脱敏URL，完整地址由显式按钮读取。取消／关闭／切页回收快照并取消未完成读取；旧结果不跨账号或权限变化回显。

复用原主题／表格／模态焦点，紧凑900×560与明暗、键盘／取消／空态／忙／到期／拒权由实际桌面验收。100k数据仍由EW09有界服务分页，界面只渲染当前页，无长期URL缓存。完整Cookie导入／导出EW06–08、精准清理EW11–14与最终交付验收各自保留，不通过新网站面板关掉。


### 33.1 产品交互与最终原生收口

原Cookie对话框已原位变为“网站与数据”，没有第二套Cookie清单／执行器或历史影子库；移除15语言共30条旧入口／标题翻译。网站面板保留读取时间、实际范围、精确主机／origin、保留访问与当前网页分列，100条分页、按主机详情、显式完整URL显隐与Cookie主机搜索。未知网页连接状态时汇总和逐站数量同样显示待核对，不以0替代。普通启动默认不开调试端口；此读取功能不偷偷开放CDP或替用户重启，已授权诊断运行才读取其现有受控连接。

实际原生验收检出禁用读取按钮后焦点落在body、Esc失效：读／分页完成后，只在焦点确已丢失时恢复原控件，控件消失或仍禁用时回到同一面板；不抢走用户已移动的焦点。API返回后控件／URL显隐必须等真实读回，初始立即断言误报保留。最后仅将900px表区的最小弹性高度由160改为80，分页恢复可见、只在表内滚动；最终900原生重验使用新Desktop，完整1280／双主题／120秒实际到期／正常重读／普通启停与诊断连接的行为证据按其实际产物复用，不把两个Desktop摘要混称相同。

- `python tools/verify-activity.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --gecko-root <已安装159>`：实际Tauri普通选择／网站面板／时间范围／100条分页／主机详情／Cookie搜索／默认脱敏与完整地址显隐、独立Agent读回、真实两分钟到期及重读、Esc／Tab焦点、1280／900、明暗和实际重开PASS。普通启动未开调试时如实显示未知；通过真实Tauri授权诊断启动后，页签与独立服务读回一致，正常停止仍保留源历史。双核运行及临时资源回收PASS。
- 同入口加`--compact-only`：最终仅CSS弹性高度变化后的900×560普通交互／无横向溢出／分页／明暗／键盘、Windows双核运行再次PASS。最终Agent c79252bc040551b1、Desktop 7d51d2da36a1d8da、Server 38265d521b44649e；实际加载index-D3NWRmvk.js及index-BXkrXmC0.css。完整原生行为此前Desktop f112406ca24070ab；语义代码不变，仅CSS最后紧凑修正，由最终compact验收覆盖。详见dist-win/environment-activity-artifacts.json。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --cookie-lifecycle --handoff`：最终真实团队Tauri／Agent／Server活动读取、错误本地origin拒绝、当前租约、两客户端授权／撤权与Cookie加密交接、原分组／排序／创建／移组恢复、同WebView A→B→A→B→A隔离与恢复全部PASS。最初拒权已经正确返回activity.accessChanged，但测试包装器将异常改成AssertionError，导致错误断言；已改为读真实Tauri错误码，旧失败保留，未放宽授权。
- `node tools/verify-cookie-panel.mjs`：实际React组件的合成传输UI回归，Cookie原管理全路径＋网站授权／撤权／延迟回执不回填／加载／取消／忙时未知计数／异步焦点PASS；只证明UI分支，不冒充上述真实服务。tsc／Vite、JS语法、Python Ruff和新Rust文件格式检查PASS；原大bundle警告保留，未调阈值。

最小证据位于dist-win/environment-activity-{native.log,compact.log,team-native.log,cookie-regression.log,frontend.log,artifacts.json}和明暗／最小窗口截图；异步立即断言、失焦、普通启动未开放调试连接的错误假设及拒权包装器失败另存before日志。Agent／桌面／浏览器／PG／私有Linux会话与新成功夹具均退出回收，未改本机安装、真实用户库或系统代理。7个本轮失去引用的JS实际删除20428763B；加EW21的11622158B，本轮累计释放32050921B。宿主拒删根和历史拒删资产、必要回滚包与复用缓存保留，不重复尝试。

EW09和EW10源码与其服务／产品验收收口：EW原26项为12已验证／EW05和EW21部分2／待办12。旧Firefox分区／确定性身份缺口、EW06–08完整导入导出、EW11–14精准清理、EW22–26接口／最终平台与交付，以及AG17／原PM外部验收均按原定义继续。下一依赖就绪分支为EW06的Chromium格式识别与真实预览／分批导入；不把当前旧文本交换入口视为已完成新导入体验。


## 34. EW06自动识别与可核对导入实施合同（2026-12-06）

沿cookies.rs／cookies::manage与既有profile.cookies.manage领域实现，shared-rs增加唯一文本结构解析器：CDP/Puppeteer数组、cookies数组包裹、单对象／多段JSON、Cookie-Editor别名、Netscape（#HttpOnly_）、Cookie请求头／键值串。现有CsvImport同样调用此解析器，删除csv.ts中第二套Cookie解析／一年有效期与站点特判；缺失目标／无效字段／过期／无法保真能力逐条说明，不打印输入或秘密。请求头目标为用户明确填写的精确主机，不猜父域、HttpOnly或长期有效期；默认会话语义，网页／内核后续持久性单独验。

导入预览只返回元数据、来源行／格式、可导入／缺信息／不兼容／被后项替代／无效、已有键更新与数量。输入10MiB／10k条有界，CPU工作离开UI线程；表格一次100行。值留在用户当前输入内，不新增数据库草稿或永久URL/Cookie清单。预览HMAC绑定环境／输入／初始Cookie集合修订／新增更新索引／内核能力与10分钟过期，翻页保持同一已签名预览，提交才再次核对实际集合；输入变化／当前记录变化必须重新预览，网页不能绕过预览更换Cookie。重复精确键只最后有效项被选，分区／hostOnly不降级。新Firefox完整分区CRUD仍缺，完整EW06验收继续保留该分支，不把“不支持”算两核导入已完成。

提交默认全选有效行，可明确取消选择；整批本地校验先于第一条写入，每批25条，批前复核权限／取消／当前版本。每批写入后读真实浏览器，逐条已应用／未应用／需核对／未执行；检测同域容量约束与既有未选记录逐出，不伪装全部成功。已派发批次等待读回再受理取消，后续不继续；源数据不自动清空、无假撤销、不自动重放结果未知请求。沿原profile_operation／临时启动／正常关闭／团队租约／回执，无另一套调度器。旧内部数组调用继续经同一规范化与预检；公共HTTP scope仍EW22，不借本次变更扩大。

界面原位替换旧“粘贴后直接写入”，输入／选择文件→核对预览→确认数量→真实结果，保留原导出入口至EW07完善；无值回显、加载／取消／部分成功／过期／权限变化／草稿离开确认、明暗／900×560／焦点复验。AIGC Radar · aigcnews.cn检索并读取Ruixen MIT AddTaskSheet原始源码；其Motion／Tailwind／音效及白黑视觉不适合既有批准设计，仅核对输入／确认分区思路，不引入依赖或复制模板视觉。验收使用真实Chromium与团队RLS／原生普通控件，10k预览性能和失败路径明确；原Cookie管理／身份／工作台回归保留。

### 34.1 Chromium 导入验收、验证器修复与交付边界

已完成 Chromium 的共享解析、只读预览、勾选确认、分批写入／真实读回、取消和原生导入旅程。删除 csv.ts 的第二套解析器55行及15语言的90条闲置旧导入文案；CSV 失败仍按原合同保留在加密登录备注，但15语言的提示不再错误地声称仅支持请求头或JSON。添加CSV共享入口回归：混合Netscape／请求头沿同一解析器，缺目标和部分坏行整体拒绝，不静默丢行。

- `cargo test --locked -p fury-agent cookies -- --nocapture` 最终36通过，包含签名快照分页／提交时重新核对、逐出后最终回执、取消与容量边界；该集包含原生命周期与双核适配测试。此前全套Agent518＋2既有忽略、Desktop61、Server69、Shared152通过保留为对应基线证据，不冒称完整全套在每次末尾重跑。新增CSV入口后 `cargo test --locked -p fury-shared cookie_input -- --nocapture` 为3通过／150过滤。
- `python tools/verify-cookie-import.py --agent target/debug/fury-agent.exe --core <现有158>` 的真实服务验证覆盖混合格式、hostOnly／会话／有效期、值不投影、重复取最后有效、输入与Cookie集合CAS、回执重放拒绝、10k／容量、并行取消和其他Cookie保留。最终分页实现已由最终Agent原生流程读回；单独Windows服务样本312ms，Linux最终同脚本10k为177ms，取消50条已读回／950条未派发。
- `python tools/verify-cookie-import.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --native-only` 最终两尺寸PASS。真实Tauri普通控件完成文件内容识别、缺目标补全、重复／坏行、勾选与确认、独立浏览器读回、翻页保留选择、关闭／切页取消与真正丢弃、重开无秘密草稿；最终10k为1280窗口1180ms、900×560窗口1254ms，各100行DOM。每种尺寸显式设置并核验真实深／浅主题，不把上次遗留主题当覆盖。键盘焦点、无横向溢出、console／page／network错误0。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --cookie-lifecycle` 最终PASS：真实PG／RLS、两Agent、当前租约、输入解析鉴权、窄权限／撤权拒绝、新会话Cookie读回、Tauri团队导入、原Cookie／组／顺序／两跳体检与加密包保留。没有操作外部团队库。
- `node tools/verify-cookie-panel.mjs` 最终PASS：真实React组件、合成传输，管理／导入／网站既有回归与撤权／迟回执隔离；新增切页草稿用例先失败后通过。原代码只切换tab，确认“丢弃”后输入仍保留；现在原位清空输入与目标，取消则保持。此组件证据不代替上述真实服务。

两个验证问题已定位而非掩盖：预览翻页原先重新比较正在临时启动环境的Cookie集合，使合法旧预览分页失败；现翻页读取同一已签名观察，提交才重新核对，回归先红后绿。Linux大请求超时则为验证器FileIO.write允许短写，旧脚本只写一次就等响应；共享write_all写完帧或明确报关闭，>1MiB碎片写入／零写入回归及真实Linux同10k数据通过。

扩展 `--handoff` 回归的团队导入与双向交接通过，但本次宿主原生“启动并切换”未通过。保留最初超时、先恢复窗口再量坐标仍未收到可信click、以及最终Win32前台归属断言失败的证据；当前不是Cookie服务失败。验证器原位增加坐标／前台／落点检查和有界可信事件等待，避免静默等待35秒后误判。没有用DOM click替代OS激活，也没有将这次整套handoff计为PASS；owner宿主交互会话／操作者，释放条件为指定隔离窗口可获得前台后重验此子步骤。既有EW19–20的历史证据保留，本次观察单独开放。

最终Windows Agent／正式侧车670f457d4729a4e1、Desktop86c47a01da1be1f5、Serverd9b01c449648b7cf；原生实际加载index-CCVGJ7Kj.js与index-vxLOaSyT.css，三份Agent字节一致。`npm --prefix desktop run build`、custom-protocol桌面构建、Rust新文件格式、Python Ruff／语法、JS语法与diff检查通过；既有大bundle警告保留。最小证据／截图／产物及源码身份在dist-win/cookie-import-*。

新成功和失败夹具均退出并回收自有浏览器／Agent／WebView／PG／私有Linux会话，新Cookie与团队临时根为0。按当前entry、文件归属和链接检查后，9个本轮无引用中间JS／CSS已用原生Remove-Item实际删除20728196B；当前JS／CSS／字体、复用缓存和回滚包保留。历史宿主拒删对象没有重试。未安装新版、变更系统代理、启动／停止真实用户环境或迁移用户库。

EW原26项仍为12已验证／3部分／11待办：EW06的Chromium完整导入链路已验，Firefox全分区来源仍依赖EW05，不以“不支持”冲销验收；EW21确定性Firefox恢复缺口也保留。下一就绪任务是EW07范围／格式无损检查与系统文件保存，继而EW08整合完整管理旅程；EW11–14、EW22–26及AG17和原PM外部验收不被本次导入关闭。

## 35. EW07 范围化导出与保存实施合同（2026-12-06）

继续原manage_cookies领域和导入／导出面板，替换原“整环境JSON直接进入文本框”的导出控件，不另建读取器。范围为已选精确记录（ID＋revision）、明确HTTP(S)站点、整个环境。站点按明确URL的主机包含可适用的未分区host-only／共享父域Cookie，并按协议＋可注册站点包含其所属分区Cookie；其他顶层站点的分区不属于该范围。同站点的其他子域／第三方分区数与共享域数必须在确认前说明，原数据从不修改。未知来源／分区保留不完整状态，不把默认Gecko上下文冒称整个环境。

先读取不含值的范围预览，显示条数／域摘要、共享域和第三方分区、格式兼容性与10分钟期限。HMAC绑定操作者／环境／内核／范围／格式／完整集合修订；导出重新读取并验证，不重用陈旧记录。JSON保留原字段；Netscape／请求头只有全部所选属性都可表达时开放，分区、SameSite等字段丢失明确阻止；请求头还要求明确站点、无同名歧义，不忽略path／domain／会话／安全属性。选择或格式变化使确认失效。

普通路径为风险勾选→系统保存对话框→重新核对→私有临时文件完整写入／同步→同目录原子替换；取消对话框不导出、不落盘。复用file_picker的Windows Forms／GTK／macOS实现，增加保存动作，不引入第二套对话框或依赖；系统覆盖确认先于任何旧文件替换。失败回收本操作的临时文件且保留旧文件，文件正文不进入日志或前端普通回执。高级查看／复制为用户显式操作，不自动写剪贴板；不是加密备份，退出／撤权清除已显示正文。

验收沿T01／T06：真实Chromium包含不同域／路径／分区／共享父域，选中／站点／全量和格式边界、过期／修改／操作者隔离、取消零文件、实际文件与浏览器原值一致、原记录不变；真实Tauri保存／高级查看／两主题／900×560／键盘、团队当前权限与租约；Linux服务与GTK保存单独记实际证据。Gecko全分区与EW24／26安装交付仍按原定义保留，不用仅单元测试或保存成功提示关闭。

### 35.1 Chromium 范围导出、系统保存及敏感内容验证

原管理领域新增export_preview／export_read，直接复用现有生命周期／当前授权／读回与完整Cookie键。操作者和内核上下文只参与签名，不改变原列表ID／revision作用域；导入／导出使用同一集合修订函数及签名比较，旧签名命名空间保留。预览不包含Cookie值；10分钟令牌绑定范围、格式、整个实际集合与当前操作者。提交复核集合和导出权，任何输入／格式／操作者／集合变化要求重新预览。JSON输出保留内核原字段，Netscape和请求头按所选记录逐字段拒绝有损转换，不为显示更多格式静默丢分区、SameSite、source策略或同名路径。

原“读取整环境JSON到文本框”控件已删除，改为同一导入／导出区的独立导出任务；管理列表可直接导出所选精确记录，也可明确选择站点或整个环境。站点预览说明共享父域和按schemeful site归属的第三方分区，不把域字符串搜索当数据范围。系统保存前必须勾选准确敏感条数；普通保存结果不将正文返回WebView。高级显示上限1MiB、复制必须再次显式点击，切范围／格式／离开／撤权清正文，迟回执不会回填。明文文件不冒称加密备份。

文件保存沿唯一file_picker扩展Windows Forms／GTK／macOS保存动作，没有新依赖或第二套对话框。私有写入函数同时替换原恢复密钥的直接截断写入：同目录唯一临时文件、完整write_all／sync_all后原子替换；失败只回收本操作确已创建的临时文件，拒绝符号链接／目录／只读目标。Unix明确0600，Windows沿所选目录的OS访问控制；用户仍需选择私密保存位置。旧目标在失败时保留，不静默修改浏览器Cookie或系统代理。

证据分层如下，不把测试数量或保存成功提示当文件证据：

- `cargo test --locked -p fury-agent cookies -- --nocapture` 最终38通过／0失败，覆盖原导入／管理、导出范围、精确勾选修订、共享父域、第三方CHIPS、格式保真、确认、过期／操作者／撤权／并发修改与零写入。`cargo test --locked -p fury-desktop --features tauri/custom-protocol` 62通过，新增私有文件真实创建／替换、拒绝目标、打开后rename失败与临时文件回收；原恢复与加密测试保留。新Rust文件格式、TypeScript／Vite、Python Ruff／语法、JS与PowerShell语法检查通过；大bundle警告未隐藏。
- `python tools/verify-cookie-import.py --agent target/debug/fury-agent.exe --core <现有158>`：真实Windows Cookie集合的all／selected／site、共享父域、两顶层站点的第三方分区、JSON原字段／原值、有损格式拒绝、格式／过期／并发集合栅栏及导入／取消回归PASS。Linux同一脚本和真实内核亦PASS；没有用合成协议代替浏览器数据。
- 同入口加`--desktop target/debug/fury-desktop.exe --export-panel --native-only`：Windows最终视觉矩阵的1280普通控件、系统对话框取消零文件、准确文件名、实际保存JSON、站点／共享／第三方范围、Netscape拒绝、高级显示及切范围／重开清正文、明暗／键盘PASS。该次900受宿主前台归属拦截，整条命令的失败保留；再加`--compact-only`仅重验900×560，完整同一旅程PASS，未重复宣称整条首跑成功。截图／文件与独立浏览器逐项读回一致，普通保存没有WebView明文正文。
- `python3 tools/verify-focus.py --agent <复用Linux release> --desktop <同缓存release> --core <现有158> --window-manager <现有私有WM> --cookie-import`：私有X11／DBus／keyring中的真实GTK／WebKit常规选环境、导出预览、明确敏感确认、GTK文件对话框取消与填写文件名／保存、实际文件与原Cookie集合读回PASS。私有X11不冒充原PM14的WSLg人工输入观察。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --cookie-lifecycle`：真实PG／RLS、当前运行租约、导出权撤销阻止新预览与旧令牌读取、Tauri finish_cookie_export正文读回、原加密会话／Cookie管理／组／顺序／体检PASS。最后的集合函数归位与无数量占位符的拒绝文案构建后，实际Windows IPC、团队Tauri和LinuxGTK按final日志重验；完整handoff的最终状态另按真实结果记录。
- `node tools/verify-cookie-panel.mjs`：真实React组件＋合成传输的导出确认／取消／未完整分区保护／高级显示、已显示正文撤权清除与迟回执隔离PASS，原Cookie／网站／草稿／主题／键盘回归保留。此证据不替代前述真实原生和服务。

验证器问题保留原始失败与修正：Windows UIA匹配到了同ID的导航控件及不承载实际文件名的旧Edit；直接赋值／通知／读取隐藏文本不能证明系统文件选择。最终对准确归属的自有对话框核验前台与输入线程后走原生键盘，再用真实落盘路径和正文验证，未改产品来迁就测试。LinuxGTK按钮的toggle角色、节点随重绘失效、Text接口空值／GI同名方法冲突均按现有项目Atspi.Text静态调用方式修正。异步预览完成前聚焦禁用按钮的立即断言也已改为等待实际控件恢复，未放宽焦点范围。

原1280＋900视觉／文件矩阵的Windows Agent d529c22c30015043／Desktop146d21fa37266df0，加载index-BG_nBech.js／index-CLPOF8h2.css。最终仅共享修订函数归位和未确认错误文案分离，前述正向保存／范围／控件实现不变；不将两个构建摘要混成一个。最终构建身份、服务与原生证据在dist-win/cookie-export-artifacts.json及cookie-export-*，安装／用户库迁移／新HTTP权限均未执行。所有完整Firefox分区导出能力仍依赖EW05，EW07保持部分完成；EW08／EW11–14／EW22–26按原定义继续，不用单核交付关闭整体。

### 35.2 最终身份、原生切换观察与就绪后续

最终Windows Agent／release／正式侧车均dd17ade58456fde7，Desktop975099099422841a、Serverd9b01c449648b7cf；加载index-D-Oz63k1.js／index-CLPOF8h2.css。最终Linux Agent／侧车均8ba37f30456332ce，Desktop71f1bbbf243da9b0。最终Windows实际IPC导入／导出PASS（10k预览94ms、并行取消225已读回／775未派发）；最终Linux实际服务＋GTK保存／取消PASS（10k103ms、取消50／950）。这些为单次观测，不称p95。最末尾的共享集合修订函数归位保留旧签名命名空间，正常输入输出不变；未确认拒绝使用ce.confirmRequired，避免错误提示显示数量占位符。

最终普通团队命令的Cookie、导出撤权、Tauri、加密包、组／顺序／体检及退出回收全部PASS，见cookie-export-team-standard-final.log。扩展handoff中相同领域流程和双向原生交接亦PASS，但末尾要求真实OS前台的启动切换仍未通过：对自有目标窗口临时AttachThreadInput的新尝试仍得到明确的前台归属拒绝。已删除这一未成功的实验改动，保留7d51448中已交付的DPI／前台／遮挡／归属检查，不让测试绕过真实输入。整条扩展命令继续失败，原始日志在cookie-export-team-final.log；owner宿主交互会话／操作者，释放条件是该自有测试窗口获得真实前台后重新验证此单一步骤。它不否定本次独立的Cookie导入／导出验收，也不被作为“已解除的阻塞”。

清理以当前entry和明确归属为准：本节4个中间JS／CSS已实际删除8915419B，连同§34的9个共13文件／29643615B。本轮新Cookie／团队／私有文件／Linux会话根均0，自有Agent／桌面／浏览器／PG／对话框均退出；真实用户环境与运行中的已安装Fury保持原样。当前产物／最小成功与失败证据／复用缓存／必要回滚包保留；历史宿主拒删对象没有再试。

EW原26项仍为12已验证／EW05、EW06、EW07、EW21部分4／待办10。EW06、EW07的Chromium产品链路已验证；Firefox完整分区来源和确定性恢复不冲销。就绪执行顺序为EW08管理旅程的已支持分支、EW11精确站点清理计划／执行器，再推进EW12／EW13各核HTTP缓存隔离资格验证与EW14清理反馈；EW22–26的整体接口、完整回归／平台／清理／安装交付保留原前置条件。原PM03／PM12／PM14外部验收与AG17保持不变，公开HTTP权限没有因桌面导出而扩大。

## 36. EW11／EW14 精确站点数据清理实施合同（2026-12-06）

沿现有网站与数据对话框、同一环境操作租约／取消／加密回执和当前团队权限实施，不新增调度器。先资格验证Chromium的完整Cookie键及明确first-party storage key下LocalStorage／IndexedDB／CacheStorage。每个类型独立读取、预览、执行与读回；HTTP网络缓存、Service Worker、历史、Firefox未证实的类型保留未完成，不将协议成功回执或“不支持”提示冒称完成。

目标必须是明确HTTP(S) origin，包含协议与端口；不接受路径、凭据、查询、片段、公共后缀或模糊字符串。Cookie默认仅目标主机未分区记录；共享父域与本schemeful site的第三方分区须分别显式选择并显示范围，不丢完整分区身份。Cookie按精确键清理，网页存储按所确认的first-party storage key处理，不调用全环境缓存清理。其他来源、不同端口和第三方partition的存储必须通过真实A／B／C夹具证明保留。

只读计划以HMAC绑定环境／操作者／内核／目标／类型／选项／观测修订和10分钟期限，只返回计数及能力，不返回值或站点数据正文。确认在所有本地校验与当前权限核对后执行，逐类型及Cookie批次之间可取消；已派发步骤等真实读回，剩余步骤不继续。重复请求不重放删除，结果未知必须重读，不提供假撤销或虚构字节数。活跃目标页面默认保留，显示可能重建数据；本轮不隐式关闭任何目标或其他页面。

界面通过网站origin入口或同面板明确输入目标，选择类型→生成计划→准确范围风险确认→真实分类回执→重新检测。无权限、环境需正常诊断启动、不兼容、空、加载、取消、部分完成、过期和权限变化都有本地化原因；使用现有视觉变量、焦点和原生900×560／明暗／键盘验证。真实删除只对任务自有夹具执行，当前用户环境／系统代理／现有网页不变。

### 36.1 已验收的 Cookie／LocalStorage 清理闭环与剩余类型

现有`profile.cookies.manage`／`manage_cookies`增加site_plan／site_apply，复用同一环境操作锁、当前租约、取消与加密请求回执。Server的SiteData操作只要求View＋Launch＋ManageSiteData，不以ExportCookies冒充清理权；内部核对完整Cookie键与LocalStorage值只参与集合修订，不向预览／日志返回正文。HMAC绑定操作者、环境、内核、原始输入、完整观察修订与10分钟期限；改目标／类型／选项、过期、撤权、页面或数据变化均需重新预览。重复请求不重放删除。

本节实际完成的类型严格为Chromium158的Cookie与第一方LocalStorage。Cookie默认精确主机未分区键；共享父域和本schemeful site所属第三方CHIPS分开勾选。LocalStorage由默认浏览器上下文中目标origin的真实顶层页面取得storage key，必须与预期第一方键一致；`DOMStorage.clear`仅处理该键，不调用全局清理，也不打开／跳转／关闭用户网页。缺少目标页时整份选中计划不可执行，用户可明确取消LocalStorage只清Cookie。Cookie逐记录、存储写入前重新核对权限与修订，取消保留已确认结果；失败／新数据／其他Cookie变化均停止后续步骤并报告真实剩余／未派发数，不提供假撤销。

原网站与数据面板增加同一清理旅程，网站列表中的每个明确origin可直接带入目标。先预览计数、确认不可撤销风险，再提交；结果按类型列出清理前与读回剩余。重检只读取，不自动再次删除；失联／未知结果不能显示全绿。当前界面明确说明HTTP缓存、IndexedDB、CacheStorage、Service Worker和历史尚不包含在本次清理内，没有用“不支持”关闭这些原任务。

证据分层：

- `python tools/verify-site-data.py --agent target/debug/fury-agent.exe --core <现有158> --desktop target/debug/fury-desktop.exe`退出0。实际A／B／C、同主机另一端口、实际OOPIF第三方存储分区均参与断言；默认精确Cookie、显式共享父域／CHIPS、修改后零写入、重复请求拒绝和所有原页面保留PASS。独立页面读取目标为空、其他来源及第三方partition保留原值；不是只验证浏览器仍存活。原生1280×800／900×560的预览、确认、修改拦截、清理、重检、重开清目标、明暗／键盘／无横向溢出PASS。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <现有158> --cookie-lifecycle`退出0。实际PG／RLS／当前租约、仅导出权拒绝、仅管理权可预览与清理但不可读取Cookie正文、撤权后旧计划拒绝、独立浏览器读回PASS；真实Tauri团队传输、原加密会话、组／顺序／体检与原Cookie导入导出回归保留。
- Linux使用原`verify-focus.py`的私有X11／WM／DBus／keyring，新增`--site-data`直接调用同一验证器，不复制运行环境。实际Linux158的上述隔离矩阵、GTK／WebKit常规控件、原生键盘填写目标、未确认禁用、修改拦截、确认清理、独立Cookie／LocalStorage读回、其他站点与原页保留和只读重检PASS。截图site-data-linux-preview／result已目检，显示真实1→0分类结果。它不关闭原PM14的WSLg人工输入观察。
- `node tools/verify-cookie-panel.mjs`退出0：真实React组件＋合成传输覆盖管理权／导出权分离、缺页面恢复、不可撤销确认、取消的部分结果、重检只读、撤权和迟回执隔离；原CRUD／导入／导出／网站／草稿／主题／键盘回归保留。合成传输与前述真实浏览器／原生证据分别记载。
- `cargo test --locked -p fury-agent -p fury-platform -p fury-shared -p fury-server -p fury-desktop --features tauri/custom-protocol -- --nocapture`最终默认并发退出0：Agent524／Desktop62／Platform18／Server69／Shared153，共826通过，2项既有忽略。首次全量的路径断言失败保留在site-data-regression.log；三个读取进程环境变量的路径测试原未持有既有`crate::ENV`锁，撞上其他测试切换FURY_HOME。现补齐同一锁，原同根断言与默认并发均保留，不以串行或忽略测试掩盖。新模块rustfmt、Python F／E9、JS语法、diff检查及已匹配前端TypeScript／Vite构建通过；原大bundle提示保留。

验证器修正与产品行为分开：Windows修改拦截后按钮按产品合同变为“重新检测当前数据”，旧定位器仍查“预览”导致超时，现识别实际两种状态。Linux HTML输入没有GTK EditableText接口，改复用现有原生X11键盘与实际文本读回；GTK的动态status分组未向AT-SPI暴露独立计数节点，原失败截图却显示正确1条预览。最终通过真实确认／结果控件、截图目检和独立浏览器读回核对，不伪造DOM或放弃隔离断言。相关原始失败日志／截图保留。

Windows Agent／release／侧车均ab751856d26c0150，Desktop e585ef6e9d3e1825，Server a5c6197bd708646d；前端index-ZaxVFJ-D.js／index-OfN13rql.css。Linux Agent／侧车均33d2ffc7e0a334bd，Desktop68aad313c6393eb1；复用已安装Rust1.100.0与原构建缓存，最初误用默认1.92的拒绝记录保留，未修改系统默认工具链。产品运行构建完成后的新增paths.rs改动仅在`cfg(test)`内，不改变上述运行行为。完整摘要与当前源码摘要见dist-win/site-data-artifacts.json，实际日志沿同目录site-data-*。

已删除测试中未使用的网络失败收集、请求列表和前台／生命周期调试调用；没有保留第二套清理器。当前entry无引用且确属本任务前序构建的旧JS／CSS两文件已原生删除3046666B，当前entry与资源仍存在。新测试Agent／桌面／浏览器／PG／对话框／Linux会话及临时根均退出回收；历史宿主拒删对象、复用缓存、原数据和必要回滚包不动。未安装到真实用户目录、未改变系统代理／真实环境或公开HTTP权限。

原26项现为12已验／7部分／7待办：EW08、EW11、EW14记录本节已支持分支，完整Firefox分区、IndexedDB／CacheStorage集成、两核HTTP缓存和整体平台／安装验收不冲销。后续可执行前沿是EW11的IndexedDB／CacheStorage稳定内容修订与精确键集成，再资格验证EW12／EW13的单站点HTTP缓存；EW22–26沿原依赖完成。同一源码片按既有main→origin/custom/main交付，不以片段同步关闭EW26整体安装。

### 36.2 IndexedDB／CacheStorage 扩展实施合同

原位扩展同一清理执行器和面板。两项默认不勾选，IndexedDB以数据库、CacheStorage以缓存组计数，明确后者不是HTTP网络缓存。独立类型使用同一第一方storage key／原页面校验／操作者签名／当前权限与取消栅栏；缺页、读取忙、过大或存在未证实的数据类型时不生成可执行的完整计划，不截断或忽略后标为已清空。

修订不能只依赖条数或占用量：IndexedDB须含schema／记录键值的稳定内容摘要，CacheStorage须含请求／响应元数据和正文摘要。读取不得调用页面覆盖的函数；隔离世界内只读事务，新增／升级数据库的竞态必须中止，预览不得留下新库。协议对象／事务／数据库连接／附着会话须在成功、失败、超限、超时后释放；只返回计数，不返回键名、请求地址、值或正文。清理前重读并比对，逐类型清理后真实读回；页面重建数据、阻塞或读回失败显示实际状态，不提供自动重试。

验收沿现有真实Windows／Linux158及原生团队旅程：A／B／C、同主机不同端口和实际OOPIF第三方分区都预置数据库与离线缓存，清A后其他来源／分区原值和网页保留；同条数同长度的值或正文变更使旧计划零写入失效；schema变化、取消／撤权／重放与缺页／超限／忙态有明确结果；只清一种类型不改另外几种。HTTP缓存、Firefox完整能力及整体安装仍沿原任务保留。

### 36.3 IndexedDB／CacheStorage 已验收分支与证据

同一`site_plan`／`site_apply`原位扩展独立存储类型，删除原Local专用接口与重复执行分支，以Storage＋Kind承接LocalStorage／IndexedDB／CacheStorage。三者各自读取／复核／派发／读回，Cookie原精确键逻辑不变；存储类型未选中时不读取该类型，纯存储操作不额外读取Cookie集合。后续类型受当前权限、取消和已完成结果保护；协议写入报错即使读回为空也仍需核对，不误报全绿。新增可取消的只读计划在每类型之前和全部读取之后重核当前权限，IPC返回前也重核只读权，避免长读取期间撤权仍返回计划。

IndexedDB在准确顶层页的隔离世界运行编译进Agent的唯一脚本，只读事务覆盖schema／键／结构化值，按稳定类型编码区分循环、二进制、Blob、Map／Set、Date、BigInt等；未知类型／过深／过大拒绝，不调用页面覆盖的方法。额外获取真实条数／key generator，捕获删除后重开及并发结构变化；open遇upgradeneeded立即abort，预览不建立新库。脚本5秒期限，finally中止事务／关闭连接，迟到的open也关闭；协议读取8秒期限后仍走detach。上限64库、每库256store、总10000记录／10MiB，超限不截断冒充全部。

CacheStorage直接用目标storage key的协议，100条分页读取缓存请求／响应元数据及正文摘要，总10000响应／10MiB。摘要含缓存名和完整条目，缓存组计数不冒称响应条数或字节数。清理前两次复核签名观察，`Storage.clearDataForStorageKey`仅传本次选择的一个类型，所有原页面保留；HTTP网络缓存未被当作CacheStorage开放。界面复用原选择／预览／分类结果，新增类型默认不选，按“数据库／缓存组”准确标单位，忙／超限／不完整类型说明不会标绿。

验收：

- `python tools/verify-site-data.py --agent target/release/fury-agent.exe --core <既有Windows158> --desktop target/debug/fury-desktop.exe`最终退出0，site-storage-native-fixed.log。真实Windows A／B／C、另一端口和OOPIF均种入复杂数据库／离线响应，旧计划被同条数同长度的数据库值／缓存正文变化拦截；清A后其他来源与分区原值保留，单清数据库保留离线缓存、单清缓存保留其他类型。页面覆盖indexedDB不能篡改隔离读取；空计划零新建、11MiB库／缓存拒绝、升级等待显示忙、取消长预览确认后不返回计划、等待释放后无残留句柄、106响应分页清理均PASS。
- 同命令1280／900真实WebView控件选择四类型、预览、变化拦截、不可撤销确认、独立浏览器逐类型0结果、其他站点全部既有数据库保留、重检只读、明暗／键盘／无横向溢出PASS。之前测试把其他站点数据库数硬写成1，实际保留了上一步真实夹具的另一库；改为读取该站点清理前基线再做完整比较，不删该库或放宽“保持不变”断言。结果截图site-storage-native-result-1280／900已目检。
- Linux同一`verify-focus.py --site-data`、最终Agent和原私有X11环境退出0，site-storage-linux-native-scroll.log；相同真实浏览器隔离／内容变化／超限／取消矩阵PASS，实际GTK输入／复合标签勾选、滚动到确认和重检、四类型清理与独立读回PASS。原精确名称只匹配不到包含说明的复合checkbox，原只找SHOWING的按钮在滚动后看不见；验证器现按实际标签前缀识别，再原生滚动，不修改DOM或产品。Linux截图目检显示实际逐类型1→0，未替代PM14的WSLg观察。
- `python tools/verify-profile-metadata-team.py --server target/debug/fury-server.exe --agent target/release/fury-agent.exe --desktop target/debug/fury-desktop.exe --core <既有158> --cookie-lifecycle`最终退出0。真实PG／租约下仅管理权预览复杂数据库／缓存，撤权旧计划零写入，恢复权限后真实清理与浏览器读回；原Cookie／组／顺序／加密交接与Tauri回归全部PASS。初始深层测试目录的IndexedDB Blob写入UnknownError保留；只缩短任务自有ca/m／ca/o目录后相同复杂内容和原断言通过。该证据针对测试路径，不更改真实用户数据路径，不宣称修复所有Windows长路径问题；一次性调试日志收集已删除。
- 五包默认并发回归先完整通过828项；最终仅Agent增加返回前权限核验与对应测试后，重跑整个Agent527通过／2既有忽略。其他包源码和输入未变，复用Desktop62／Platform18／Server69／Shared153，最终组合829通过。`node tools/verify-cookie-panel.mjs`真实React＋合成传输的新增类型选择／计数、权限、取消部分结果、重检及迟回执隔离PASS，不替代前述真实证据；TypeScript／Vite、rustfmt、Python F／E9、JS语法及diff检查通过，大bundle提示保留。

最终测试Windows Agent／侧车6613a9cc5c5bd048、Desktop fdb8f456400a6f7a、Server a5c6197bd708646d；Linux Agent／侧车310dc3f565c7edeb、Desktop5bbb366f4985141e。前端index-DjaofxbA.js／index-OfN13rql.css；源码及产物完整摘要在dist-win/site-storage-artifacts.json。当前源码只保留一份存储领域／协议实现和内置IDB读取脚本，旧Local专用符号无活跃引用。中间MBthbXdj与上轮ZaxVFJ-D两个JS实际删除5900472B，当前资源、缓存和回滚／最小证据保留，新测试临时根和进程已退出回收；无用户目录安装、系统代理或真实数据修改。

本节关闭IndexedDB／CacheStorage的Chromium158 Windows／Linux产品子任务。原26总数仍12已验／7部分／7待办，EW11／EW14仍等待Firefox和HTTP缓存分支，原统计不因增加类型而改成整体已完成。接续前沿为EW12单站点HTTP缓存资格验证与内置助手集成，再推进EW13和统一API等原任务。

## 37. EW12 HTTP 网络缓存实施合同

真实Chromium158已通过MV3 browsingData.removeCache({origins:[精确origin]})最小探针，A重新请求而B／C／同可注册域其他主机／同主机另一端口保持命中；新renderer复测，原网页保留。该结果不替代第三方网络缓存分区、双平台、权限与内置助手生产集成。公开项目搜索未返回可直接覆盖本合同的实现，沿已批准最小内置助手路线，不引入外部服务或依赖。

助手只含browsingData权限、无content script／host permissions／web-accessible资源／网页消息入口；源码编译入Agent，固定公钥身份，内容寻址存放于本地支持缓存，运行前核对准确文件内容，禁止以用户安装的同名扩展替代。Gecko不加载助手。由现有环境锁、当前ManageSiteData权限和签名计划控制；原Cookie删除不走browsingData，不开放浏览器完整调试权。

网络缓存缺少非侵入式逐站点枚举接口，预览及结果不伪造条数／字节数／“已读回清空”；只显示范围与清理请求完成状态，实际隔离能力由测试站点请求计数验证。用户正常加载站点的结果不被后台主动导航／fetch代替。未安装助手的已运行环境明确提示正常重开，不自动关闭；超时或回执不完整为需核对，不重复请求、不全环境回退。仍须保留同主机另一端口、其他主机和实际第三方partition的命中观察；若上游接口比合同更宽，保留缺口而非静默扩大范围。

### 37.1 实际第三方分区反例：候选扩展尚未满足完整隔离

在同一验证器新增`--http-cache-qualify`，使用已有extensions.install／真实管理启动器装入仅任务夹具的MV3 worker，并按实际安装ID精确连接，不装到真实环境。测试HTTP响应明确可缓存，服务端逐来源计数；先验证重复请求保持命中，再清A并用新renderer复测。初始A／B／C以及扩展的同可注册域兄弟主机、同主机另一端口均通过：A增1，其他增0，所有原页保留。Windows／Linux158均实测，不把文档宣称当行为证明。

补入A嵌在B中的真实OOPIF，以实际storage key确认第三方上下文并单独暖缓存后，完整合同失败：Windows和Linux的A资源请求增量都是2，B／C／兄弟主机／另一端口仍0。预期1代表只清A第一方；实际2说明同一资源在另一顶层站点的缓存也被删除。原生缓存回执成功不证明“第三方分区保留”。严格命令保留失败，未把断言改成2、未移除OOPIF，初始不完整PASS与加强后的FAIL分别保存在site-http-cache-qualification／extended／linux与site-http-cache-partition／linux-partition日志。

对应官方158.0.8127.89源码：`services/network/public/mojom/network_context.mojom:1190`的ClearHttpCache仅时间和ClearDataFilter；`services/network/http_cache_data_remover.cc:43`用origins／domains构建URL matcher。已读取原始版本源码的相关片段保存在site-http-cache-source.log；后续补充请求遇RemoteDisconnected，未以无限重试或未读到的源码断言补齐证据。现有官方接口与实测均不证明有第一方分区过滤，CDP的全局clearBrowserCache也不是精确替代。

该结果不进入产品默认清理，也不将HTTP缓存作为已完成选项。EW12由未开始改记资格验证部分完成，仍缺第三方分区隔离及可信助手生产集成；EW原26现在12已验／8部分／6待办，其他任务定义和总数不变。已向用户提出明确取舍：保留原严格分区隔离并补当前内核接口，或允许用户单独明确选择“同一来源的全部缓存分区”；未答前保留原合同，不扩大删除范围。对应维护者负责后续内核过滤／精确消息和包身份实现，用户只需决定是否修订这条范围。

本阶段仅新增可重复资格验证、私有X11入口和上述证据，无新产品API、自动扩展或用户安装改动。所有失败／成功测试均走原finally回收，Windows／Linux新临时根为0，历史拒删数据和复用236GB内核构建镜像保留；未挂载或复制新源码／构建环境。


### 37.2 第一方网络缓存内核补丁与编译证据（2026-12-08）

EW12 仍为部分完成，原严格第三方分区保留标准不变。新增现有补丁系列中的
`core/patches/0201-first-party-http-cache.patch`，只有明确的
`browsingData.removeCache({origins:[origin], firstPartyOnly:true})` 才走第一方路径。
参数要求 HTTP(S) origins、仅 cache 和普通网站范围；不改默认 removeCache、
Cookie、其他站点数据或现有网页。校验缓存键里的顶层与 frame 的 schemeful site
均与资源所属站点一致；未知格式、共享／未分区／其他网络隔离分区保留。
第一方请求不清全分区 QUIC 状态和 No-Vary-Search 映射，也不走宽范围逻辑失效。

实际使用既有 ext4 构建镜像，Chromium 158.0.8127.89、源码 HEAD `1de57fa…`，
未克隆／复制源码。139 个动作编译通过四个生产对象（extension API、conditional
cache helper、cache remover、network context）；最终 42 个动作重新编译严格键格式
过滤及实际缓存分区回归测试对象；扩展独立完成回执再经 132 个动作编译通过。日志为 `dist-win/site-http-cache-kernel-build.log` 和
`site-http-cache-kernel-tests-build.log`、`site-http-cache-extension-build.log`。这是编译证据，不是测试二进制执行或
新版内核缓存隔离成功的证明。10 个源码文件已精确反向恢复，补丁重新 apply
检查通过，临时挂载释放，兼容编译缓存保留。

现有 Windows 内核实际拒绝 `firstPartyOnly` 未知参数，未执行删除，反例在
`site-http-cache-first-party-windows-red.log`；原 delta2 对 delta1 的反例亦保留。
完整 chrome 预检需要 15,964 个构建动作，不再按小增量估计。仍需维护侧完成
完整内核构建、Windows/Linux 原分区请求计数验收、可信助手身份／权限／消息／
打包与产品清理面板集成。当前安装及产品选项没有因此开放 HTTP 网络缓存，
EW12／EW13／EW14／EW23–26 原验收和总数不变；不向用户索取内核实现方案。

### 37.3 内置助手前置：扩展包损坏与更新失败恢复

受控助手继续沿原扩展安装服务；安装基础必须先消除损坏包导致 Agent 崩溃、
验证失败先删旧版本两类风险。原位复用已锁定的 ZIP 库替换手写解析，不加依赖；
统一 CRX／ZIP／目录的解压数量与大小边界，校验 CRC、路径和条目类型。
CRX 与 staged 发布共用同盘候选目录，候选完整验证后才替换；发布失败恢复旧目录，
回滚本身失败则保留唯一原件并明确报错，不删除回滚数据。正常／失败／重复安装后
候选目录退出回收，保留扩展 ID 与原 chrome.storage，不把失败导入当成功。
验收使用损坏偏移、CRC、缺失／无效 manifest、解压超限、复制／发布失败和成功更新，
并由隔离真实 Agent／浏览器读回已安装版本与原存储。该基础修复不关闭 EW12 的
缓存隔离、助手权限／消息／生产集成，也不放开尚未验收的 Firefox 扩展。

本分支已完成：`cargo test --locked --workspace -j1 -- --nocapture`实际936通过、
0失败、2项既有忽略；原扩展18项增至26项，覆盖损坏偏移不panic、CRC、大小边界、
manifest错误、复制失败、发布失败回滚、staged身份变化和失败退出回收。原始2项
更新失败和偏移panic红证据在extension-update-{red,offset-red}.log，未降低断言。

Windows／Linux实际158的`verify-extension-install.py`各验证16次ZIP／CRX拒绝，
同一Agent存活、原manifest／worker和实际chrome.storage保留；CRX、ZIP、目录正常
升级保留ID与存储，旧资源删除；运行中安装／移除零写入、批量只更新关闭成员。
前端入口的同一面板改为禁用运行中的变更，全部15种界面语言同步说明。
进一步真实复现“打开面板后外部启动”仍可点的旧快照缺陷；App现读取当前环境列表，
Windows真实WebView与Linux真实GTK在1280／900、明暗主题、普通启动／停止和外部
启动／停止时，面板不重开也能恢复准确状态。Windows另验键盘文件选择、损坏导入
后原文件读回、正常导入实际版本4；Linux实际浏览器版本与存储独立读回，截图目检。
对应日志extension-update-{windows,linux}-{runtime,native}.log；前端入口
index-BYLYdX5z.js，类型／Vite构建、Python F/E9、JS语法和diff检查通过，原大包提示保留。

原手写ZIP的11处不受界限索引已归零，复用原锁定zip9.5.0，无新依赖；13处手工测试
根删除与两处重复staging清理改由同一TempDir所有权回收，成功／失败均不遗留新根。
原unused Duration删除。退出消费者后实际删除本轮过渡JS3026422B及bytecode21190B；
历史宿主保护对象、可复用缓存、当前产物和回滚数据保留。本分支为源码／隔离产物，
未安装到用户目录、未改变系统代理或真实环境；父EW12和原总数保持未完成。

完整内核构建的旧6并发在1385/3137因生成头文件Input/output error失败；原wrapper
已反向恢复补丁并释放挂载。原镜像`e2fsck -fn`退出0，失败头文件重新挂只读后可读，
SHA08d25102…；不因该暂态读错重建镜像或重拉源码。现复用同一原镜像／缓存，以
`timeout7200 ninja -j3 -l4 chrome`继续，成功后自动执行原严格第三方partition验收，
最终精确反向补丁／卸载。原失败日志site-http-cache-full-linux-io-red.log保留；
当前活动所有者和执行句柄由STATE记录，不以活动进度冒充运行通过。

最终同范围补证：zip9.5.0的按名称索引会折叠完全同名的中央目录条目，因此仅循环
`archive.len()`还不足以兑现“重复路径拒绝”。新增原断言先真实失败，再调用同一库
`validate_header_consistency`，在任何文件写入之前核对中央目录／本地头、重名和
范围一致；不恢复手写解析。原CRC测试同时覆盖完全同名条目及本地／中央头名称不符。
最终Agent611通过／2既有忽略，复用未变的其余325项得到936通过；Linux扩展26项和
TempDir4项通过。两平台真实坏包矩阵各扩为20次，均保留旧扩展与存储；原生流程增加
正常退出管理器后显式重开同一隔离Agent，再由真实浏览器核对扩展版本及存储持久化。
正常壳退出允许空闲Agent随之退出，验证器不再与其末环境关闭通知竞速，不改产品退出逻辑。
源码／产物与证据摘要沿既有dist-win/extension-update-artifacts.json更新，父任务和总数不变。

### 37.4 受控网络缓存助手的产品接入合同

复用原清理计划／权限／取消／回执，不建第二执行器。助手源码随Agent，固定公钥ID，
只含browsingData权限；包按内容摘要存入既有数据根的support目录，发布前及调用前
核对完整文件集合、原字节和非链接属性。拒绝用户扩展占用内置ID，旧运行环境没有
正确助手时提示正常重开，不静默装到正在运行的环境。

原生CDP从同一默认浏览器上下文的既有顶层标签启动准确扩展scope的worker，再按
完整扩展URL附着；不新建／导航／关闭业务标签，不启用Runtime，不开放网页消息入口。
成功、失败、取消均detach；唤醒和读取可重复，删除不自动重试。能力通过只读
browsingData.settings中的明确版本标记读取；标记缺失／错误／旧核一律未支持，
不调用删除方法猜测能力。0201在原全内核构建所有者结束、源码恢复后才加入只读
能力标记并增量编译，不破坏运行中的反向恢复。

清理面板在原类型中单列“HTTP网络缓存”，默认不选，与离线CacheStorage区分。
预览签名绑定准确origin、当前浏览器实例和助手版本，不返回虚构条数／大小；
执行前再次核对当前权限、实例和助手能力。成功只说明“清理请求已完成”，不冒称
逐项数据读回；其他类型仍保持实际数量读回。超时／回执不完整为需核对，取消后
未派发的类型保持未发送。Firefox保留未开放，不改其存储或Cookie权限。

验收覆盖包篡改／符号链接／身份冲突、旧内核零删除、实际worker停止后唤醒、
同一运行实例的计划校验／跨重启失效、权限／撤销／取消／重复请求，以及真实
缓存A清理、B／C／兄弟主机／其他端口和第三方partition命中保留。先验收已完成
内核资格的系统分支，原Windows／Linux双平台和EW12父项仍须各自真实通过。

### 37.5 Linux网络缓存产品闭环与旧核保护完成（2026-12-08）

本节关闭EW12的Linux158严格隔离／受控助手／本地清理面板分支，不关闭原EW12
双平台父项。复用236GB原ext4镜像和已有缓存，完整chrome真实构建成功，原
`--http-cache-qualify`严格命中矩阵PASS；A实际请求增1，B／C／同站兄弟主机／
另一端口增0，真实OOPIF第三方分区保留，所有原网页仍在。随后只读能力标记
真实203动作增量构建成功；0201过滤逻辑未变，补丁格式归一化并重新apply-check。
生产二进制SHA38b2a21e64a23c2f03cc5b44712daa2bd6b31a24b2349d4f30f6ddc4860cf708，
保留在原构建缓存，未复制新源码／内核树，未安装到真实用户内核目录。

Agent内置唯一助手，仅browsingData权限、固定公钥ID、源码字节／完整目录集合核验；
CRX／ZIP／复制入口保留此ID，篡改或链接拒绝且不自动覆盖原文件。不存在网页消息
入口／host权限／content script。支持仅由只读settings明确标记判定，旧核不做试删。
新`site_capabilities`是现有站点管理权限下的只读动作，关闭环境不启动；原
site_plan／site_apply共用签名、权限、取消与加密回执，HTTP类型默认不选。网络缓存
结果只返回submitted及null数量，不冒充“已读回清空”；重检不重复写入，原Cookie、
LocalStorage、IndexedDB和CacheStorage继续真实逐项读回，Firefox未借此增加权限。

实际Linux新内核通过Agent签名预览／未确认拒绝／包篡改后旧计划拒绝／恢复源码
后原范围执行／同请求不重放。真实等待MV3 worker自然休眠，再由准确scope唤醒，
Agent附着会话已释放，不导航／新增／关闭业务标签。原GTK/WebKit清理面板的普通
来源输入／类型选择／预览／确认／实际A重新请求及其他来源缓存保留／只读重检
PASS；截图900／1280核对。Windows旧158与Linux旧158原生／真实浏览器均明确
显示未支持，所有缓存增量为0，其他清理项可用。Windows1280／900、明暗主题、键盘
和原存储变化拦截／清理读回PASS。真实React的supported／unsupported、显式确认、
submitted／null显示与权限迟回执隔离PASS；合成传输证据与上述真实旅程分别记载。

最终全仓942通过／0失败／2项既有忽略；Linux4项助手包＋3项领域测试通过。
最后仅保留身份测试补充了实际staged安装保留ID的拒绝断言，生产代码未变，Windows
聚焦助手3项通过。当前TypeScript／Vite、rustfmt、Python F/E9、JS语法、diff检查通过，
大包提示保留。真实团队PG／当前租约／权限撤销／Cookie与离线存储／原生传输、
Firefox159存储变化／导航／分区／正常重开回归PASS。最初团队422来自2026-12-06
旧Server二进制不认识已交付嵌套组字段；重新构建当前源码后原断言通过，不改服务
合同、不放宽测试、不部署真实团队服务。

原红证据保留：worker唤醒需要当前CDP ServiceWorker域可用；能力通道从Target
getTargetInfo的连接级编号改成同运行端点摘要，修复跨连接计划误失效，不泄漏URL。
原生缓存夹具原page()会在最初附着上禁缓存，另附着中只改一次不足以恢复缓存；现
同时将原任务自有附着及原生验证附着设回真实缓存模式，再保留相同的先命中／
后精确重新请求断言。新loop挂载冷484MB内核偶遇原2秒version探针超时，实际
`chrome --version`预读后同断言通过；未伪造版本或放宽产品超时，不将此当普通安装
冷启动已修复。全部原失败日志在同一site-http-cache-*目录，最小源码／产物／运行
身份沿dist-win/site-http-cache-helper-artifacts.json。

原始PM14／EW26／AG17总量及互斥状态不变；维护侧剩余是Windows打补丁的完整
内核构建和同一隔离／产品原生矩阵，以及原授权打包／升级回滚／安装验收。已验证
Linux源码／产物不等于当前Windows安装支持，FirefoxHTTP缓存与原其他缺口仍开放。
新fixture／PG／Agent／浏览器／私有会话均退出回收，源码精确恢复、挂载释放；
仅保留兼容缓存、最小证据与回滚，不动用户数据和系统代理。

## 38. Firefox 第一方存储独立适配合同

沿同一清理领域推进Camoufox159的LocalStorage／IndexedDB／CacheStorage，不借此放开来源不完整的Cookie删除／HTTP网络缓存。仅准确origin、default userContext中的真实顶层页面；其他容器、子frame和嵌入第三方分区排除且实测保留。每次开始／结束核对页面origin、context和当前权限；页面导航／重建使旧计划失效，不由URL字符串选择错误容器。

复用既有BiDi Client、独立sandbox、HMAC计划／环境锁／取消／加密回执与现有IDB稳定编码；不另建服务或扩展。预览完整读取与内容修订，清理前重读比较，写入只使用沙箱内所选来源的原生存储接口，单类型完成后读回。IndexedDB活动连接阻塞时停止并给出需核对／未完成，不关闭用户页面；超时和清理失败不自动重试、无全环境回退。脚本不调用网页覆盖的函数，句柄／事务／协议会话在正常、异常、取消和超限后释放。

先以真实Windows／Linux159验证协议和隔离能力，再集成产品。测试含A／B／C、另一端口、同来源另一容器、真实嵌入第三方、同条数内容变化、超限／阻塞／取消／撤权／重复请求、原页保留和正常重开读回。界面明确尚未开放Cookie和HTTP缓存，只允许已验证存储；默认不将未知项作为通过，现有Chromium行为和原所有任务总数保持。

### 38.1 第一方存储闭环、退出持久化修复与已验证边界

LocalStorage／IndexedDB已经接入原清理计划／执行／读回服务，不另留一套执行器。每次BiDi会话重新读取default userContext的真实顶层页面，并绑定来源、页面代际和稳定内容；旧会话context ID不跨连接复用。其他容器、端口及第三方frame排除，导航、内容变化和浏览器重开均使旧计划失效。

共享IndexedDB读取脚本原位修正跨内核对象识别和二进制编码：Firefox沙箱的跨域包装会让`instanceof`及直接字节数组读取失真；使用原生结构化复制、真实类型标签、Map／Set原生遍历和字节数组原生Base64。新增File及DataView回归，修复File标签被误归为未知对象的问题；相同长度的文件元数据或DataView内容变化都会拒绝旧计划。没有引入第二份Gecko专用IndexedDB编码。

Linux重开测试最初确实失败：当场读回为零，正常停止／重启后`fixture`旧值恢复。定位到共享停止循环在`browser.close`已成功后，仍于第一次等待轮次发送SIGHUP；该信号对Chromium是正常退出，对Firefox会打断存储落盘。现仅在协议关闭失败时走原OS重试，保留原10秒有界等待和未落盘终止告警；没有增加睡眠、直接改数据库或降低持久化断言。相同真实Linux159用例修复后通过，Windows双核及团队加密关闭回归通过。

实际验证（源摘要／产物身份见`dist-win/site-gecko-storage-artifacts.json`，日志同前缀）：
- `python tools/verify-site-data.py --agent target/release/fury-agent.exe --core <既有Windows158> --gecko-root <已验证159> --desktop target/debug/fury-desktop.exe`：真实A／B／C、不同端口、同来源另一容器、第三方分区原值保留；签名计划／同长度变更拒绝、导航拒绝、11MiB限制、空读零新建、升级阻塞、预览取消与句柄释放、正常重开后目标仍为空全部通过。真实1280／900、明暗、键盘、原页保留和独立浏览器读回通过。
- 同一验证器在Linux原生Agent／159／GTK中通过上述矩阵和正常重开；沿已有`verify-focus.py --site-data --gecko-archive <已缓存Linux159> --window-manager <已有私有WM>`入口，独立X11／DBus／keyring退出回收。最终LinuxDesktop构建先于该次原生界面启动完成，不用WSLg观察替代原PM14手工输入验收。
- 不带Gecko参数的Windows／Linux158原生清理回归通过，包含真实复杂数据库、离线响应、106条响应分页、页面覆盖隔离、不同来源／第三方分区保留。`verify-cookie-lifecycle.py`在Windows双核通过临时启动／已有环境复用、普通与headless关闭重开Cookie保留、取消、失败、池内独占和精确管理边界。
- `verify-profile-metadata-team.py --cookie-lifecycle --gecko-root <159> --desktop <最终WindowsDesktop>`通过真实PG／RLS／当前租约、仅管理权／撤权、站点清理和Cookie导入导出、Tauri／加密交接回归。Firefox团队环境仍在创建浏览器与用户数据前返回`core.teamUnsupported`；该限制也已真实验证，不能写成Firefox团队清理已支持。

明确保留的缺口：Firefox的CacheStorage缺少已验证、不会在竞态中创建缺失缓存的读取接口；自增IndexedDB对象仓库缺少完整key-generator状态；遇到这些情况不派发删除，分别显示受限／待核对。Firefox Cookie完整分区来源、HTTP网络缓存和团队安全能力仍未放开。EW13由待办转为部分完成；EW原26项为12已验／9部分／5待办，EW11／EW14的整体两核验收不冲销；PM原14仍11已验／3部分，AG原17仍17待办。

5处旧IPC测试的临时数据库生命周期同时原位修复：改用既有TempDir、等待SQLx关闭、恢复原FURY_HOME、异步回收后断言目录不存在，不再用PID固定目录和忽略删除错误。IPC聚焦11项连续两次通过，最终Agent528通过／2项既有忽略；未变的Desktop62／Platform18／Server69／Shared153复用原完整回归证据，合计830通过。5类新目录均无残留；确认退出且仅含测试SQLite的15个旧根及无引用旧入口DjaofxbA原生实际删除8530071字节。测试专用收尾不改变上述生产构建；前端当前入口为DbNb6g9W／OfN13rql，原失败证据、兼容缓存和必要回滚保留。没有更新已安装Fury、关闭真实用户环境、迁移真实库或修改系统代理。后续仍沿EW12／EW13的精确缓存资格、EW05–08的完整Firefox分区、EW21确定性恢复与EW22同领域HTTP适配推进，不以本子任务通过关闭整体。

### 38.2 EW13 自增 IndexedDB 的只读生成器元数据补齐

固定159在隔离真实Windows内核中连续40次提交“自动分配键后删除记录”，网页记录
始终为空，原生SQLite的object_store.auto_increment仍逐次反映下一键值。沿现有只读
历史读取的WAL事务方式，仅补充浏览器脚本未暴露的生成器状态，不从磁盘读取记录值。

实施范围为当前运行环境准确origin的default存储目录、固定原生数据库／store元数据；
不扫描其他来源或容器。连接必须只读、query_only、关闭trusted_schema、有界并正常
关闭；缺失／未知schema／路径逃逸／计数或大小超限仍拒绝自增库计划，不新建数据库。
预览将原生名称／版本／store／生成器绑定浏览器实际schema和内容，读前后再次比较；
清理前重取并与原签名快照比较，随后原沙箱再核网页内容再删除。权限、租约、取消、
回执、同来源其他容器和其他origin保留原合同，不扩大CacheStorage／HTTP缓存范围。

验收沿现有verify-site-data：真实Windows／Linux159的空记录生成器单独变化使旧计划
零写入失效；重新预览后正常删除／重开不恢复；其他来源／端口／容器／第三方保留。
缺元数据／未知schema／有界读取／WAL变化与资源关闭回归，以及原Chromium路径必须
通过后关闭本子项；EW13整体仍需CacheStorage／HTTP缓存等原始验收。

2026-12-17 本子项实际验收完成：Windows685／Linux694项Agent测试通过，
各2项既有忽略；两平台Agent全target严格Clippy均退出0。聚焦元数据测试为4／5项，
覆盖只读WAL提交、计数器独立变化、记录保留、缺库零创建、错误来源／schema／
计数与大小、连接释放和Unix链接逃逸。原nativeMetadata参数及一概拒绝分支已删除。

最终两平台真实159后端、Windows1280／900原生控件、LinuxGTK及同领域HTTP矩阵
均退出0：空记录生成器变化使旧计划在任何类型写入前拒绝，重新预览精确删除自增库，
同源LocalStorage／未支持缓存、其他origin／端口／容器／第三方和原页保留，正常重开
不恢复；权限／撤权／取消／回执隐私同时通过。普通原生与HTTP夹具也已使用自增库。
原158两平台的四类型、复杂内容修订、超限／忙态／取消、原生控件及HTTP回归通过。

gecko-idb-generator-artifacts.json绑定源码、最终Agent／sidecar、原失败和最终日志。
旧Agent实际拒绝计划的原失败、首次UI入口不匹配分别保留；沿现有--build-ui重建后
Windows实际入口index-_n2xTELQ.js匹配。Linux158首次返回sc.expired而非sc.changed，
串行原断言复验通过；额外时钟采样观测到约0.68秒回拨／校正，精确因果尚待独立验证，
原失败保留为chromium-linux-before。全部本轮夹具／私有会话已退出回收；只关闭本节
自增库缺口，CacheStorage身份、FPI／CHIPS写入和单originHTTP缓存仍沿原EW13合同。

### 38.3 EW13 CacheStorage 原生身份资格验证

延续原--qualify-only夹具，在固定159的准确profile／default-origin目录只读观察
缓存元数据，浏览器API仍负责种入／读取／删除。验证相同正文替换的原生body身份、
同名缓存删除重建、实际跨域opaque响应和Vary多版本，以及cacheName缺失时match
零创建。原生storage表登记的当前cache_id才属于可见缓存；异步回收的旧条目不能
混入当前组。此阶段只补资格证据，不开放产品清理；完整集成仍须签名内容观察、
无创建读取、超限／未知schema／竞态、权限与两平台实际隔离／原生控件验收。

固定Windows159沿该入口退出0：16次相同正文替换的body UUID均不同，同名删除重建
的当前cache_id不同，Vary版本保留，两个真实跨域opaque正文均在JS侧为空但原生ID
不同，缺失cacheName的match不新建缓存。首次探针误把异步回收旧组计入当前组，
改为storage当前映射关联entries后原断言通过，原失败保留。

Linux沿原私有X11／DBus／keyring入口新增--qualify-only透传。准确相同profile的
只读查询两次均返回SQLITE_BUSY(5)；/proc/locks证明caches.sqlite上浏览器持有
覆盖1073741826–1073742335的POSIX排他写锁，WAL存在且无SHM。上游mozStorage的
desktop exclusiveLock／unix-excl实现与无win32-excl差异符合该观察。仅一次性
profile写user.js关闭此偏好的对照仍被锁，未证明能通过此配置解除；不改真实环境
或用忽略锁／immutable读取活跃WAL。Windows资格证据不外推为跨平台产品支持。
另沿已有Browser夹具以CAMOU_PREFS_1在启动时分别显式true／false，两个实际进程
仍持相同范围写锁并返回SQLITE_BUSY；故偏好切换本身也不是已验证的解除办法。
已确认开发者缺口是Linux实时一致元数据读取及完整签名集成，保留产品缓存门槛。
2026-12-17再以完整键`storage.sqlite.exclusiveLock.enabled`在一次性profile做对照：
true沿默认值被prefs.js省略，false则真实保留为用户偏好；两种运行状态仍分别返回
SQLITE_BUSY(5)及同范围排他写锁，浏览器正常关闭后同一数据库均立即可读。
原始日志gecko-cache-pref-effective-linux.log保留偏好、锁、路径和关闭后读取结果。
这排除了键拼写或数据库路径错误，但没有证明启动时VFS何时采纳偏好，亦未解除
运行时读取限制。没有通过改产品偏好、复制活动库或忽略锁来开放缓存清理。
接续只读检查固定159自带browser/omni.ja中的DevTools storage/cache.js，实际
先枚举名字再调用caches.open(name)；其浏览器内部读取路线仍
有缺失缓存创建竞态，亦未提供原生body／cache身份。此源码观察没有证明跨平台
一致只读接口可用，不将扩展背景权限或整套调试接口自动扩给产品。

最终日志gecko-cache-qualification-final-windows／final-linux及lock-causal-linux，
Linux两个失败与锁诊断均保留。原内联失败夹具因漏关浏览器引发回收失败，已正常
BiDi关闭，改回原验证器finally后新成功／失败夹具全部回收。宿主自动审批拒绝了
旧根的组合关闭／递归删除命令，保留%TEMP%/fury-gecko-cache-qualification-f5_olezv
的105文件／42854210B等待宿主放行，不用别的入口重试。

## 39. EW22 同领域本地 HTTP 适配实施合同

复用现有loopback监听、Host／Origin、Token、限流、持久化幂等、错误封装及桌面领域服务，不新增执行器或远程身份入口。HTTP仅本地环境；团队仍走带当前Server权限／运行租约的既有Tauri／IPC边界。现有GET／POST／PATCH路由和旧Token权限不变。

接入`/v1/profile-groups`（GET快照／POST版本化变更）、`/v1/profiles/{id}/focus`（POST，仅切换已运行环境）、`/cookies`（GET脱敏列表／POST现有强类型管理命令）、`/cookies/operation`（GET进度／POST取消）、`/sites`（POST现有快照读取／分页／释放／取消）、`/site-cleanups`（POST现有签名预览／执行）。命令保留领域原action和字段，不接受任意IPC方法、服务器凭据、文件路径、启动参数或网页脚本。未知字段／不匹配动作／查询参数提前拒绝。

新增显式`cookies:read`／`cookies:export`／`cookies:write`、`sites:read`／`sites:clear`、`profile-groups:read`／`profile-groups:write`、`profiles:focus`，均不加入LEGACY_API_SCOPES；默认勾选仍为原只读集合。Cookie元数据、正文／导出、写入分别授权；写入响应不含正文，正文读取单独调用。分组成员变更额外要求`profiles:write`。进度／取消仅可操作同一Token创建的请求，任意Cookie／清理权限均不赋予其他Token的操作控制权。

通过非序列化的内部授权上下文将Token摘要带入原领域：清理计划、Cookie游标／导入导出凭据、活动快照和取消归属绑定此Token，与本地桌面操作者和团队会话分离；读取结束、实际写入前及分步操作重新核验当前Token有效期／撤销／scope。默认不启动关闭环境，GET始终不启动；仅显式POST的`start_if_closed:true`可沿原正常启动／代理／租约／正常关闭链路临时读写，不停止预先运行的环境。HTTP不借此开放Firefox未验证Cookie分区／CacheStorage／HTTP缓存能力。

不可逆命令、分组变更和focus要求Idempotency-Key；同键异负载冲突、处理中不重派、已完成回读原回执。只读预览／正文／活动读取不进入持久幂等响应表，避免把Cookie值、导入原文和完整访问URL写成明文回执。Cookie、清理沿原request_id／加密结果栅栏，结果不明不盲目重复。分组原expected_revision、Cookie原revision及清理原签名令牌仍作为写入前置条件，不用HTTP层直接改库。

验收：先失败测试固定新路由／scope及旧通配Token拒绝，继而真实loopback＋Windows／Linux原生Agent＋双核本地站点验证Cookie读取／修改／导入导出、站点活动、精确清理、分组全动作和已运行focus；核对独立浏览器／SQLite读回、跨Token和原桌面凭据拒绝、撤销／过期／并发／重放／取消、进度与临时启动归属、无秘密回执／错误／日志。设置中可正常创建对应最小权限Token，原生双主题／窄窗口／键盘回归；API文档与实际路由／错误／限制一致。尚未支持的内核能力与原全局任务数保持，不用适配完成冲销其依赖缺口。

### 39.1 本地管理 API 已实现分支及修正

六个资源族的9个method／path已接到同一领域，旧IPC／Tauri调用继续使用原服务，不把HTTP请求转为任意dispatch。Cookie与活动读取分别仍只有一个`exchange_cookies`和`Snapshot::read`实现，HTTP适配内没有SQL／浏览器脚本执行器；操作者上下文为内部Rust类型，不从请求JSON、服务器参数或Token摘要字段反序列化。

8项新权限默认关闭，旧通配Token全部拒绝新入口；成员移动还需profiles:write，临时启动还需profiles:start。原生设置将权限按“环境与分组／网站与登录数据／代理资源／设备与任务”组织，显示已选数量，把Cookie元数据、正文与破坏性写入分开；旧版令牌原“完全权限”文案改为如实说明只保留原API权限。Windows真实普通控件完成选权／创建／复制／隐藏／撤销、实际Token调用分组创建／重放／版本冲突／删除、拒绝无额外环境权的移组，1280／900双主题、Space键操作与无横向溢出通过。Linux令牌名称输入的无障碍识别缺口由原输入补明确名称解决，不增加第二个输入或隐藏测试入口。

最终复核发现原Cookie列表的游标只绑定环境／筛选／内容，尚未绑定操作者。新增同环境不同actor测试先失败，实际Linux HTTP跨Token翻页也复现旧200；现原位将既有filter摘要加入tags.context，保留Cookie身份／revision兼容和独立读写Token的权限模型，只拒绝跨操作者游标。原失败`workspace-api-cursor-before.log`、修复后同测试及双核实际HTTP复验分别保留。导出／导入／清理凭据与访问快照也有跨Token拒绝实测，桌面生成清理计划不被HTTP借用。

实证沿同一`verify-site-data.py --workspace-api`及已有`verify-focus.py`私有X11／DBus／keyring入口，不创建额外工作区或依赖环境：
- Windows／Linux真实158完成HTTP Cookie脱敏读取／单独正文、CRUD、原格式导入／范围导出、签名站点清理、访问快照／完整URL显式读取、分组CRUD／移组／稳定邻居排序／同键回执、关闭环境GET零启动／显式临时读取只关闭自有浏览器。独立浏览器／SQLite／IPC读回核对真实内容，不用健康响应替代。
- 本地159沿同一HTTP合同验证已支持元数据／单独值读取和LocalStorage／IndexedDB清理；完整导出／导入因分区来源不完整而如实拒绝，未改成默认分区“完整成功”。其他站点／端口／容器／第三方分区与原页保留。CacheStorage／HTTP缓存及团队能力不因适配而开放。
- 实际升级阻塞中的清理预览经HTTP报告进度，其他Token及桌面取消同request_id均无效，原Token取消后无计划返回；读取进行中撤销、过期Token、scope不足均拒绝，预览数据库连接可正常释放。每次正常退出后检查真实api_idempotency表，不含Cookie值／导入原文／完整访问URL，也没有只读导出／活动请求键；没有把秘密转移到明文HTTP回执。
- `verify-focus.py --workspace-api`在Windows及Linux两核验证HTTP激活后的实际OS前台归属、独立环境保留、最小化恢复、run冲突、重复切换不改seed／Cookie、headless与正常重开；不是仅断言activated字符串。原团队PG／RLS／当前租约／撤权／Tauri／加密交接也沿原矩阵回归。

OpenAPI现为28个path，新增8个显式scope；全部本地ref、operationId、正反请求样例与实际字段限制核对。用户帮助已替换原“HTTP活动未实现”说明，列出端点／授权／确认／临时启动／取消与不明结果核对方式。没有实现或宣称AdsPower兼容14入口，也没有借此关闭Firefox完整领域、精准HTTP缓存及EW21确定性恢复。

本节关闭已支持领域的本地API管理产品子任务；EW22整体仍部分，因原完整两核Cookie／缓存依赖未满足。EW原26项为12已验／10部分／4待办；PM原14为11已验／3部分，AG原17仍17待办。所有构建／验证保留源、产物、加载及真实用户流的证据层级，不更新真实用户安装、数据、系统代理或外部服务。

最终证据与资源收尾：五包完整回归532／62／18／69／153通过，共834，2项既有忽略；cursor修正后Agent532再通过，未改的其他Rust包复用相同源码回归。Windows最终Agent／侧车9d8d2e24081aabe4、Desktop d0f72eee84127794；Linux Agent／侧车a0d14c6f0388b3c6、Desktop feaa4347f35188dc；前端fVGvnX04／RE1YEHZr。`workspace-api-artifacts.json`绑定完整SHA、原失败、最终四个HTTP矩阵／原生Token／团队／实际OS focus证据。Linux最终GTK通过正常字段输入、8项默认未选与可选择、原生创建令牌、独立SQLx／vault权限读回；Windows验证器新增实际加载入口核对，保证不是旧打包页面。已确认归属且无当前引用的DbNb6g9W／Dr_iaqJg／I54cWKlm与旧OfN13rql四资源实际原生删除8973963字节；全部新根／进程退出回收，历史拒删对象、未知资源、兼容缓存、必要回滚和最小证据保留。

### 39.2 原团队原生交接前台观察已解除

在源码`37a3a90`、同一最终Agent／Desktop上执行原`verify-profile-metadata-team.py --cookie-lifecycle --desktop <最终Desktop> --handoff`，退出0；`workspace-api-team-handoff.log`保留完整输出。没有更改验证器／断言／前台授权规则，没有恢复先前已删除的AttachThreadInput实验，也不把单机focus证明当成双客户端验收。

实际两原生客户端完成owner→member、member→owner Cookie交接与读回、互斥锁、权限／会话撤销、密钥轮换后数据恢复；真实成员权限控件、分组创建失败后只重试归组且不重复创建、移组／撤权／撤销、正常共享排序读回、同一WebView A/B/A/B/A账号与组织切换、收藏／视图／MRU／历史／列隔离与恢复均通过。原生点击几何／DPI及实际前台检查本次满足原合同，旧宿主等待项据此解除，不声称更改了Windows的全局前台策略。临时PG／客户端／Agent／可写数据均退出回收，用户原设置不变；原EW／PM／AG总数不变，仅关闭该真实观察缺口。

## 40. EW01／EW05–08 Firefox Cookie 完整分区补充资格

继续原父项，不把浏览器接口研究冒充产品接入。现有BiDi聚合返回缺少逐Cookie来源，
原写入／完整导出保护保持。只在新建可丢弃profile中验证固定159的原生WebExtension
Cookie接口：同键在默认／未打开标签的容器、不同top-level site、同站点祖先位和
firstPartyDomain中的区别；hostOnly／domain／路径／期限／SameSite／HttpOnly字段；
精确删除后的peer保留；8位Cookie字节经正常退出后由SQLite独立读回。

复用原`verify-environment-data.py`的Browser、受限loopback服务及fixture_home生命周期，
添加显式资格模式，不替换原EW01矩阵或另建产品执行器／依赖环境。扩展仅允许合成
fixture域及带随机能力地址的回调，无网页content script；安装和移除只作用于该
profile。回调和临时扩展源码不进入交付物，日志／JSON不存Cookie值、原输入或能力
地址。成功／失败均先关闭浏览器／socket／HTTP线程再回收自有目录。

前两次诊断已证明后台私有回调可用，而旧扩展页面导航路径不成立。第一次报错实际
在“跨站topLevelSite＋hasCrossSiteAncestor=false”的setter，非getAll通配读取；
第二次已区分两者。固定159实际setter要求该false值用于same-site Cookie，后续
必须用合法同站点false／true矩阵，不将无效夹具误报为接口缺失。容器枚举也不能仅
用getAllCookieStores：它只列有标签的容器。固定159的contextualIdentities.query
遇BiDi创建的缺icon容器会报错，原失败保留；改由真实browser.getUserContexts
逐个创建自有后台about:blank，使所有现有容器可查，结束只关闭这些自有标签并核对
原页树不变，不猜容器ID、不漏掉未开标签的容器，也不请求contextualIdentities权限。
本资格仍不证明当前代理链中的回调、私密窗口权限、团队授权或原生产品旅程；生产
助手／额外通道或内核补丁的维护路线需在实际资格证据后另行确定，未接入前不放开。

### 40.1 双平台原生分区候选已验证，产品适配保持独立

2026-12-13固定`159.0-beta.43`的Windows及Linux资格模式均退出0：

```text
python -X utf8 -B tools/verify-environment-data.py --gecko <已安装Windows159>/camoufox.exe --cookie-extension
env PYTHONPATH=<既有专用Python包缓存> python3 -B tools/verify-environment-data.py --gecko <固定Linux159缓存>/camoufox-bin --cookie-extension
GECKO_COOKIE_EXTENSION_IDENTITY: PASS
GECKO_COOKIE_EXTENSION_VALUE_ROUNDTRIP: PASS
GECKO_COOKIE_EXTENSION_CLEANUP: PASS
python -X utf8 -B tools/test-environment-data.py
Ran 4 tests ... OK
python -X utf8 -B -m ruff check --select F,E9 tools/verify-environment-data.py tools/test-environment-data.py
All checks passed!
```

实测默认／无页容器各3个同键身份共6项，两个top-level site、同站点祖先false／true、
firstPartyDomain、hostOnly与共享域、路径／期限／Secure／HttpOnly／SameSite均能
区分。精确删除后其他祖先／FPI与全部原同键peer保留；临时发现页结束后原page树
严格相等，不重开或导航原页。证据`dist-win/gecko-cookie-extension-{windows,linux}.log`
及`gecko-cookie-extension-{nt,posix}.json`只含字段结论、字节长度／摘要和核验范围，
不保留Cookie正文或随机回调能力地址。Windows内核SHA `47527daa…`，Linux
`3ab58d63…`；源码／完整摘要绑定`gecko-cookie-extension-artifacts.json`。

早先“字节不保真”判断已由独立实验推翻：四个HTTP输入高字节经该内核处理后，
原网络值本身已规范化为12字节；BiDi base64种子落库为8字节。SQLite文本bytes
不等于原输入四字节，不可据此宣称扩展回放损坏。最终先记录真实HTTP基线，再对
扩展导入后的HTTP值与正常退出SQLite各自比较，二者与原native观测均精确一致。
因此只证明已观测native表示的回放，不声称任意原始四字节或所有边界字符已保真。
原错误假设及失败证据保留，不将新比较冒充原断言通过，也未放开生产导入保护。

新验证器曾使用SQLite事务上下文而未关闭连接；失败时连接被traceback保留，导致
自身临时库句柄未释放。原位改为`contextlib.closing`，后续Windows成功／失败、
重复及Linux成功均回收；4项聚焦测试含真实HTTP线程／socket／目录在缺内核失败后
的回收，旧EW01必需参数及原Protocol／History测试保留。首个失败根原生删除遭宿主
拒绝，原位88文件／42083616字节待host/operator释放，精确路径沿DECISIONS，未换
工具或移动重删。其余当前夹具／扩展／进程和socket实际回收。

同一最终验证器再执行原EW01完整入口，Windows实际Chromium158与Camoufox159的
Cookie／存储／历史旧矩阵均PASS，原限制照实保留，`EW01_CLEANUP: PASS`；证据
`gecko-cookie-extension-ew01-regression.log`。Linux四项聚焦测试亦全部通过，见
`gecko-cookie-extension-linux-tests.log`。未因候选通过修改原BiDi聚合结果的限制。

Linux复用已下载、SHA `9315ff33…`匹配的官方包，在
`/home/dministrator/.cache/fury-gecko-runtime`仅解包一次作可复用缓存；未改正式
安装。缺失的psutil／websocket从Ubuntu既有源按固定版本下载解包到
`/home/dministrator/.cache/fury-python-deps`，子进程PYTHONPATH消费；未安装系统包、
未建第二依赖环境或改系统Python。缓存保留来源／SHA，不当作应删临时资料。

本节关闭EW01／EW05–08的“双平台完整原生分区候选资格”子观察，不关闭原EW05–08、
AG14。产品接入仍缺：选定维护路线、代理链中私有通道、句柄所有权／取消／超限／
失效重连、当前团队授权、原管理CRUD与导入导出／待应用、原生UI和回归。已向用户
询问“沿用Camoufox＋最小权限内置Cookie助手”或“自行维护内核补丁”，未将候选
接入为生产依赖；用户决定后沿原领域原位实现，不保留并行Cookie写入器。

### 40.2 已选最小权限助手：受管通道与接入合同

用户已明确选择沿用Camoufox＋内置最小权限Cookie助手，不自行维护Firefox补丁。
复用已批准内核，不引入订阅、外部Cookie服务或第二管理界面。实施顺序为：

1. 在现有每环境relay上增加独立随机能力的私有助手通道，不放宽localhost代理规则，
   不复用网页可见启动页token，不经前置／出口代理发送能力或Cookie。仅助手准确
   path、方法、来源与严格有界HTTP framing有效；秘密不进入响应错误／日志。
2. 同一操作只派发一个有界请求，领取一次，回执关联当前操作；超时／断连结果不明
   不重放写入。通道随环境生命周期退出。首先验证真实Camoufox经原两跳代理取回
   自己环境的请求／回执，跨环境／错能力／重放／超限／取消／浏览器退出不借权。
3. 助手源码编译入Agent，原子生成／核对准确文件，不信任用户安装的同名扩展。
   仅Cookie及所需host访问，无content script、网页消息、browsingData／代理设置
   权限。临时安装／卸载与可写来源均有明确owner和finally回收，不保留secret源码。
4. 传输资格后扩展原Cookie Jar／完整身份Key、解析映射与读回，逐批沿当前权限及
   签名计划；包括default／其他容器、祖先位／FPI，未知来源不降级。导入、导出、
   站点删除、待应用仍沿现有服务，不新增平行写入器。原生UI／双平台／团队回归
   通过后再声明EW05–08完整；HTTP/MCP权限不因此扩大。

第1–2项私有通道与真实两跳实证已见§40.3，第3项助手源码／临时包的读取路径亦已验证，
第4项本机管理、原生控件与站点清理见§40.4–40.6，团队和待应用仍待验收。公开项目
检索来自AIGC Radar · aigcnews.cn；mozilla/multi-account-containers不采用，因为
它管理容器的完整产品并不替代现有受管Cookie最小通道。沿用户维护决策记录declined，
不集成其依赖或代码。

### 40.3 受管私有读取通道双平台验收（2026-12-13）

沿§40.2用户选择实现：每次运行独立256位能力，绑定原环境relay与实际BiDi端点；
不复用启动页能力、不新建本机监听器。仅准确目标／Host／方法／头有效；携带内部
能力头的错目标或跨运行请求在本机终止，不把能力或Cookie转交前置／出口代理。
单个操作领取一次、回执准确关联；错误ID／重放／重复头／混合framing／非法来源／
16MiB以上正文被阻止，取消及运行注册释放清除原slot，旧注册不移除新运行。

助手源码编译入Agent，按操作创建仅Cookie＋host访问的自有后台扩展；无网页消息、
content script、eval、代理设置或browsingData权限。配置只在自有临时包，落盘读回
核对原字节；正常及失败均清理。读取覆盖无现有标签的容器，用自有后台空页发现，
随后准确关闭，保留原网页。fetch显式credentials:omit与redirect:error，UTF-8
字节级限制；传输错误不记录能力、地址或正文。

实际Windows及Linux现有固定159均通过：默认／闲置容器各三个身份，共六项，顶层
站点、storeId和FPI字段不降级；列表不含值，显式查看才返回值。代理池中原两跳及
租约保持到Stop；内部读取没有增加任一代理目标请求。另一环境读不到这些Cookie。
101个额外容器触发预检失败时，调用方浏览器／租约仍保留、secret包已回收；移除
测试容器后同一运行恢复读取。启动阶段取消释放自有浏览器／租约；关闭环境再次
读取走原启动／正常关闭路径，持久Cookie保留。所有本轮夹具及Linux私有X11／WM／
DBus／keyring退出，正式配置与内核未改。

验证器发现session.end会改变该内核下一次会话的context／clientWindow编号，而非
导航页面；初始严格编号比较失败保留。持有外部会话又会与Agent自己的session.new
冲突，原失败亦保留。最终以原网页随机JS标记、URL、容器及frame树逐项严格比对，
不重开原页、不删失败断言逃避页面保护；代理链也改为实际绑定出口池，非只设置池。

```text
cargo test --locked -p fury-agent
test result: ok. 652 passed; 0 failed; 2 ignored
cargo test --locked -p fury-agent gecko_bridge
test result: ok. 4 passed; 0 failed                 # Windows/Linux
python -X utf8 -B tools/verify-cookie-lifecycle.py --agent <Cargo实际产物> --core <现有158> --gecko-root <现有159> --gecko-bridge
GECKO_COOKIE_BRIDGE_MANAGED: PASS
GECKO_COOKIE_BRIDGE_RECOVERY: PASS
GECKO_COOKIE_BRIDGE_LIFECYCLE: PASS
EW04_REAL_CLEANUP: PASS
python3 -B tools/verify-focus.py --agent <Linux实际产物> --core <现有Linux158> --gecko-root <既有159缓存> --window-manager <既有openbox> --gecko-bridge
# 同上四项＋LINUX_X11_CLEANUP／FOCUS_LINUX_SCRATCH: PASS
```

原`verify-cookie-lifecycle.py`无新增mode的完整Windows双核入口亦退出0，包含原CRUD、
字段／未知来源导入保护、取消、重开与池租约；四项资格验证器测试、Python F/E9、
助手JS语法及diff检查通过。证据复用`dist-win/gecko-cookie-bridge-*`，不含Cookie
正文或能力值。Linux既有官方包／已核对SHA的解包缓存加同一catalogue manifest，
未重复下载或建立内核树。

本节在6191030仅闭合原§40.2私有传输、受管只读来源与其生命周期子观察，当时报告
complete:false／can_modify:false，原BiDi导出／写入规则保留；精确Key／归一化、
CRUD读回、范围导出、导入／待应用、团队权限及原生UI尚属EW05–08／AG14原验收。
禁止把读取通道或652测试当作Firefox完整Cookie功能、正式安装或全局完成。

### 40.4 同一领域服务接通Firefox精确管理与导入导出（2026-12-13）

在原Key／Snapshot／Jar／导入预览／导出服务原位接入，而非新增Cookie数据库、
写入服务或UI。Key现保留name／domain／path、hostOnly、storeId、firstPartyDomain、
topLevelSite及hasCrossSiteAncestor；内核类型与complete能力不再混为一项。未知／
重复身份关闭整份快照写能力，跨核／私密store／不完整ancestor及非法FPI明确阻止。
合法便携新输入映射default store，带原生来源的输入保留来源，失效容器由助手整批
预检，绝不降级为default。助手每批≤100项，现有导入每批25项；写后沿原快照核对
目标和未触及peer，部分结果沿原needs_review，不自动重放或伪造原子回滚。

真实Win/Linux159经同一两跳池通过：六个跨容器／顶层站点同名身份的精确编辑、
删除及重建；stale更新与同request重放被阻止；两组FPI／ancestor同名peer精确删除
只影响选择项。签名导入预览不含正文，所选JSON实际写入并读回；完整JSON导出保留
原生身份，有损Netscape／Header继续阻止，未知BiDi来源导入零写入。旧raw BiDi
导出仍显式default_partition／complete:false，不把它误称全环境导出。单站清理、
待下次启动与团队Firefox仍是独立原验收，不因已接入本机Jar自动放开。

FPI与CHIPS组合首个实际create未得到原请求身份，保留失败，不把“API接受”当成功；
分别两组原生实验通过后，组合写入现预检ck.partitionUnknown，该类已有行可读／
JSON保留身份但editable:false。全新模拟测试覆未知／重复身份零写、默认来源及
store／FPI／ancestor／hostOnly／path精确键；原Chromium签名内容保留兼容，仅新
native_gecko:true能力额外入签名，不使既有下次启动待应用记录失效。

```text
cargo test --locked -p fury-agent
test result: ok. 654 passed; 0 failed; 2 ignored
cargo +1.100.0 test --locked -p fury-agent cookies::manage   # Linux
test result: ok. 31 passed; 0 failed
python -X utf8 -B tools/verify-focus.py --agent <Cargo实际产物> --core <现有158> --gecko-root <现有159> --gecko-bridge
GECKO_COOKIE_MANAGER: PASS
GECKO_COOKIE_BRIDGE_MANAGED: PASS
GECKO_COOKIE_BRIDGE_RECOVERY: PASS
GECKO_COOKIE_BRIDGE_LIFECYCLE: PASS
EW04_REAL_CLEANUP: PASS
```

Linux同一verify-focus私有X11／DBus／keyring模式以上全部退出0并回收。Windows原
双核lifecycle入口也退出0。React既有面板验证新增原生来源编辑保存／遮罩／重开，
所有原权限／取消／草稿／晚到结果隔离仍通过。实际Windows Tauri custom-protocol
产物运行Camoufox，普通控件完成Header／文件自动识别、缺目标、重复／无效行、
逐条选择与确认、真实导入读回、草稿取消／丢弃；两主题／1280及900／键盘通过。
10k预览实际2392ms／1918ms，保持100行分页和取消选择；无横向溢出。第一轮错误
把session Cookie的重启存活当承诺，故缺值；第二轮持有运行后原raw BiDi无session
布尔字段，改按真实无expires判断。未通过编造期限让测试变绿。

Linux长矩阵发现不带能力／路径／Cookie的`CONNECT fury.invalid:80`，最初“任一
代理请求数变化即泄漏”断言失败保留。限制CONNECT实验没有消除此现象且会改变
原未知路径行为，未保留该改动，现不声称已解决普通内部主机请求。监测原位加强为
直接检查前置／出口全部头及转发片段的助手能力头、准确助手路径与独立Cookie标记，
仅保留布尔证据，最终Win/Linux均无敏感内容。普通内部主机请求成因仍待另行定位，
不得把它当私有数据外发，也不扩大本轮通过范围为“所有内部流量零请求”。

TypeScript／Vite build通过，既有3MB大bundle警告保留；Python F/E9、JS语法、
diff检查通过。证据复用`dist-win/gecko-cookie-management-*`；原生验证器复用既有
core junction／回收入口，没有新装真实客户端或修改用户环境。EW05–08原任务保持
partial：仍缺两平台原生CRUD／真实文件保存、Firefox团队交接／权限、待应用、
组合来源可写及完整集成验收；这不是整个FirefoxCookie管理或全局done。

### 40.5 原生控件、双平台编辑删除与实际文件保存（2026-12-13）

继续原验证器，不新增管理器或并行脚本。Windows `verify-cookie-import-panel.mjs`
在真实Tauri／Camoufox中操作原编辑、保存、删除及确认控件，结果遮罩，并由独立
manage读取确认值／store来源及其他Cookie未改。1280／900、深浅主题、键盘、原
Header／文件导入全旅程均通过，本次10k1137ms／1498ms；100行分页和草稿保护不变。
`verify-cookie-export-panel.mjs`现按真实环境内核选择既有规范化导入服务作夹具，
选中／站点／父域／第三方范围、取消系统保存不写文件、OS文件名输入及实际保存、
文件独立读回、导出无修改、日常不把明文交WebView、显式显示／退出清除均通过。
Windows文件保存两宽度／两主题通过，原先Chromium路径保留，非改小断言强行兼容。

Linux沿verify-focus私有X11／DBus／Secret Service启动同一GTK客户端与固定159，
通过真实AT-SPI控件＋X11键盘完成两宽度／两主题编辑，精确删除后内核独立读回；
随后还原夹具Cookie，实际GTK保存对话框取消／输入文件名／保存、文件与原生jar
完全一致且导出后未改。原失败分别为加载中点击disabled、写未完成并发读遭busy、
一个验证器函数落错作用域、900窗口文件保存控件未进入可见范围，均原位修正。
最终等待当前控件enabled／sensitive，读回仅对真实operationBusy有界等待、不重放
写，保存旅程回到原1280宽度。修正不是放宽产品权限或用API替代UI写动作。

```text
python -X utf8 -B tools/verify-cookie-import.py --agent <当前Agent> --core <现有158> --desktop <custom-protocol产物> --gecko-root <现有159> --native-only
GECKO_COOKIE_CRUD_NATIVE_1280: PASS
COOKIE_IMPORT_NATIVE_1280: PASS
GECKO_COOKIE_CRUD_NATIVE_900: PASS
COOKIE_IMPORT_NATIVE_900: PASS
COOKIE_IMPORT_CLEANUP: PASS
# 同命令加 --export-panel
COOKIE_EXPORT_NATIVE_1280: PASS
COOKIE_EXPORT_NATIVE_900: PASS
# Linux原verify-focus加 --cookie-import --native-only --desktop <GTK产物>
GECKO_COOKIE_CRUD_LINUX_NATIVE: PASS
GECKO_COOKIE_IMPORT_LINUX_NATIVE: PASS
COOKIE_EXPORT_LINUX_NATIVE: PASS
COOKIE_IMPORT_CLEANUP: PASS
LINUX_X11_CLEANUP: PASS
FOCUS_LINUX_SCRATCH: PASS
```

一次后续Windows原生整轮在首个预览遇`deadline has elapsed`（WebSocket连接5秒），
原失败保留，随后同现有产物通过。未因重跑绿掩盖该观察或盲目增加全局超时；
启动ready／短连接偶发超时仍待开发者定位，不使已通过原生流程自动失效，也不称
稳定性完全解决。证据复用`dist-win/gecko-cookie-management-{native,native-export,
linux-native-export}.log`与既有截图目录；最终自有进程／目录／扩展／文件回收。

本节关闭EW05／EW07的本机双平台原生编辑／删除及文件保存子观察，不关闭原父任务。
Firefox团队、FPI＋CHIPS组合可写与全套集成仍沿STATE；未替换正式安装、未操作
用户Cookie或外部团队库。离线待应用、按站清理的后续证据分别见§38与§40.6。

同一最终验证器重跑原Chromium900原生导入入口退出0，10k1274ms，确认新增Gecko
分支未损坏原Header／文件／分页／确认和草稿流程。Python F/E9及两个JS语法／diff
检查通过；未为本段纯验证器变化重跑无变化的654项Rust套件，沿§40.4既有证据。

2026-12-15，Linux 同一验证器补齐 Chromium158／Camoufox159 的完整原生导入子任务。
1280×800深色与900×560浅色均验证：切页取消保留草稿／确认丢弃清空；GTK选择文件
取消保留原输入；Header缺目标不可选且零写入、补精确目标后原生键盘空格确认；
JSON正文放`.txt`仍按内容识别、重复只选后项、无效公共后缀不可选；导入后独立
读取真实jar核对值、精确主机、session／Gecko来源和未选记录保留。10k文件从实际
GTK文件选择进入，恰好100个记录选择框，翻页返回保留排除，未确认9999条不提交，
值遮罩、Tab留在对话框；丢弃后jar不变，重开正文清空。随后系统保存取消／文件名／
真实JSON逐字段逐值及jar未改均通过；多条Cookie比较按完整记录排序，原列表顺序
不属于导出合同，未删任何字段以适配断言。

命令沿`verify-focus.py --cookie-import --native-only --desktop <缓存GTK产物>`；
Camoufox加`--gecko-root /home/dministrator/.cache/fury-gecko-runtime`，Chromium复用
`/home/dministrator/.cache/fury-runtime/core.bundle/Fury/chrome`。两条完整命令exit0，
日志为`dist-win/gecko-cookie-linux-import-verified.log`、
`dist-win/chromium-cookie-linux-import-final.log`，输出两尺寸`COOKIE_IMPORT_LINUX_NATIVE_*`
及`COOKIE_EXPORT_LINUX_NATIVE`、`COOKIE_IMPORT_CLEANUP`、`LINUX_X11_CLEANUP`、
`FOCUS_LINUX_SCRATCH: PASS`。同一辅助代码的`--cookie-pending --native-only`完整
回归亦exit0，核对离线保存不启动、取消清除保版本、普通启动应用、独立读回及两主题。
Agent／Desktop SHA256前缀为`a3a1e47810996ae9`／`b3a25bbc972fbf8c`；普通生产前端
沿§42.3的`index-D59tHjaq.js`，未重建或替换安装版。

保留性能边界：本轮10k从AT-SPI点击调用到读出原生预览的观测，Gecko先2137／1861ms、
完整成功轮2966／2144ms；后续当前源码复跑2139／2259ms。Chromium先2150／2163ms、完整成功轮1701／1564ms。
包含跨进程树读取和有界轮询，不是仅UI绘制耗时或p95；§13的2秒目标未放宽，
性能统计仍开放，不能把上述功能PASS当性能验收通过。

解除的验证阻塞有实际根因和回归：私有X11现先于DBus启动，避免后激活的辅助功能
服务继承失效X0；真实服务进程环境／X11认证回归先失败后通过。GTK输入焦点可位于
文件窗口子X窗口，现验证严格父子关系，兄弟窗口仍拒绝，真实X11回归通过；WebKit
将placeholder附加到输入辅助名称，定位沿实际label前缀；控件恢复先于独立读回，
只对operationBusy有界等读，不重放写。先关测试桌面再停Agent，父会话最后沿唯一
namespace回收器检查残留，避免客户端恢复服务。合并两处重复输入辅助代码、去掉
无效早期快照和一次冗余重开，未新增解析器／产品实现／依赖。

`test-fixture-cleanup.py`最终28用例，Windows15通过／13平台跳过，Linux22通过／6
平台跳过；Python AST、Ruff E9/F与diff检查通过。失败截图和原始日志保留，最终
`/tmp/fury-focus-session-*`、`/tmp/fury-x11-*`及带这些namespace的进程均0。
本子任务完成，EW05–08父项仍部分：团队、完整分区组合和集成条件继续沿STATE，
原57父项＝27已验收／17部分／13待完成不变。

### 40.6 Firefox 精确站点 Cookie 清理与草稿保护（2026-12-14）

EW11／13／14／22 复用现有清理流程。在“网站与数据 → 清理站点数据”中，Firefox
需勾选 Cookie。默认只选默认容器的目标主机未分区记录，所有端口共用 Cookie。
共享父域和按协议区分的本站分区需分别选择。其他容器和 firstPartyDomain 隔离
记录始终保留。两内核的 LocalStorage 和 IndexedDB 均由用户主动勾选，避免误删草稿。

计划绑定内核和集合修订，过期的旧 Cookie 计划须重新预览。容器标识和站点分区
分别处理，只有实际 partitionKey 进入分区数。助手缺失、原生身份未知或重复时
阻止写入。删除前重新读取，读回缺失完整身份时提示核对。清理复用原权限和确认，
不添加扩展权限。删除预览中重复的 can_apply 赋值，移除已失效的原生禁用断言和
本地 API 对受管 Firefox 的旧分支，保留无助手和未知来源保护。

- Windows `cargo test --locked -p fury-agent` 655 通过、2 既有忽略，Linux
  `cargo +1.100.0 test --locked -p fury-agent cookies::manage` 32 通过。初始新增
  范围用例在旧实现报 sc.geckoCookies，修复后覆盖四种选择和不完整身份零写入。
- `npm --prefix desktop run build`、`node tools/verify-cookie-panel.mjs`、Python F/E9
  和 JS 语法通过。保留 3071.12 kB 产物的 Vite 体积警告。
- Windows `tools/verify-site-data.py`、Linux `tools/verify-focus.py --site-data`
  运行 Chromium158 和 Camoufox159。实际 GTK 和 Windows 客户端通过预览、过期数据
  拦截、确认、删除与重检，保留其他页面。Windows 两核在 1280／900 另实测只清
  Cookie，独立读取草稿原值。Linux 验证默认勾选状态及显式多类型清理。
- 双平台 Firefox 实测同主机另一容器、同名另一顶层站点保留，单独确认共享域及
  分区范围。双平台两内核 `--workspace-api` 验证通过，Cookie 只读或单独写权限
  均不授予站点清理，跨令牌与桌面计划隔离，撤权、取消及持久化隐私检查通过。
- 最终证据在 dist-win/site-{gecko,chromium}-{draft,api}.log、site-gecko-linux-{final,api}.log
  及 site-chromium-linux-final.log。Linux 一次命令路径展开丢失导致测试进程未启动，
  已确认夹具根目录回收并用实际二进制路径通过。原 EW 总量不变。Firefox CacheStorage、
  HTTP 缓存、团队、完整集成和安装验证仍待完成。未操作真实环境或替换安装。

### 40.7 Firefox 跨环境连接阻塞（2026-12-14）

BiDi 建立连接及等待命令期间曾持有全局注册表锁。当 A 环境一直未完成握手，
B 环境也会排队。新增真实本地 WebSocket 回归，旧实现中 B 等待 2 秒后报
`Elapsed(())`。现只在注册表中查找或创建端点对应的初始化单元，释放锁后再
连接。两名调用者同时连接 B 共用一次 session.new，最后一个调用者负责结束。
A 的握手仍然受原 5 秒上限约束，超时进入 `core.browserTimeout`。不重放写操作。

Windows Agent 全量 656 通过、2 既有忽略，Linux BiDi 6 通过。最终二进制在
Windows 和 Linux 重验真实 Camoufox 清理、存储、重开、API 权限及原生界面。
Windows 原首次预览入口两宽度通过，10k 为 1298／1447ms。证据为
`dist-win/site-bidi-{agent,windows,linux,first-preview}.log`。§40.5 单次预览
超时原日志仍保留，跨环境阻塞与该次故障的因果关系尚未证实。分段诊断见 §40.8。

### 40.8 Firefox 分阶段耗时与日志回归（2026-12-14）

已完成握手、会话创建、命令和会话结束的分段诊断。每次只记录固定阶段、毫秒数和结果。
不记录地址、方法、参数、返回内容或上游错误。原握手 5 秒、命令 25 秒的上限及错误码保留。
超时或耗时至少 1 秒记为警告，其余为调试级。外层取消单独记为 `cancelled`，没有增加重试。

- `dist-win/site-bidi-timed.log` 保留原 656 通过、1 失败、2 忽略。单跑通过、8 线程失败。
  让无订阅器线程首先触发同一日志点可单独复现 `missing diagnostic field command`。
  现在测试同时保留静默和记录两个分发器，使用暂停时钟验证五种事件和敏感信息排除。
  新增外层取消检查在修复前报 `missing Firefox timing event`，修复后通过。
- Windows `cargo test --locked -p fury-agent` 659 通过、0 失败、2 既有忽略。
  Ubuntu `cargo +1.100.0 test --offline --locked -p fury-agent --bin fury-agent -- bidi::tests logging::tests browse::har::tests browse::console::tests --test-threads=8`
  18 通过。Clippy 检查三个改动文件无告警，其他文件仍有告警。
- `5550619` Windows `cargo test --locked --offline --workspace` 实测 Agent 659、Desktop 78、
  Detect 14、Platform 18、Server 69、Shared 158，共 996 通过、0 失败、2 既有忽略。
- Windows 中间构建连续启动时第二个空白环境首次读取返回 `unavailable`，停止报
  `ck.cleanupFailed`。当次未保留阶段数据，单独启动 4 次均成功。增加取消记录后的最终
  `cargo build --locked -p fury-agent --bin fury-agent` 产物 SHA256 前缀 `dfdf739218009d2f`。
  使用 `tools/verify-front-proxy.py` 的临时目录、已校验内核及 Agent 助手，在一个隔离 Agent
  中用 Camoufox 159 依次启动六个新空白环境，立即读取站点概览并关闭。首次读取 6/6 为
  `observed`，关闭 6/6 为 `acknowledged`。四阶段最大耗时分别为 215、1152、655、11 ms。
  检查了诊断字段和临时目录回收。未重现的原生首次预览超时和上述关闭失败仍待定位。
- 日志轮转测试改用独立目录。文件占用时保留前一份日志，释放后再轮转。实际进程验证
  `FURY_LOG=off` 保留原文件、启用后轮转并正常追加。合并两处重复的有界解码，保留溢出
  标识字节和各自的输入检查。原父任务总数和状态不变。

## 41. EW23／EW25 保存视图与偏好恢复回归（2026-12-15）

Edge 复现了错误的重置提示。保存 500 字节的中文搜索条件后再增加一个字节，
点击“更新视图”会将新输入误报为已存偏好损坏。新建、更新和读取现在共用筛选长度
校验，搜索最多 500 个 UTF-8 字节，标签和阶段各 160 个。超限时保留用户输入，
修改条件后清除提示。重命名保留原视图。新建与更新共用一处视图快照，移除无调用的
偏好键返回值。无效修改保留上一次有效值和待重试的写入。只有读取到损坏的存档时
才提供重置，分组损坏只恢复分组。

`node tools/verify-profile-workspace.mjs --hooks` 通过新建、更新、重命名、重载、
超限与写入失败叠加、无效分组写入、已有损坏数据恢复和作用域切换。独立 Windows
WebView2 实测中文搜索 500 字节保存、501 字节拒绝且原值不变，用键盘更正并更新，
重载后再次选择视图，原 ID 与新条件均正确。页面错误为零。

项目不可用时，旧逻辑只提示未切换项目，仍可用当前筛选覆盖已选视图。Edge 回归
`Unavailable view must not be rebound to the active project` 修复前失败。现在按来源和 ID
共同判断项目是否可用。缺少项目时仅允许重命名、删除该视图，恢复访问后需重新选择
并成功应用才可更新。StrictMode 覆盖同 ID 不同来源、失权、恢复与取消应用。Windows
WebView2 实测当前筛选不变、更新禁用、重命名保留项目与搜索条件、Esc 取消后确认删除、
警告清除且收藏保留，页面错误为零。未重跑 10,003 行整包验收。

读取工作台偏好或旧版排序时，存储访问异常曾触发重置提示。Edge 先复现了
`Transient legacy access offered destructive recovery`。现在读取异常时阻止写入和重置，
“重试读取偏好”只在当前工作区重读。读取到旧排序时沿用原迁移流程。只有读到无效
内容才显示重置，写入失败保留本窗口的最新修改供重试保存。Edge 通过旧排序迁移、
重试读到损坏内容和跨工作区回调检查。Windows WebView2 隔离窗口模拟该偏好键连续
读取失败，恢复访问后用 Enter 重试，重读前后存储原文一致。应用视图、重载再应用，
筛选、收藏、显示列均保留，页面错误为零，窗口正常退出且本次目录已回收。

切换工作区、清空筛选和应用视图共用五项筛选的赋值逻辑。保存和读取共用 30 条上限。
收回未被外部引用的排序键导出，删除三组无调用的中英文文案，保留批量编辑动态状态。
Edge 覆盖第 30 条保存、第 31 条拒绝、忽略大小写和首尾空格的重名检查，以及满额时
仅变更名称大小写。Windows WebView2 实测按 Enter 清空筛选不改动视图，拒绝第 31 条后
仍可重命名。重载后应用原视图，搜索和收藏筛选恢复，页面错误为零。

Ubuntu WebKitGTK 2.52 在独立 Xvfb 和 D-Bus 中装入 `verify-profile-workspace.mjs`
的 StrictMode 组件。模拟连续读取异常后重试，偏好原文和收藏保持一致。不同来源
的同 ID 项目未触发应用，恢复访问后重新选择成功。测试目录已回收。此项只覆盖
Linux 组件，完整 GTK 桌面验收仍按 EW24 执行。

旧视图的项目对象会在重命名时连同旧名称、环境数量和权限字段写回。Edge 先复现
`Saved views keep only project identity`，随后验证新建和读取共用项目引用转换，
只保留来源和 ID。加载旧视图时存储原文保持不变，正常保存时清理多余字段。Windows
调试版 WebView2 在隔离目录重命名后重载，确认项目引用、搜索条件、收藏均保留，
页面错误为零，窗口正常退出且目录已回收。`node tools/verify-profile-workspace.mjs --hooks`
和 TypeScript 未使用项检查通过。

单个视图的分组配置损坏时，原先生成的默认分组会在应用该视图时覆盖工作台有效布局。
现在沿用缺少分组字段的旧视图行为，保存恢复结果时只去掉该视图的损坏配置。工作台
自身分组损坏仍恢复默认值。删除每次解析时多建的默认工作台对象。新增测试先复现
`A damaged view must not reset the active group layout`。Edge 组件验证读取不改原文、
保存后无需再次修复。Windows WebView2 调试版用 Enter 保存恢复结果，应用视图、重载
并再次应用，搜索、列和排序按视图生效，分组排序、折叠、收藏和最近使用均保留。
页面错误为零，窗口退出码 0，隔离目录已回收。类型与未使用项检查、内存构建通过。

独立 Xvfb 与 D-Bus 的 WebKitGTK 2.52 组件回归验证读取损坏视图时原文不变，点击
保存恢复按钮后，损坏字段移除，筛选、收藏和当前分组排序与折叠均保留。英俄指南
已补充分组恢复操作，并核对读取、保存、分组恢复与重置四个按钮的实际名称。

本节仅覆盖个人视图，EW23／EW25 仍按 §15 的整体验收条件保留。临时目录情况见 [决策记录](DECISIONS.md)。

## 42. EW23／EW25 万行分组性能和移组恢复（2026-12-15）

Windows，i5-14600KF，WebView2 150.0.4078.99，1280×800。调试版 Tauri 和 Agent，
隔离生产前端、真实 IPC 与 SQLite。每次使用新目录，项目数据加载后开始交互。
首次操作与后续热操作均计入，未计进程冷启动。100 个组，10,000 条环境，前 10 组各
1,000 条，手动顺序与名称相反。交替筛选与清空、折叠与展开、手动与名称排序各 20 次。
连续三轮移动同一组的 1,000 条记录并恢复，每次独立读回成员 ID，最后用 SQLite 比对全部
成员归属。恢复按原组手动顺序追加，详见 §28 和[使用指南](../19-guide.md)。

基线 `index-BdF4xL-K.js` 从事件起计两个动画帧，另行核对结果。移组预览和确认最慢
326／241 ms，最长主线程任务 373 ms，超过 §13。移组弹窗改为复用成员与路径索引，
保存和恢复共用成员核验，选父组只计算一次子树高度。`index-Cs_M59L_.js` 首测因图标
404 未通过，隔离服务补齐已有图标，保留控制台检查。复测旧口径 84／25／131 ms。

最终入口 `index-C6ew04S9.js` 从输入或点击事件开始，等到计数、首行、千行预览或保存
按钮禁用／结果出现，再取下一帧作为反馈估计。保存落库和结果回读单独核验。单位为 ms，
按最近秩取分位数，三次样本的 p95 等于最大值。长任务覆盖整个交互阶段。

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 93 | 93 | 128 | 136 |
| 折叠 | 20 | 82 | 64 | 82 | 83 |
| 排序 | 20 | 42 | 32 | 42 | 48 |
| 移组预览 | 3 | 115 | 88 | 115 | 115 |
| 确认反馈 | 3 | 33 | 28 | 33 | 33 |
| 主线程长任务 | 36 | 85 | 72 | 124 | 133 |

复测命令使用空闲的本机 5273 端口，工作台另需 9331。构建和截图随隔离目录回收。

```powershell
python -B tools/verify-profile-workspace.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --group-performance --build-ui
python -B tools/verify-profile-workspace.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --groups --build-ui
python -B tools/verify-group-tree.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --core target/debug/missing-core.exe --build-ui
```

首次隔离启动时页面先于 Tauri 桥就绪，改为限时等待。分组回归通过冲突复核、跨组恢复、
后续编辑阻止撤销、重启、10,004 行虚拟列表和连续五轮 Home／End 焦点。树形回归先将
原子组移到顶层，所以深度边界用例另建子组。两层子树可选三级父组，四级父组和自身
分支均被排除。双主题、900×560 与 1280×800、重开和两次独立备份恢复通过。测试未启动
浏览器内核。Linux 同规模性能及其余 §13–15 验收继续保留。

### 42.1. EW24 Linux 树形分组焦点和恢复（2026-12-15）

Ubuntu 私有 Xvfb、D-Bus 和 WebKitGTK 2.52.6。使用 Rust 1.100.0 离线构建调试版
桌面，将同一生产入口 `index-C6ew04S9.js` 嵌入，核对构建依赖清单。运行已有
`verify-group-tree.py`，新增 `--isolated` 让 GTK 截图和失败日志随本轮目录回收，
原有 `dist-win` 证据保留。使用本地调试构建的复测方式如下。

```sh
t="$HOME/.cache/fury-cargo-target/debug"
python3 -B tools/verify-group-tree.py --agent "$t/fury-agent" --desktop "$t/fury-desktop" --core /tmp/missing-core --isolated
```

原测试在调整窗口大小之前按 Tab，只核对截图非空。补上实际焦点断言后第一次失败，
原来的部分名称匹配也命中同名操作按钮。现在先调窗口，按组名前缀找到第五层按钮，
按 Tab 后核对对应操作按钮，再聚焦刷新控件。三处均用 AT-SPI 核对焦点和控件完整
位于网页可视范围。900×560 和 1280×800 的明暗四种组合全部通过。五层创建、重复名
恢复、移动取消与确认、同级排序、冲突复核、删除后子组保留和桌面重开均通过。
操作前后各一次加密备份独立还原，分别核对父组、顺序、修订和成员。私有显示和临时
目录已回收。共享 WSLg 的 X0 仍缺失。

独立 WebKitGTK 探针返回的 `PerformanceObserver.supportedEntryTypes` 缺少 `longtask`。
Linux 万行交互仍需实测，并取得主线程任务时长证据。长任务缺少计时数据时保持待验。

### 42.2. EW23／EW25 千行预览与虚拟列表开销（2026-12-15）

沿原移组面板保留全部条目，仅挂载可视行和缓冲区，表格声明总行数与每行索引。
滚动区域支持键盘，移组／撤销仍提交完整 ID 集并核验全部回执。主环境表原来在每次
列表变化后先挂载 150 行再缩回屏幕范围，现在按当前高度计算。缓存筛选、权限范围
核验、组内排序和位置索引；真实状态／成员／权限变化仍更新。移除重复的计时逻辑与
两平台造数，复用同一个事件到界面反馈观察器和 SQLite 数据集。测试的隔离构建参数
统一为 `--build-ui`，由 `FURY_WORKSPACE_INDEX` 核对真实入口，既有安装与 dist 不变。

最终前端 `index-Ctj8l303.js`，Windows 机器、引擎和样本方法沿本节。如下是新增
双主题键盘预览回归同次运行的数据，单位 ms。长任务观察器可用，交互阶段零记录。

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 49 | 37 | 45 | 49 |
| 折叠 | 20 | 31 | 37 | 48 | 49 |
| 排序 | 20 | 26 | 26 | 31 | 33 |
| 移组预览 | 3 | 18 | 17 | 18 | 18 |
| 确认反馈 | 3 | 13 | 13 | 13 | 13 |

主表渲染峰值 31 行，千行预览挂载不足 80 行；双主题键盘到第 1,000 条再返回第一条，
Tab 保持在对话框内。三轮真实移组／恢复后，SQLite 全部成员与环境记录一致。正常
工作台原生回归通过收藏／视图／列、批量取消／冲突／重试／撤销、偏好恢复、重启和
1k／10k 列表。10k 读取刷新 1,370 ms，18 行，搜索／滚动／筛选恢复 55 ms。分组回归
通过实时状态排序冻结、拖拽、五轮 Home／End、总览和重启，10k 刷新搜索流程 277 ms。

Linux 使用同一前端，私有 Xvfb、WebKitGTK 2.52.6、软件渲染、1280×800。观察器只在
隔离构建中加载，用辅助功能文档标题回报计时，不改业务控件或请求。原生键盘和 AT-SPI
驱动真实应用。输入 `Scale 0` 后交替补入／退格 `9`，各 20 次排序、筛选、折叠。
20 个样本含第一次，预览和保存各三次。Windows 和 Linux 筛选词不同，分开记录。

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 136 | 175 | 294 | 306 |
| 折叠 | 20 | 180 | 144 | 249 | 263 |
| 排序 | 20 | 107 | 140 | 174 | 195 |
| 移组预览 | 3 | 56 | 51 | 56 | 56 |
| 确认反馈 | 3 | 39 | 39 | 43 | 43 |

三轮移动／恢复、键盘滚到预览首尾、完整 SQLite 环境与成员记录核验通过。清理先于
阈值断言完成，命令因折叠超过 150 ms 退出 1，保留失败。窗口内计时首个基线在核验
期间遍历辅助功能树，预览 699 ms；移除该遍历并按可视行渲染后为上表结果。未优化
虚拟范围的中间版本折叠最慢 331 ms，修改范围后一次为 222 ms，最终为 263 ms，
不删除慢样本。Linux 折叠和主线程>200 ms 的独立证据仍开放，EW23–26 父项不关闭。

本轮曾把缓存 Hook 放在启动提前返回之后，真实启动复现空白，现均移至提前返回之前。
重启测试改为等待真实作用域读取；启动桥用 Playwright 原生等待以应对首次导航。
计时器回归覆盖无事件、延迟 DOM 与缺结果超时；构建注入验证拒绝重复注入和缺少 head。
类型／未使用项、工作台逻辑与 Hook 检查、Python 检查通过。环境构建目录和本轮原生
数据目录回收，历史证据保留。Linux 的 `--build-ui` 在隔离目录完成编译，
按测试模式加入计时与缩放检查。复测使用本机已有的工具链、依赖和测试 Agent。
在 WSL 中复用 Windows 安装的 `desktop/node_modules` 时先运行 `export FURY_UI_NODE=node.exe`。
原生 Linux 依赖使用默认的 `node`。

```sh
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/fury-cargo-target}"
export RUSTUP_TOOLCHAIN=1.100.0
python3 -B tools/verify-group-tree.py --agent "$CARGO_TARGET_DIR/debug/fury-agent" --desktop "$CARGO_TARGET_DIR/debug/fury-desktop" --core /tmp/missing-core --build-ui --group-scale
```

`--build-ui` 只在构建子进程里设置 `TAURI_CONFIG`。复用上次带计时模块的桌面时，
省去 `--build-ui`。前端源码变化后重新构建。构建和清理验证见 §42.8。

### 42.3. EW23／EW25 折叠性能闭环与原生主线程记录（2026-12-15）

本次补齐主线程记录并修复可复现的筛选／列表开销；§13 分组性能的重复运行稳定性
仍待验，父任务受 §15 其他条件约束。真实偏好
保存会重新归一化收藏数组，导致折叠也重新执行万行筛选。回归先复现该问题，再在
归一化后复用内容相同的原数组；真正增删收藏仍触发更新。虚拟列表的重置和滚动原来
使用不同范围公式，折叠后多收缩一次；现在复用同一计算。数据分组与个人折叠／排序
分开计算，未受影响的分组复用原行序与成员键。缓存随真实数据、排序、代理及权限
依赖更新，弱引用不保留旧项目。没有改变业务 rank、共享成员或数据写入规则。

Windows 最终入口 `index-D59tHjaq.js`，硬件、引擎、窗口和造数方法沿 §42。
以下数值为 ms；长任务观察器可用，本次交互阶段零记录。

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 36 | 31 | 36 | 38 |
| 折叠 | 20 | 28 | 21 | 28 | 28 |
| 排序 | 20 | 15 | 15 | 17 | 19 |
| 移组预览 | 3 | 14 | 12 | 14 | 14 |
| 确认反馈 | 3 | 11 | 11 | 11 | 11 |

主表 DOM 峰值 19 行；双主题千行预览键盘首尾／焦点、三轮移组恢复及完整 SQLite
记录一致。普通工作台的收藏、保存视图、列、批量冲突／重试／撤销、偏好恢复、原生
重启通过。10k 刷新／读取／渲染 1,249 ms，18 行；搜索／滚动／恢复 44 ms。最终
分组回归含实时状态排序冻结、拖拽、五轮跨虚拟切片 End／Home 和总览，10k 流程
141 ms。Linux 原生五级树、两主题两尺寸焦点、重启、独立备份恢复再次通过。

Linux 使用相同产品源码的普通 Vite 生产构建，保留隔离计时观察器；私有 Xvfb、
WebKitGTK 2.52.6、1280×800、软件渲染。一次完整 `--group-scale --group-trace` 退出 0：

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 133 | 117 | 156 | 178 |
| 折叠 | 20 | 80 | 81 | 106 | 112 |
| 排序 | 20 | 101 | 112 | 138 | 140 |
| 移组预览 | 3 | 88 | 35 | 88 | 88 |
| 确认反馈 | 3 | 23 | 23 | 27 | 27 |

原生 WebKit 时间线为 3,212 条记录／10,310 个带起止时间的区间，最长 104.67 ms，
没有 >200 ms 的区间。它记录实际脚本／事件／渲染区间，不用轮询延迟代替主线程
记录。只启动 Timeline 时返回全零，现初始化 Page 域后再启动记录；全零／空记录
显式失败。实际命令入口另测有效记录、零时钟、协议错误和提前断连，均符合退出码。
三轮移组恢复、预览键盘首尾、完整 SQLite 数据及隔离资源回收均通过。

随后为核对加载身份，在同一二进制再跑原命令，时间线实读
`tauri://localhost/assets/index-D59tHjaq.js`。宿主 CPU 同期为 100%，主要占用进程不属于
本任务验证器，未终止它们。这次结果如下，折叠仍失败，命令退出 1；不能只取上次
成功结果关闭性能分支。原生区间最长 181.675 ms，4,154 条记录／12,781 个计时区间，
仍无 >200 ms 区间。环境数据读回和隔离目录回收通过。

| 操作 | 次数 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 筛选 | 20 | 126 | 111 | 147 | 167 |
| 折叠 | 20 | 93 | 101 | 158 | 256 |
| 排序 | 20 | 196 | 135 | 248 | 384 |
| 移组预览 | 3 | 99 | 97 | 99 | 99 |
| 确认反馈 | 3 | 62 | 50 | 62 | 62 |

剩余观察由开发侧复测：在宿主资源可用时记录负载并复核 20 次折叠最大值，保留当前
超时证据；若仍超过 150 ms，继续对照原生时间线定位。宿主／其他工作负载的持有人
负责释放 CPU，本任务只回收自身进程。该环境因素是观察结果，不宣称已证明全部慢
样本都由负载造成。

保留 §42.2 的 263 ms 失败与本轮中间失败：诊断构建折叠最大 320／209／254 ms；
普通构建在成员键缓存修复前最大 151／165 ms。未放宽 150 ms 阈值，也未删除慢样本。
这些记录用于定位开销，最终表格对应新增修复后的完整运行，不混合挑选各阶段最快值。

Windows 复测命令沿 §42，`--build-ui` 生成当前隔离入口。Linux 沿 §42.2 的环境设置，
执行下面的命令。Linux Node 18 使用现有 undici，较新 Node 使用内置 WebSocket。
调试端口只绑定隔离进程的随机回环端口，记录进程和连接在成功／失败后均退出。

```sh
python3 -B tools/verify-group-tree.py --agent "$CARGO_TARGET_DIR/debug/fury-agent" --desktop "$CARGO_TARGET_DIR/debug/fury-desktop" --core /tmp/missing-core --build-ui --group-scale --group-trace
```

TypeScript 严格未使用项、工作台逻辑／Hook、时间线正反例、Python lint／format 和
diff 检查通过。仅回收本轮已退出的隔离数据／构建；一个空目录的删除被宿主策略
拦截，按 [DECISIONS.md](DECISIONS.md) 保留。§13 的其他场景与 EW23–26 父验收继续开放。

### 42.4. EW23／EW25 分组布局、键盘与列表性能（2026-12-16）

页面缩放暴露了三个布局问题。Windows 900×560 放大到 150% 时，`100vh` 导致主面板
上移 280 px。仅改高度后，换行工具栏又将列表挤到零高度。现在根布局使用包含块高度，
主面板内部滚动并保留列表的最小可用高度。WebKitGTK 的覆盖式滚动条在侧栏右侧截走
21 px 的点击，五层操作按钮虽有焦点却命中导航容器。侧栏为滚动条留出空间，同时收紧
树的缩进。主表和移组预览改用 `offsetHeight` 与占位行、滚动位置保持同一坐标系。
修复前 150% 千行主表实际行高 69 px，表高 102,334 px。预览行高 62 px，表高 91,811 px。
移组弹窗现在受遮罩尺寸约束，列表可在弹窗内滚动。

分组排序的深度优先遍历同时计算直接子组和子树人数，删除确认仍只统计直接成员和
直接子组。列表按父组计算同级边界，环境行用完整序列的相邻项判断首尾。轮询时按键
比较次序，焦点冻结期间只有次序改变才建立行索引。同样行数下的归属变化立即生效。
缓存标签、阶段计数和已选可见行，移除重复位置表、逐次序列化和重复选择统计。
列表折叠不再刷新整棵导航树。偏好写入按当前操作者读取最新值，侧栏操作保留期间的
列表折叠和个人排序。真实 Hook 用例先复现 `Table fold invalidated the navigation tree`，
再验证同一会话的引用复用、连续写入和 A→B→A 的旧回调失效。

沿用 §42 和 §42.3 的机器、方法及门槛。每行依次为首次／p50／p95／最大，单位 ms。
筛选、折叠和排序各 20 次，移组预览和确认反馈各 3 次。入口省略 `index-` 与 `.js`。
Windows 使用 WebView2 150.0.4078.99。下表保留旧入口复测及每次中间结果。

| 入口与平台 | 筛选 | 折叠 | 排序 | 预览 | 确认 | 整轮结果 |
| --- | --- | --- | --- | --- | --- | --- |
| D59tHjaq GTK | 130/129/166/176 | 84/96/129/137 | 104/94/117/133 | 58/47/58/58 | 27/24/27/27 | 通过，§42.3 的 256 ms 仍保留 |
| D3838j9D GTK | 216/184/256/280 | 155/110/155/163 | 97/104/127/135 | 56/35/56/56 | 23/17/23/23 | 折叠超时 |
| DAQH69Wi Win | 36/29/36/38 | 17/13/18/18 | 13/13/17/18 | 16/14/16/16 | 9/9/10/10 | 通过 |
| DAQH69Wi GTK 1 | 101/90/105/108 | 81/81/89/114 | 91/100/128/198 | 44/34/44/44 | 24/21/24/24 | 通过 |
| DAQH69Wi GTK 2 | 99/96/107/114 | 85/82/92/93 | 90/90/131/134 | 47/38/47/47 | 15/17/19/19 | 通过 |
| 4vFf5xzE Win 1 | 36/30/37/39 | 17/14/18/20 | 16/14/18/19 | 15/13/15/15 | 11/10/11/11 | 通过 |
| 4vFf5xzE GTK | 121/134/188/208 | 110/110/151/160 | 172/178/214/232 | 56/54/56/56 | 27/27/31/31 | 折叠超时 |
| 4vFf5xzE Win 2 | 37/24/35/37 | 12/12/13/14 | 12/12/14/16 | 14/11/14/14 | 8/10/11/11 | 新增的预览行高检查失败 |
| BgxkbM8X Win | 39/22/28/39 | 12/13/17/20 | 13/13/17/20 | 15/11/15/15 | 9/9/9/9 | 通过 |
| BgxkbM8X GTK | 213/126/180/213 | 153/94/145/153 | 121/133/226/240 | 75/60/75/75 | 23/24/27/27 | 折叠、主线程超时 |
| BoGyGBe6 GTK 1 | 267/173/270/287 | 105/140/173/206 | 118/117/158/168 | 85/60/85/85 | 29/29/34/34 | 折叠超时 |
| BoGyGBe6 Win | 35/24/31/35 | 12/13/18/18 | 14/13/17/18 | 14/14/15/15 | 10/10/11/11 | 通过 |
| BoGyGBe6 GTK 2 | 92/102/128/137 | 83/83/113/121 | 115/97/139/204 | 55/41/55/55 | 19/19/20/20 | 通过 |
| BoGyGBe6 GTK 3 | 99/98/116/122 | 115/83/119/120 | 101/91/114/197 | 49/38/49/49 | 27/27/30/30 | 通过 |

WebKit 原生时间线统计嵌套区间。`BgxkbM8X` 的三个超限区间分别为同一次渲染帧、
事件分派和函数调用。宿主 CPU 每两秒取一次样，记录次数、平均值与范围。Windows
各轮虚拟行峰值 19，长任务观察器未记录长任务。Windows `4vFf5xzE` 第一轮 CPU
13 次、均值 73.2%、范围 59.6%–81.5%，`BoGyGBe6` 为 15 次、63.6%、48.1%–74.8%。

| GTK 入口 | 记录／计时区间 | 最长 ms | 超过 200 ms 的区间 | 宿主 CPU 次数／均值／范围 (%) |
| --- | --- | ---: | ---: | --- |
| D59tHjaq | 3208/10290 | 94.595 | 0 | 54/59.7/37–82 |
| D3838j9D | 3303/10324 | 138.042 | 0 | 62/74.0/42.5–98.7 |
| DAQH69Wi 1 | 3134/9936 | 69.732 | 0 | 51/56.5/33.2–89.6 |
| DAQH69Wi 2 | 2982/9544 | 58.206 | 0 | 45/39.6/22.2–81.6 |
| 4vFf5xzE | 3911/11720 | 97.947 | 0 | 70/75.7/41.8–98.9 |
| BgxkbM8X | 4007/11900 | 271.334 | 3 | 68/75.0/55.1–96.0 |
| BoGyGBe6 1 | 3885/12028 | 180.497 | 0 | 75/88.3/58.3–100 |
| BoGyGBe6 2 | 3275/10367 | 92.976 | 0 | 56/58.6/37.1–81.9 |
| BoGyGBe6 3 | 3253/10279 | 92.954 | 0 | 55/56.3/27.7–84.5 |

生产前端入口均核对为 `index-BoGyGBe6.js`。GTK 第 1 轮桌面 SHA-256 前缀 `62f4ef34`，
增加测试端分段计时后第 2、3 轮共用 `84e3576ca89bce26ddceb8b8020da568a0c3df0728c46fe729be77efd4167cc5`，
Agent 前缀 `a3a1e478`。总耗时仍从事件到观察到结果后的下一帧。两轮最慢折叠的
结果首帧／下一帧间隔分别为 54/67 与 47/73 ms，整个场景点击事件分派最长分别
53.491 和 59.794 ms。两轮均通过 §13 分组性能指标，并逐轮验证三次千行移组和恢复，
SQLite 最终 10,000 条归属一致。首轮超时时另一次宿主采样显示内存使用率 96.9%，
后两轮分别为 49.7%–55.6% 和 56.5%–65.0%。现有结果支持这两次负载下的重复验收，
高负载下仍有超时风险，数据不足以把所有延迟归因于宿主。

Windows 普通工作台千行／万行刷新、读取和渲染用时 218/1445 ms，各挂载 18 行。
分组万行刷新、搜索和到尾合计 367 ms，挂载 16 行。该组合旅程单独统计。保存视图、
阶段计数、折叠清空选择、总览仅选择可见成员、冲突重试与撤销、真实拖拽、同数移组、
跨虚拟切片首尾和独立折叠设置重启读回通过。Windows 主表 150%/200% 中段与首尾、
移组预览双主题 100%/150%/200% 边界、千行首尾、Tab 留在弹窗、关闭预览零写入通过。

Windows 与 GTK 树形分组各 12 组，共 24 组，均覆盖深浅主题、900×560 和 1280×800、
页面 CSS 缩放 100%/150%/200%。核对五层叶节点、Tab 到操作按钮、刷新分组的实际焦点、
中心与四侧点击命中和页面边界。8 处文字按计算样式逐层合成背景，浅色最低 4.74:1，
深色最低 5.36:1。此处测量页面缩放和文字颜色，系统 DPI 和其他页面另验。两端均完成
真实建树、层级移动、删除后子组提升、重开、独立备份还原和隔离进程回收。

Windows 执行 `tools/verify-group-tree.py --build-ui` 与 `tools/verify-profile-workspace.py --build-ui`
的普通、`--groups`、`--group-performance` 模式，均指定测试 Agent 和桌面。GTK 沿 §42.2
构建独立前端，测试模块仅嵌入该构建。性能命令沿 §42.3，树形视觉另行执行以下命令。

```sh
python3 -B tools/verify-group-tree.py --agent "$CARGO_TARGET_DIR/debug/fury-agent" --desktop "$CARGO_TARGET_DIR/debug/fury-desktop" --core /tmp/missing-core --build-ui --group-zoom
```

本节完成分组布局、键盘、预览和重复性能观测。EW23–26 仍按 §15 原始范围验收。

### 42.5. EW23–25 千行移组首尾与万行折叠焦点（2026-12-16）

GTK 深色 900×560、200% 下，千行预览按 End 后焦点仍在滚动区，实际只挂载第
946–964 行。滚动位置 60,969、高度 94、内容高度 64,033，距末端 2,970 个逻辑像素，
`Scale 00999` 未显示。重新估算行高改变了占位高度。主表与移组预览现共用
`useRowWindow`，分别沿用 150／80 行阈值和 12／8 行缓冲。滚到末端后，切片或行高
变化保持末行可见，主动滚离、定位排序结果或总数变化会释放末端定位。Home／End
及 Ctrl 组合键只在滚动区本身有焦点时处理。行内排序键仍由排序控件处理。

`g_uKvb4A` 另有可复现的焦点丢失。滚过 1,000 个成员，按 Enter 折叠第二组，列表回到
`scrollTop=0`，原按钮被移出 DOM，表格尺寸监听器重挂一次。现按键和位置保留折叠
标题，改序仍按持久化行键恢复焦点。监听器在同一虚拟表上复用，按当前总数和行高
更新范围。Windows 两种尺寸各折叠再展开，按钮焦点和实际点击位置均保留，重挂 0 次。
折叠后重用可见成员数组，按各组长度计数，项目标题不重复计入。同步生成行和排序键，
移组预览复用成员权限及变化集合。总览覆盖 6 条中选 2 条、筛选剩 1 条、全部命中项
折叠剩 0 条、重开和清除筛选，旧选择均按操作语义清空。

沿用 §42–42.4 的机器、窗口、隔离数据集、首次和热操作口径。每轮依次列首次／p50／
p95／最大，单位 ms，次数 20／20／20／3／3。保留旧入口、过渡构建和失败样本。

| 入口与平台 | 筛选 | 折叠 | 排序 | 预览 | 确认 | 整轮结果 |
| --- | --- | --- | --- | --- | --- | --- |
| BoGyGBe6 GTK 4 | 129/152/183/316 | 220/138/172/220 | 141/218/605/607 | 188/61/188/188 | 92/30/92/92 | 折叠、排序、预览、主线程超限，200% 末行失败 |
| Bak4wOgp Win | 36/33/45/48 | 23/20/24/28 | 22/20/22/23 | 24/12/24/24 | 9/9/10/10 | 性能通过，末端偏移检查失败 |
| BgpSb34Z Win | 37/27/34/37 | 11/12/14/15 | 14/12/15/17 | 15/11/15/15 | 8/10/10/10 | 性能通过，末行底边检查失败 |
| C3DND9Ku Win | 46/25/35/46 | 16/12/16/21 | 13/14/18/20 | 22/15/22/22 | 12/10/12/12 | 通过 |
| C3DND9Ku GTK | 100/112/160/171 | 141/86/141/154 | 62/92/147/149 | 48/43/48/48 | 19/16/19/19 | 折叠超 4 ms |
| g_uKvb4A GTK 1 | 115/102/117/127 | 72/84/96/139 | 100/96/142/205 | 58/56/58/58 | 18/18/22/22 | 通过 |
| g_uKvb4A GTK 2 | 160/105/178/179 | 76/87/119/162 | 97/120/184/198 | 93/55/93/93 | 32/27/32/32 | 折叠超 12 ms |
| Bse02mbD Win | 32/23/32/37 | 12/11/15/15 | 16/14/16/17 | 17/11/17/17 | 9/10/10/10 | 通过 |
| Bse02mbD GTK 1 | 103/103/144/155 | 69/69/101/118 | 102/115/163/194 | 52/44/52/52 | 17/16/17/17 | 通过，含预览缩放 |
| Bse02mbD GTK 2 | 29/92/106/113 | 65/67/106/112 | 161/96/114/161 | 52/37/52/52 | 17/17/17/17 | 通过 |

本节宿主 CPU／内存每秒采样一次。Windows 长任务观察器各轮均无记录。GTK 沿用
WebKit 时间线的嵌套区间口径，末列为最慢折叠的结果首帧／后续帧。

| 入口与平台 | 记录／计时区间 | 最长 ms | >200 ms 区间 | CPU 次数／均值／范围 (%) | 内存范围 (%) | 折叠分段 ms |
| --- | --- | --- | --- | --- | --- | --- |
| BoGyGBe6 GTK 4 | 4374/12777 | 236.893 | 7 | 105/91.1/67.6–100 | 59.5–79.8 | 130/90 |
| Bak4wOgp Win | — | — | 0 | 31/65.2/33.4–100 | 75.8–83.8 | — |
| BgpSb34Z Win | — | — | 0 | 27/45.0/28.3–65.6 | 80.1–83.7 | — |
| C3DND9Ku Win | — | — | 0 | 30/61.1/27.7–86.1 | 62.5–68.2 | — |
| C3DND9Ku GTK | 2905/9031 | 110.668 | 0 | 118/55.1/21.9–88.8 | 61.4–78.9 | 81/72 |
| g_uKvb4A GTK 1 | 3182/9653 | 77.421 | 0 | 121/58.3/26.7–92.8 | 67.9–85.9 | 67/72 |
| g_uKvb4A GTK 2 | 3366/10046 | 103.080 | 0 | 109/63.9/31.6–94.8 | 59.1–72.4 | 67/95 |
| Bse02mbD Win | — | — | 0 | 30/55.3/18.7–79.9 | 56.7–64 | — |
| Bse02mbD GTK 1 | 3038/9364 | 76.379 | 0 | 124/58.3/26.7–95 | 66.1–72.8 | 66/52 |
| Bse02mbD GTK 2 | 2939/9122 | 146.055 | 0 | 89/45.2/21.9–75.5 | 65.3–70.3 | 59/53 |

两次 `g_uKvb4A` 的最长点击分派为 66.949／66.294 ms，桌面 SHA-256
`c6551fed5ce312b21597eddff8491b1d07dd5262ddc8a282c7dd7eaf81e19647`。最终入口
`index-Bse02mbD.js` 在 WebView2 和 GTK 时间线均实际读到。GTK 桌面 SHA-256
`5f44c4b511d549fc540ddcf0c01ed488fbf376506877b370704318baafeffa37`，Agent
`a3a1e47810996ae9f446f3860a5aa95aea56c651a71391614000280118f093bd`。最长点击
分派 44.704／47.109 ms。两轮都满足 §13 当前分组门槛。负载和帧等待随运行波动，
持续高负载下的稳定性仍待观察。各轮独立计时，未改阈值。

最终两端预览各 12 组，覆盖两主题、两窗口和 100%／150%／200%。Windows 分数缩放
下整数滚动高度各自取整，现直接比较末行和容器的实际边界。连续两帧核对首尾行号、
焦点、名称上中下三处命中、挂载行数和弹窗边界，之后才执行可能滚动的辅助功能查找。
Tab 到关闭并按 Enter 后，版本、组和成员快照一致。每轮性能另验三次千行移组和恢复，
最终 10,000 条归属与原始环境记录一致。两端五层树形导航另有 24 组通过，浅色最低
4.70:1、深色最低 5.36:1，实际重开和独立备份恢复通过。Windows 主表峰值 19 行，
分组刷新／搜索／末端 210 ms，排序键盘五轮首尾往返及持久化焦点通过。普通工作台
1,000／10,000 条刷新读取渲染 195／1,327 ms，均挂载 18 行。

Windows 沿 §42.4，`--group-performance` 顺带验证两种尺寸，也可用 `--preview-zoom`
独立复测。GTK 沿 §42.2 构建，在 §42.3 的 `--group-scale --group-trace` 后添加
`--preview-zoom` 或单独使用该选项。树形 `--group-zoom` 使用独立数据集。各自隔离的
构建、进程和数据根已回收。EW23–26 仍按 §15 的原始依赖验收。

### 42.6. EW23–25 Windows 工作台重启与资源回收（2026-12-16）

故障回归先复现两种错误。工作台第二次启动 Agent 后才核验第一次的 WebView 退出。
分组树第二次启动失败后，对上个 PID 重复执行了两次释放检查。两个入口现在共用
`close_windows_desktop`，在重用目录之前等待当前桌面和对应 WebView 退出，移除固定
半秒等待。关闭请求异常时仍等待真实进程退出。最终退出超时或释放检查失败会中止重启，
日志和 Agent 各自收尾。保留临时根、精确目录、父进程、创建时间及命令行核验。

`python -B tools/test-fixture-cleanup.py -v` 共 37 项，Windows 通过 24 项、跳过 13 项，
Ubuntu 通过 23 项、跳过 14 项。9 项新增回归覆盖重启次序、二次启动失败、已退出、
关闭命令异常、等待超时、越界目录、日志释放和失败传播。四个 Python 文件语法和 Ruff F/E9 通过。

Windows 隔离构建 `index-Bse02mbD.js` 下，普通工作台、`--groups`、`--preview-zoom`
和分组树 `--build-ui` 全部退出 0。重启后实际读回视图、列、收藏、五层树及排序，
两次独立备份恢复一致。普通列表 1k/10k 读取与渲染 209/1168 ms，各挂载 18 行。
分组 10k 刷新、搜索和到尾合计 312 ms，挂载 16 行。两尺寸双主题三档缩放下的预览
保留全部 10,000 个成员。退出后本轮匹配数据根和 WebView 均为零，原有进程及历史目录保留。

### 42.7. EW23–25 保存视图、菜单焦点和筛选首帧（2026-12-16）

之前删除视图时，删除按钮随视图一起消失，键盘焦点丢失。列菜单和排序菜单按 Esc 后
也没有回到打开菜单的控件。现在取消删除保留视图，焦点回到删除按钮。确认删除后
焦点回到保存视图选择框。两个菜单共享 Esc 和焦点移出处理，点击复选框标签仍能切换列。

分组总览中，搜索只剩一条结果并选中，清空搜索后首次恢复六行时，旧选择和批量工具栏
仍在。用 `MutationObserver` 记录首次恢复六行的 DOM，修复前为 `{bulk:true,picked:1}`，
修复后为 `{bulk:false,picked:0}`。五个筛选条件、清空和应用视图共用同一次状态更新
清除选择。应用视图只复制筛选字段。项目和操作者切换仍按列表所属范围清除选择。

`node tools/verify-profile-workspace.mjs --hooks` 核对取消时偏好完全一致、确认后只删除
选中的视图、项目缺失提示消失和焦点落点。Windows 用 `--build-ui` 的普通、`--groups`、
`--preview-zoom`、`--group-performance` 和树形流程。Ubuntu 用 §42.2 的构建和 §42.4 的
`--group-zoom`，另跑 `--group-scale --group-trace --preview-zoom`。两端入口均为
`index-DdczO0X2.js`。GTK 桌面 SHA-256 为
`7c5c3043c1d4d1d679bb22a0fec629479b4697098af730750bf3e55b7841e8db`，Agent 与 §42.5 一致。

两端原生键盘均通过列菜单、取消及确认删除和排序菜单。Windows 核对双主题列偏好和
环境顺序，GTK 重开核对列勾选、组顺序和版本。两端五层树与千行移组预览分别通过
24 组尺寸、主题和缩放组合。实际重启、独立备份恢复及三次千行移组和恢复通过，
各自保留全部 10,000 条原始归属。Windows 普通列表千行／万行读取渲染 218／1508 ms，
均挂载 18 行。分组万行刷新、搜索和到尾共 155 ms，挂载 16 行。

| 万行分组，毫秒 | 筛选 p50／p95 | 排序 p50／p95 | 折叠最大 | 移组预览／确认最大 | 主线程 >200 ms |
| --- | --- | --- | --- | --- | --- |
| Windows | 30／41 | 16／19 | 20 | 20／10 | 0 |
| GTK | 91／121 | 87／119 | 94 | 48／24 | 0 |

筛选、排序和折叠各 20 次，移组 3 次。Windows 主表峰值 19 行。GTK 时间线 3,082 条
记录、9,425 个计时区间，最长 74.965 ms。保留 §42.5 的历史慢样本。独立测试数据和
进程已回收。GTK 构建目录的宿主清理等待见 DECISIONS。EW23–26 按 §15 保留原验收条件。

### 42.8. EW23–25 GTK 隔离构建与回收（2026-12-16）

此前 Linux 的 `--build-ui` 以退出码 2 拒绝运行，手工构建目录需要单独清理。现在
Windows 预览服务和 Linux 桌面共用 Vite 构建命令。Linux 在临时目录构建前端并按需
加入测试模块。Cargo 离线编译 `$CARGO_TARGET_DIR/debug/fury-desktop`，退出后回收前端
目录，再创建私有图形会话。保留 Cargo 缓存和独立 Agent。桌面路径不符或 WSL 路径
转换结果为空时，在调用 Vite 前报错。§42.7 的旧目录仍由宿主处理。

`tools/test-fixture-cleanup.py` 新增 5 项，共 42 项。Windows 通过 29 项、跳过 13 项，
Ubuntu 通过 28 项、跳过 14 项。覆盖有无计时模块、Vite 失败、插入测试模块失败、
Cargo 失败、缺少编译产物、目标不符和空路径。另用 `/usr/bin/false` 模拟前端命令失败，并用隔离普通
文件占用 Cargo 构建目录路径。两个实际命令均退出 1，均未启动桌面，新增构建目录为零。

Windows 普通工作台 `--build-ui` 与分组树 `--build-ui --native-only` 通过。Ubuntu 通过
`--build-ui --group-zoom` 和 `--build-ui --preview-zoom`，各 12 组。前者验证键盘焦点、
五层树、备份恢复和重启，后者确认预览关闭后 10,000 条原始归属一致。

同一 GTK 插桩构建运行 `--group-scale --group-trace`。原生入口 `index-DdczO0X2.js`，
桌面 SHA-256 `43eef237d202ffa057b0561cde5da4ab9162ac2fb0615a931e6fa151bcfd9987`，
Agent SHA-256 `a3a1e47810996ae9f446f3860a5aa95aea56c651a71391614000280118f093bd`。
各操作按首次／p50／p95／最大记录，单位 ms。20 次筛选 50／123／160／189，
20 次折叠 76／74／99／100，20 次排序 90／96／139／213。3 次千行移组预览
71／44／71／71，确认反馈 20／19／20／20。原生时间线 2,978 条记录、9,212 个计时区间，
最长 111.547 ms，无超过 200 ms 的区间。三轮恢复后 10,000 条归属与原值一致。
测试数据目录、进程和私有 X11 会话回收通过。§13 与 §15 的其余验收条件保留。

### 42.9. EW23–25 分组操作焦点与切换项目后的刷新（2026-12-16）

Windows 原生桌面先复现了两个问题。在 `index-DdczO0X2.js` 中按 Esc 后，操作按钮仍为
`aria-expanded=true`。在 `index-B9a9z-Ek.js` 中，另一客户端改名后，五秒轮询禁用了
焦点所在的菜单项。现在 Esc 关闭当前一层，取消删除会回到删除按钮，再按 Esc 回到
该组的操作按钮。编辑后按组 ID 找回按钮。若组被删除或按钮随分支折叠而隐藏，则回到
“全部分组”。用户已移到其他控件时保留其选择。已有数据的后台读取保持控件可用，
首次读取和手动刷新保留加载状态。保存仍核对版本，发起写入时作废未完成的旧读。

Edge StrictMode 的 `node tools/verify-profile-workspace.mjs --hooks` 另复现两次错误。
旧回调可替换当前读取。加入每次进入页面独立的请求标识后，仍有一次返回 A 时卡在加载中。
原因是 A 保存冲突后，B 首次读取尚未结束就切回 A，原冲突标记阻止了新的首次读取。
现随页面离开释放该标记。同一页面内，409 后复核遇到 503 仍暂停自动读取。新测试也覆盖
慢读不重叠、迟到读写、切回同一操作者、卸载、503 保留快照与 403 清除快照。错误码与
响应时序由测试注入。原生冲突后显式复核仍按 §27 操作。类型检查、两份 JS 语法与 Python
Ruff 检查通过。分组读写和总览共用访问丢失判断，删除旧的请求计数器和重复状态判断。

最终两个桌面均加载 `index-Dj3bGjpg.js`。Windows 沿 §42 的 `--build-ui` 分别验证树形
`--native-only`、`--groups` 和 `--group-performance`。Ubuntu 沿 §42.8 运行
`--build-ui --group-zoom`，同一构建再运行 `--group-scale --group-trace --preview-zoom`。
GTK 桌面 SHA-256 为 `c478bc8f1fb0ccfae980a5e9aeef2c70aabcba6e49dd37e350f2020cba606132`，
Agent 与 §42.8 相同。两端通过独立客户端改名期间的菜单焦点、取消后快照不变、移动、
改名、删除、重启与独立备份恢复。Windows 另验证顶层新建和折叠后取消。两端各通过
12 组树形和 12 组千行预览的主题、窗口、缩放组合。树形最低对比度浅色 4.74、深色 5.36。

Windows 万行分组刷新、搜索和到尾共 152 ms，挂载 16 行。在含 1,000 条记录的分组中用键盘调整顺序，首尾往返
五轮后焦点和顺序均保持。两平台性能测试串行执行，口径同 §42，单位 ms，每格依次为
首次／p50／p95／最大。

| 平台 | 筛选 20 次 | 折叠 20 次 | 排序 20 次 | 预览 3 次 | 确认 3 次 |
| --- | --- | --- | --- | --- | --- |
| Windows | 38/26/36/38 | 13/14/18/22 | 15/13/16/18 | 19/15/19/19 | 8/9/10/10 |
| GTK | 93/91/104/108 | 70/62/89/100 | 86/85/114/135 | 51/38/51/51 | 18/18/20/20 |

Windows 主表峰值 19 行，长任务观察器未记录长任务。GTK 时间线 2,727 条记录、
8,695 个计时区间，最长 55.508 ms。两端每轮移动并恢复 1,000 条，共三轮。SQLite 核验
10,000 条原归属全部一致。测试数据、进程和私有 X11 已回收。§42.7 的旧目录仍需宿主
处理。使用说明已同步到[英文](../19-guide.md)和[俄文](../19-guide.ru.md)指南。

## 43. EW23–25 网站记录地址显隐与快照回收（2026-12-16）

沿 §32–33 的 T03、T06 验证地址只在用户选择的当前页可见。原来按 Enter 隐藏时，面板再次
请求服务。请求挂起后，查询参数和片段仍留在页面。另一条复现中，显示请求返回时剩余
整秒为 0，界面仍显示了完整地址。现在面板保留服务给出的脱敏页，按隐藏键直接还原，
保留路径里的 `%3F`。翻页、换视图先隐藏，读取失败也保持脱敏。分页和显示均沿用同一
快照的最早到期时间，剩余 0 秒时不再显示完整地址。

`tools/verify-cookie-panel.mjs` 使用实际组件与模拟传输。覆盖断网隐藏无请求、分页失败、
显示中和请求中的到期、取消竞态、撤权再授权后迟到的旧请求，以及环境停止、记录缺失、
共享数据权限变更或暂时失联。14 个快照分别释放一次。键盘测试还复现了到期按钮失焦后
焦点落到文档的问题。现由“重新读取”接收失效按钮的焦点，已移到“关闭”的焦点保留。

以下两组使用临时环境中的 140 条合成 `check.invalid` 记录、真实 SQLite、Agent 和原生
桌面。桌面测试启动前写入临时历史库，结束后逐字节核对原库。未启动环境浏览器。
双核真实导航和团队服务证据仍见 §32–33。

- Windows 运行 `python -B tools/verify-profile-workspace.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --build-ui --activity`。
  调试桌面加载隔离构建 `index-CYQoZgol.js`。900×560 和 1280×800 均通过明暗主题、
  Enter 隐藏、前后翻页、当前网页切换、主机详情、搜索联动与关闭重开。1280 下真实等待
  两分钟后，100 条地址恢复脱敏，翻页与显示按钮禁用，焦点回到重新读取，重读仍脱敏。
- Ubuntu 复用 §42.8 的 `build_gtk` 构建，关闭计时插桩。桌面 SHA-256
  `d6024e2f4092146efdc7e4bc6ffb467307e7a6a630accbcc3f9edf9bdb620762`，Agent 同 §42.8。
  运行 `python3 -B tools/verify-focus.py --agent <Linux Agent> --desktop <GTK 桌面> --core /tmp/missing-core --window-manager <私有 openbox> --activity --native-only`。
  私有 X11 下通过深色 900×560、浅色 1280×800、Enter 隐藏、前后翻页、切换视图和重开。
  通过无障碍接口比对每页 100／40 条地址与预期集合。等待两分钟到期后再次核对 100 条
  地址均已脱敏，焦点返回重新读取，按 Enter 后可重新打开记录页。私有图形会话已回收。

TypeScript、两份 JS 语法、两份 Python 的 Ruff E9/F 检查通过。42 项资源清理回归在
Windows 通过 29 项、跳过 13 项，Ubuntu 通过 28 项、跳过 14 项。更新了[英文](../19-guide.md)
和[俄文](../19-guide.ru.md)指南。EW23–26 的其余验收条件仍见 §15。

### 43.1 网站历史快照的交付、回收与十万条访问计时（2026-12-16）

EW23–25 的 T03、T06 及 §13 历史站点。旧顺序先登记快照，再复核权限。撤权回归在
Ubuntu 首次运行报 `Revoked read kept an unreachable snapshot`。现在第一页在请求内保留，
权限通过、取得登记表锁、核对取消标记和有效期后才登记。等待权限期间释放登记表锁，
保留读取许可。翻页也在交付前核对快照是否已关闭或到期。复核耗时计入原有两分钟期限。
撤权、取消、丢弃请求和慢回执由 Rust 测试控制时序，实际团队服务证据见 §32.1。

每次 SQLite 事务内按原生地址行 ID 共享去凭据后的地址，逐条保留访问时间和记录 ID，
64 MiB 限额仍按每条原始记录计算。重读重新解析，跨库、跨读取不共享。删除单独的登记入口、
重复的视图名转换及每次翻页的重复遍历。原平面 JSON 和默认 100 条分页保持兼容。

沿用 §43 两条原生命令和桌面，在同一台 i5-14600KF 上重建调试 Agent。Windows SHA-256
`01d54ec5a0b10aa067f96843eae538d49c1dbf4c2c78fd701a175ee7ff2b4baa`，Ubuntu WSL2 SHA-256
`bd93a622a81d0aeb5a4120fe8ec47f8701c9b53cb9caab4654cd9372d72cab28`。
`--activity` 新增独立 Chromium 格式 SQLite 夹具，100,000 次合成访问、1,000 个地址、
20 个主机含 IDN，同时间戳分组，已提交 WAL 保持打开。通过真实 Agent 接口计时，从提交读取
到收到首批站点，每端取消一次后连续读取 20 次，未清理操作系统文件缓存。单位为毫秒。

| 平台 | 首次 | p50 | p95 | 最大 |
| --- | ---: | ---: | ---: | ---: |
| Windows | 208 | 226 | 270 | 284 |
| Ubuntu WSL2 | 517 | 474 | 542 | 561 |

两端通过读取中取消、四份并存、第五份明确拒绝、并列时间边界与末行、关闭后失效和库文件／
WAL 逐字节比对。140 条独立夹具也重跑 §43 的原生场景，包括等待两分钟、脱敏和键盘重读。
上述计时只覆盖该数据分布与本地 IPC，未测十万个不同地址、界面绘制用时或线上服务。

`cargo test --locked --offline -p fury-agent activity:: -- --nocapture --test-threads=1`
两端各 14 项通过，含两种 SQLite 结构。原单地址十万次访问用例观察到的优化前慢样本为
Windows 1,423、Ubuntu 2,019 ms。最终三次样本分别为 276／279／290 和 533／545／613 ms。
Rustfmt、Ruff E9/F 通过，Windows Clippy 历史模块诊断归零。资源回归 42 项，Windows 跳过
13 项、Ubuntu 跳过 14 项，其余通过。原生测试进程、私有图形会话和本次临时目录已回收。
其余集成和交付条件沿用 §15。

### 43.2 网站记录在放大时的布局与键盘（2026-12-16）

沿 EW24 的 §13、T07 补齐网站记录原生验收。旧弹窗按视口单位取宽高，Windows WebView2
在 900×560、150% 下显示为 1296×790。修复后按弹窗所在的网格格子取宽高，同尺寸下为
864×526。滚到表尾再按 Home 原来仍停在尾部；现在焦点在表格时，Home／End 只操作
该滚动区。换页从新页第一条开始。到达首尾页使操作按钮禁用时，焦点移到仍可用的翻页
按钮，不把用户主动移走的焦点拉回来。页码作为状态提示提供给辅助技术。

Ubuntu WebKitGTK 还复现了反向 Tab 跳到弹窗背后的环境列表：事件为
`key=Unidentified, code=Tab, shift=true`。在共用的弹窗焦点逻辑处理该键，而不是为
网站记录另加焦点循环。时间范围下拉有可见焦点描边，当前视图保留强调色边界、使用正常
正文颜色。网站记录滚动区用唯一名称替换旧的 `cookieTableWrap`。Windows 与 GTK 共用
布局和对比度检查；分组视觉和千行预览继续使用同一检查模块，没有复制测试实现。

Windows 沿 §43 的 `verify-profile-workspace.py --build-ui --activity` 测试。Ubuntu 在同一
`verify-focus.py --activity --native-only` 命令上加 `--build-ui`，离线嵌入隔离前端，再用
私有 X11／AT-SPI 和 XTest 输入。两端均加载 `index-FyxqQ129.js`，窗口 900×560／1280×800、
深浅主题、页面缩放 100%／150%／200% 各 12 组通过。这里测试的是页面缩放，不是系统 DPI。
键盘完成读取、表格首尾、完整地址显隐、前后翻页、Tab／Shift+Tab 循环和关闭回焦。
夹具有 140 条记录（两页各含一个长路径）；逐页 100／40 条，原 SQLite 字节一致，原生
两分钟到期后地址恢复掩码、焦点回到重新读取。抽测的最小对比度如下（均为实际计算样式）。

| 主题 | 文字 | 控件边界 | 焦点描边 |
| --- | ---: | ---: | ---: |
| 深色 | 4.91:1 | 3.66:1 | 4.71:1 |
| 浅色 | 4.80:1 | 4.91:1 | 4.91:1 |

Ubuntu 另用现有 Chromium 和 Camoufox 159 跑原 `verify-focus.py --activity --gecko-root`
路径（无 `--native-only`），两个内核均实际导航 140 余次。真实当前标签分离、读库、重启
后读取旧记录、30 天范围、清空合成记录后读回以及默认脱敏全部通过。真实内核回归和
原生缩放隔离验收是两组证据；没有在该缩放矩阵内启动浏览器，也未操作真实历史或重跑线上
团队服务。删除真实历史验证器旧的固定日志覆盖，原历史证据字节不变。

TypeScript、四份 JS 语法、三份 Python 的 Ruff E9/F 与真实 Cookie 组件回归通过。
42 项资源清理回归，Windows 29 通过／13 跳过，Ubuntu 28 通过／14 跳过。GTK 分组树
12 组视觉复测通过。两端千行移组预览各 12 组通过，10,000 条原成员关系不变。Windows
复用调试桌面 `cb40ad95ec66af42` 并加载隔离前端；Ubuntu 仪器化调试桌面
SHA-256 `68c0f7e7fbae5c295804e8359f69826fe07edf37a40bc9f99f49d7fbe2dfcb8e`。
Agent 身份同 §43.1。测试数据、进程、私有 X11 与本次构建目录已回收。
[英文](../19-guide.md)和[俄文](../19-guide.ru.md)指南已补充表格按键。EW24 的完整双核数据／缓存／窗口和平台矩阵，
以及 EW23、EW25、EW26 的原始验收条件继续保留。

## 44. EW06 签名导入预览分页的重复读库清理（2026-12-16）

旧路径每个导入预览页都会重新读取完整浏览器 Cookie 库。现在首屏只读一次，签入输入、
作用域、库版本和内核能力；后续页校验签名、输入绑定和当前内核能力后，直接投影同一份
预览，不再读取 Cookie 库。IPC 调用方仍在只读预览前后核对档案／团队／API 权限。提交时
重新读取实际 Cookie 库并核对版本、内核及分区能力；预览后有变化返回 `ci.changed`，
不写入。未增加服务端 Cookie 缓存或第二个解析器。

解析项改为只保留原始行号、格式及已有的归一化结果，不再持有整个解析 `Row`；解析器的
Cookie JSON 值直接移入既有归一化流程，大输入仍在 `spawn_blocking` 解析，减少一次原文
副本和不必要的字段保留。

`import_pages_keep_signed_preview_snapshot_but_commit_rechecks_actual_jar` 将第二次读设为
失败：首屏读取计数为 1，签名翻页仍成功且计数不变；模拟 Cookie 变化后提交再次读取，
返回 `ci.changed` 并保持写入数为 0。`signed_import_page_still_checks_engine_and_gecko_capability`
核对 Chromium／Gecko 能力变化均拒绝旧预览。

Windows `cargo test --locked --offline -p fury-agent --bin fury-agent cookies:: -- --test-threads=1`
61 项通过；Ubuntu `cargo +1.100.0 test --offline --locked -p fury-agent --bin fury-agent cookies:: -- --test-threads=1`
62 项通过。Windows 调试 Agent 构建通过，Ruff E9/F 与 Python 编译检查通过。

当前 Windows 源码 Agent 以隔离本地服务和仓库 Chromium `157.0.8103.39` 运行：
`python -B tools/verify-cookie-import.py --agent target/debug/fury-agent.exe --core dist-win/cores/157.0.8103.39/Fury/chrome.exe --isolated`
退出 0。10k 首屏 IPC 329ms，第 9900 偏移页返回 100 行且无下一页；混合格式、遮罩、
真实应用／取消、Cookie 保留、导出与隔离清理通过。此运行使用现存 157 核心，不替代文档中
既有 158 核心验收。

Linux 原生 Firefox 两尺寸功能／导出／回收 PASS，10k 分别 1811／1907ms。此值包含 AT-SPI
完成态观察；历史样本仍有超过 2 秒的记录，未形成 p95，§13 的性能目标保持开放。该修复
完成“签名翻页不重复读整库”子项；EW05–08 仍因 Firefox 完整分区、团队、FPI＋CHIPS 和
预览性能条件保持部分完成，57 项父任务总数与状态不变。

### 44.1 满限额预览：去重、并行与可复核计时

沿原解析／归一化路径移除重复的 Cookie 键 JSON 序列化，以借用的完整 `Key` 做哈希
查找，仍包含路径、分区及 Firefox 来源。先判断整库容量，再计算站点容量；已有超限库
仅更新已有键仍可预览，新增不得借更新绕过容量限制。首屏在输入结构／字节／分页边界
通过后，并行执行阻塞线程上的逐条归一化和浏览器只读查询；签名翻页仍不重复读库。
`malformed_import_preview_bounds_never_read_the_browser` 覆盖目标过长、非法偏移和零页长，
均在读浏览器前拒绝，读／写计数均为零。提交前版本、权限和批后真实读回沿原合同。

扩展现有隔离验证器，不增加生产调试接口或第二个构建器。`--cookie-preview-timing`
构造正好 10,485,760 字节、10,000 条的 JSON：9,998 条有效项、一条覆盖有效项的重复、
一条公共后缀无效项，Cookie 单条长度仍合法。两个尺寸／主题各采首个大文件预览加九次
重建，共 20 样本；保留所有样本并按最近秩计算 p95。每次重建先取消第一条选择，要求
新预览恢复选择，避免将保留在 DOM 中的上一页误认为新结果。超过 2,000ms 返回失败。

隔离脚本以 `performance.now()` 从原生点击计到真实 IPC 回调、100 行预览完成和下一帧。
只输出序号与耗时，不保留／输出正文；AT-SPI 的观察完成时间另记。大文件选择后只通过
AT-SPI 核对长度和短前缀，实际解析数量／重复／无效状态另由真实 Agent IPC 验证，避免
将反复复制 10MiB 正文的测试开销误计为产品响应。共用 GTK 构建入口支持原来的 debug
及 release，按所选产物实际构建；嵌入后回收前端临时目录，生产包不含计时脚本。

保留调试构建的慢样本与诊断基线（均为本次机器、运行中的隔离环境）：

| 阶段 | 20 次 IPC p50／p95／最大 | 20 次 GTK 下一帧 p50／p95／最大 |
| --- | --- | --- |
| 归一化并行后第一轮 Firefox | 914／1122／1226ms | 1653／2222／2690ms |
| 分段观测 Firefox 重验 | 856／1045／1056ms | 1126／1311／1334ms |

第一轮全部下一帧样本为 `[1898,1803,1660,1646,2222,1602,1774,1538,1776,1873,1601,2690,2166,1779,1537,1292,1582,1347,1596,1495]`。
第二轮为 `[1136,1082,1026,1049,1062,1047,1186,1071,1197,1187,1100,1135,1071,1298,1211,1334,1311,1116,1111,1142]`；
该轮 IPC 回调 p95 为 1300ms。前两轮为 20 次刷新，首次样本另记；最终验收采用上文包含
两个首次样本的方法，旧慢样本不删除、不更名为通过。以上不计进程冷启动，也不将
原生可访问树的观察完成时间与 WebView 绘制耗时混用。

本机 Intel Core i5-14600KF／20 逻辑核、Ubuntu WSL2 `6.6.87.2`、Rust 1.100.0，复用
原 Chromium 158.0.8127.89 和 Camoufox 159.0-beta.43。压缩实验前 Linux release 结果如下；
每行 20 次，首次样本在第 1／11 位，不计浏览器进程启动。GTK 两尺寸／主题、真实导入／
编辑／删除／独立读回／系统文件保存与取消均 PASS，整个命令退出 0，原目标未放宽。

| release 内核 | Agent IPC p50／p95／最大 | GTK IPC 回调 p95 | GTK 下一帧 p50／p95／最大 |
| --- | --- | --- | --- |
| Chromium 158 | 146／172／175ms | 155ms | 127／339／464ms |
| Camoufox 159 | 376／488／559ms | 608ms | 410／1001／1026ms |

Chromium 全部下一帧样本为 `[464,120,143,172,159,133,149,139,129,125,339,123,124,115,108,120,143,115,121,123]`；
Firefox 为 `[1026,631,412,626,407,418,436,544,432,469,1001,393,392,383,376,381,315,301,312,293]`。
两个首次预览的 DOM／下一帧／AT-SPI 分别为 Chromium 455／464／1223ms 和
331／339／1255ms；Firefox 1011／1026／2489ms 和 977／1001／2107ms。

复现沿原入口（首轮构建加 `--build-ui`；复用的构建已含观测脚本时省去该项）：

```bash
export PATH="$HOME/.cargo/bin:$PATH" RUSTUP_TOOLCHAIN=1.100.0
export CARGO_TARGET_DIR="$HOME/.cache/fury-cargo-target"
export FURY_UI_NODE="/mnt/c/Program Files/nodejs/node.exe"
python3 -B tools/verify-focus.py --cookie-import --native-only --isolated \
  --cookie-preview-timing --build-ui \
  --agent "$CARGO_TARGET_DIR/release/fury-agent" \
  --desktop "$CARGO_TARGET_DIR/release/fury-desktop" \
  --core "$HOME/.cache/fury-runtime/core.bundle/Fury/chrome" \
  --window-manager "$HOME/.cache/fury-focus-wm/usr/bin/openbox" \
  --gecko-root "$HOME/.cache/fury-gecko-runtime"
```

Chromium 省去 `--gecko-root`。实际 Agent SHA-256 `3fe79423d28fa0a4cdc6b04004722251b8490742720581545599007493b168c4`，
带隔离计时资源的桌面 `3eb450031ea8fffe1b1986690b55310964b86fbc0cb3d6a993f5e2bf09a2f54b`。
运行后 `COOKIE_IMPORT_CLEANUP`、`LINUX_X11_CLEANUP`、`FOCUS_LINUX_SCRATCH` 均 PASS。

Windows 同输入 20 次实际 IPC 为 p50 1063／p95 1203／最大 1265ms；真实导入取消
75 已应用／925 未派发，未选 Cookie 保留，导出和夹具回收 PASS。当前 Windows Cookie
回归 63 通过，Ubuntu 64 通过，均零失败；包含新全局容量回归，3000／3001 条整库只允许
原键更新，拒绝新增且零写。共享夹具回归 Windows 31 通过／13 平台跳过，Ubuntu 30
通过／14 跳过；Ruff E9/F、Python AST、JS 语法与 diff 检查 PASS。

Windows 补测沿同一脚本在隔离 WebView 中注入只读计时模块；生产入口不含该模块。
诊断请求身份的旧 CDP listener 会复制、解析并哈希每次 10MiB 正文，计时模式移除这一
额外开销，普通功能模式保持原诊断。首次 Windows 验证误用了不含 custom-protocol
资源的 debug 产物，页面脚本入口等待超时，Cookie 操作尚未执行；重建实际打包入口后
才进行计时。未用丢弃慢样本或修改 2 秒标准处理失败。

保留 Windows debug 的全部下一帧样本：`[2032,1910,1894,1821,1955,1979,1985,2073,1991,1965,2500,2078,1927,2306,2237,10684,2254,2459,2694,2779]`，
p50 2052.5／p95 2779／最大 10684ms，该命令正确返回失败。该轮两个尺寸均为深色，
当时仍有 CDP 正文诊断 listener；最终方法以 1280 深色及 900 浅色、实际 release 产物
继续验收。失败后的本轮隔离目录已回收，仅剩事先记录、宿主拒删的历史夹具。

Windows release 首轮仍超标：p95 6161／最大 9567ms，全部下一帧为
`[1058,1042,1236,1272,1100,1034,1150,933,950,996,2297,1497,1385,1971,2040,2112,9567,3307,6161,1985]`。
相同 release Agent 直连同输入 20 次 p95 187／最大 188ms。独立 Firefox 原生分段观测
中，从点击到 fetch 派发 p95 26ms、响应头 850ms、回调 851ms、下一帧 864ms，20 次
下一帧为 `[847,744,864,828,792,809,856,860,835,900,688,659,684,627,614,631,604,655,740,696]`。
Wry 0.57.1 的 Windows `prepare_request` 实际以 1024 字节缓冲反复调用 COM `IStream::Read`。
这是静态开销线索，后续对照未证实它是上述长尾的主因。

临时压缩实验把真实请求缩为 123,448 字节，关闭环境的 20 次下一帧仍为
`[1285,1939,1574,1405,1665,1630,1366,1494,2069,1764,1606,1886,2017,1657,1650,1684,1413,1276,1873,1522]`，
p95 2017ms，命令退出 1。检查生命周期确认 Windows Chromium 原夹具没有持有运行，
每次预览均支付临时启动／关闭成本；Linux 和 Gecko 早已保持运行。这与本节原定
“运行中的环境，不计浏览器进程启动”口径不一致。修正为所有普通导入持有同一隔离
运行态，并在 Windows 计时前明确断言 `profile.running`；下次启动模式仍保持关闭。

同一运行态对照中压缩 p95 775／最大 850ms，原 JSON p95 751／最大 830ms；压缩从
点击到派发 p95 506ms，原 JSON 29ms。压缩方案没有获得性能收益，最终移除其前后端
实现、解码测试及实验开关，命令合同保持原样。损坏／双编码／尾随／超限两端各两项
实验回归曾通过，但不把已删除方案的测试算成最终产品覆盖。保留 Agent 的借用键哈希、
容量检查与归一化并行改动。最终验收重新构建普通传输桌面，两端读取最终产物。

最终普通传输结果（每行 20 次，首次在第 1／11 位，1280 深色＋900 浅色）：

| 平台／实际内核 | WebView IPC 回调 p95 | 下一帧 p50／p95／最大 | 满限额预览 |
| --- | ---: | ---: | --- |
| Windows／Chromium 157.0.8103.39 | 679ms | 610／698／783ms | PASS |
| Windows／Camoufox 159.0-beta.43 | 1734ms | 927.5／1750／1859ms | PASS |
| Ubuntu GTK／Chromium 158.0.8127.89 | 163ms | 125／496／551ms | PASS |
| Ubuntu GTK／Camoufox 159.0-beta.43 | 570ms | 419／626／979ms | PASS |

Windows Chromium 全部下一帧：
`[399,662,529,572,500,495,575,467,530,663,783,698,660,655,644,693,603,630,617,581]`。
Windows Camoufox：
`[1859,1236,1271,739,802,932,1750,1327,1031,807,1375,1231,919,809,771,798,920,923,1037,868]`。
GTK Chromium：
`[496,126,124,114,112,117,108,128,135,133,551,112,129,137,122,116,122,141,176,117]`。
GTK Camoufox：
`[626,391,317,423,364,317,322,375,325,317,979,458,486,601,514,564,551,584,415,318]`。

Windows 实际请求体 10,645,994 字节，包含转义后的 10MiB 原文；没有绕过原命令解析器。
Windows 两核普通导入、Gecko 精确编辑删除、遮罩／分页选择／草稿保护均 PASS；GTK
另有两核实际系统文件保存／取消和导出后 jar 未改变的完整读回。四条命令均退出 0，
所有对应隔离资源回收 PASS。Playwright／AT-SPI 观察耗时仍单列，不用它们替代下一帧。

最终构建身份（SHA-256）：

```text
Windows Agent   83c96fc0e8570a2a4f5ab88fb06b2a0a1cc7f921d8c8b37731097eca6a70b518
Windows Desktop e5d88ba9599358da67bc7d8bdd3980b7c6448c9f2da807b15c27cca862539c83
Ubuntu Agent    3fe79423d28fa0a4cdc6b04004722251b8490742720581545599007493b168c4
Ubuntu Desktop  91a01863ddd8f89f319e9cf0c8ea201a19939f0829b13bab94307c4156631a1b
```

前端最终入口为 `index-FyxqQ129.js`；GTK 仅隔离产物额外含计时模块。沿原构建器在退出后
回收嵌入前的临时前端，Windows 截图和样本 JSON 也留在本轮夹具内随退出回收；没有
覆盖旧 `dist-win` 证据。英文用户指南删除“Firefox 导入全部不兼容”的过时说法，按
§§40.4–40.5 的真实来源能力描述本机管理与 JSON 导出，保留未知来源／组合分区、团队
及待应用的边界。本节关闭 EW06 满限额运行态预览 p95 子项；父任务与原总数保持不变。

沿原待应用导入验证器再测 300KiB 草稿，Windows 两尺寸实际命令均收到完整原文，
预览／保存不启动内核，取消清除保留版本，正常 Start and switch 应用，独立导出确认
实际值；GTK 两尺寸／两主题同旅程 PASS。首次 GTK 用纯 ASCII 草稿逐键输入导致耗时，
停止本任务该夹具后原目录已回收；改用含换行的合法 JSON 复用既有原生剪贴板路径，
不改变 DOM 值、不增第二个输入器。最终两端所有自有进程／夹具回收 PASS。

原 IPC 混合格式／取消／导出旅程新增 150ms 取消确认断言：Windows 读到小于 1ms
（取整 0ms），0 已应用／1000 未派发；Ubuntu 1ms，25 已应用／975 未派发。
最终内核读回与回执一致，其他 Cookie 保留，命令退出 0。这是取消 IPC 确认观察，
不冒充尚未单独计量的原生取消按钮绘制耗时。静态检查与 44 项夹具回归沿本节；
最终桌面普通传输源码与原命令合同一致，不保留实验残留。

### 44.2 导入写后核对移除重复键序列化（2026-12-16）

沿同一 `importing.rs`，批后目标查找、未触及 peer 集合及最终回执核对均改用借用的完整
`Key`；剩余身份 JSON 序列化从 6 处归零，不另建解析器／写入器。原路径、父域、
顶层站点、ancestor、Firefox store／FPI 与 hostOnly 仍属原精确身份，回执状态、逐批
权限／取消、最终逐出重查及版本算法不变。

新增 `import_readback_keeps_same_name_keys_and_unselected_partitions_distinct`：Chromium
七个、Gecko 九个同名键，全部预览为更新，仅选择交错子集；最终核对每一字段与未选
peer。首轮夹具漏设 CHIPS 的 Secure 标记，被原验证器拒绝为四条无效项；补齐合法
输入后 Windows `cookies::` 64 项、Ubuntu 65 项全部通过，零失败。

原 `verify-cookie-lifecycle.py --gecko-bridge` 增加真实六同名原生身份的选择导入：
只更新第 1／4 条，独立 native jar 读取证明其余四条及所有其他字段保留。Windows
与 Ubuntu Camoufox 159 均输出：

```text
GECKO_COOKIE_IMPORT_EXACT_KEYS: PASS
GECKO_COOKIE_MANAGER: PASS
GECKO_COOKIE_BRIDGE_MANAGED: PASS
GECKO_COOKIE_BRIDGE_RECOVERY: PASS
GECKO_COOKIE_BRIDGE_LIFECYCLE: PASS
EW04_REAL_CLEANUP: PASS
```

首次 Ubuntu 缺少本次命令的 PYTHONPATH，`psutil` 导入失败；退出后夹具已回收。复用
既有 `/home/dministrator/.cache/fury-python-deps/usr/lib/python3/dist-packages` 后完整
旅程通过，未安装系统包或新增依赖环境。沿 §40.4 的命令，Linux 设置该 PYTHONPATH
并通过原 `verify-focus.py --gecko-bridge` 私有 X11／DBus 入口运行；清理均 PASS。

当前调试 Agent SHA-256 为 Windows
`217dbbdc56031c7b962ae4eb7afd132c0c41f29cd99bb3e9c383a4f9a94dacbd`，Ubuntu
`d18930039219b5bbf0c3684652f5cdb07c36ae095ea2ff9e48ca927c69d32fc6`。
同一新 Agent 的 Chromium 混合格式／签名版本／导出／实际取消旅程两端通过，Windows
另通过待应用版本／重启一次执行／部分失败／purge 保护全旅程。取消计时改用高精度
`perf_counter()`，按未取整值断言 ≤150ms；Windows 0.395ms（75 已应用／925 未派发），
Ubuntu 0.708ms（25／975）。此前 0ms 是粗时钟观察，不能据此推断亚毫秒，保留旧值。

本节只改提交后的核对路径，§44.1 的 release 预览性能证据仍对应当时构建；未以此
声称新调试 Agent 是同一 release 产物。Python E9/F、AST、diff 与旧路径归零检查通过。
父任务原总数与 Firefox 团队、组合分区、启动稳定性等缺口保持原定义。

### 44.3 本机 Firefox 下次启动导入补齐合同

沿 §40.2 已选的最小权限助手和 AG14 §38.20 原队列，补齐本机固定159的关闭态
预览、加密保存、正常启动一次导入与读回。离线预览明确 default／容器／FPI／CHIPS
身份，不声称已观察实际 jar；启动后重查完整来源、容量、期限及所选身份，未知来源、
消失容器及尚未资格验证的 FPI+CHIPS 组合不得降级到默认分区。签名绑定当前内核与
配置，保留旧 Chromium 队列兼容；摘要只接受原生三字段和 hostOnly，不含值或嵌套
原输入。现有面板同时显示预览及保存后的完整分区范围。

沿原验证器补齐 Windows／Linux 真实159：保存零启动、掩码／分页／选择、取消与
版本、Agent重启、正常启动一次执行、内部BiDi不外返、精确分区及其他Cookie保留、
期限失效／部分执行／中断不重放、正常回收；双平台原生控件与 Chromium 回归。
团队 Firefox 沿独立启动／权限合同；Windows 团队续接资格与交接实证见
[PRODUCT_MATURITY.md](PRODUCT_MATURITY.md) §38.20.5，不新增解析器、写入器或调度器。

Windows／Ubuntu 固定159的真实 IPC 与原生验收均退出0：

| 观察 | 两端结果 |
| --- | --- |
| 保存／临时读取／Agent重启／正常启动 | 密文保存，零预启动；临时读取保留队列；重启后一次执行，内部连接未回传；PASS |
| 六个同名默认／容器／CHIPS键 | 仅原行1、4更新，其他四键和字段严格保留；PASS |
| FPI／session／persistent | 原firstPartyDomain及会话标志保留，正常重开持久值未变；PASS |
| 不存在容器／期限失效／部分执行 | 需核对、无默认分区回退、不自动重放；分页和原行号保留；PASS |
| 原生1280／900、明暗、300KiB输入 | 正常字段／文件输入、键盘确认、预览及保存范围显示FPI、取消不清版本、正常按钮启动及独立读回；PASS |
| Chromium同一路径回归 | Windows及GTK完整IPC＋原生旅程；PASS |

首个新增回归在原源码确实失败：Gecko ready=`[]`，预期`[2,3,4,5,6]`；修复后
Cookie聚焦测试 Windows66／Linux67通过。签名跨内核／环境拒绝、旧Chromium令牌
兼容、组合／private／外来storeId拒绝、归一化后10MiB上限、摘要嵌套秘密拒绝均覆盖。
另跑原pending筛选12通过，含永久删除只清自有队列与远端404权限边界。夹具44项
Windows31通过／13平台跳过，Linux30通过／14跳过；全部退出夹具正常回收。

实际命令沿 `verify-cookie-import.py --pending --gecko-root <159> --isolated`；原生加
`--desktop <debug Desktop> --native-only`。Linux同一参数由原 `verify-focus.py
--cookie-pending --window-manager <既有Openbox>` 私有X11／DBus入口执行；首个原生
运行加`--build-ui`嵌入本次源码，后续Chromium回归复用。最小证据复用dist-win的
`cookie-pending-gecko-{windows,linux}{,-native}.log`及
`cookie-pending-chromium-{windows,linux}-regression.log`。

当前调试产物 SHA-256：

```text
Windows Agent   fd77b216a145d62c4d4c459c859cf8ef08420df3a6b49570abeb1658c145d2cb
Windows Desktop b8ae4e3cfb38f988e2118c3c73bedddc823676a57522a75f016375e4f12506ec
Ubuntu Agent    5c10088699bed457b384775df0dc3051f06743ff867815d303a459972c423910
Ubuntu Desktop  54366d3981e7d4a41423751ffc319c5fdf6d026272b3c6e88c862271db3588af
```

两端本次加载`index-CSek8enj.js`；TypeScript／Vite通过，既有3MB包体告警保留。
Python E9/F、AST、Node语法及diff检查通过。§44.1预览性能仍对应其release构建，
本次调试构建的行为验收不冒充该release性能重跑。原指南已替换“Firefox待应用全未
支持”的过时说明；只关闭本机Firefox待应用子任务，原57项总量及团队／组合分区等
缺口不变，未更新用户安装或迁移真实服务。

### 44.4 原生 Cookie 管理的完整身份显示

EW05 的列表、复选框读屏名称、编辑器和删除确认共用 `cookiePartitionScope`，
与 §44.3 的预览和待应用范围一致。编辑时固定显示 storeId 和 firstPartyDomain，
CHIPS 顶层站点和祖先位由原可编辑字段显示。确认页不含值。

固定 159 的同名、同域、同路径记录分别位于默认分区和 first.invalid。两端真实
控件均可区分两条记录。修改后独立读回，默认记录保留。取消删除后仍有两条，
确认后只剩原默认记录。两端都验证了 1280×800 和 900×560，退出码均为 0。

| 平台 | 原验证入口及结果 | 调试版 Desktop SHA-256 |
| --- | --- | --- |
| Windows | `verify-cookie-import.py --native-only --gecko-root …` 两尺寸 SCOPE、CRUD、IMPORT 和清理通过 | `6c09fda5f6968631c45e000b58a683f4471b096d7b80eebaa6b9a5b78bf58157` |
| Ubuntu | `verify-focus.py --cookie-import --native-only --isolated --build-ui --gecko-root …` 两尺寸 SCOPE、CRUD、IMPORT、导出和私有 X11 清理通过 | `f89050ae45649c27543b5cac441b261152e6a5cd71a5f3e1c67112b682237577` |

两端使用 §44.3 的 Agent 和 `index-CF6BbJYF.js`。Windows 原紧凑窗口日志保留，
恢复时原进程句柄已失效，补跑两个尺寸取得退出码。按表内尺寸先大后小，调试版
10k 单次预览 Windows 1564/1137 ms，Ubuntu 1683/2163 ms。最后一个样本超过 2s，
§44.1 的 release p95 仍单独记录。`node tools/verify-cookie-panel.mjs` 的合成传输
组件测试通过，覆盖容器、遮罩、取消和键盘，控制台、页面、网络错误均为 0。

GTK 首次失败是行定位器仅读无障碍名称，遗漏正文中的分区。现有定位器补读每节点
最多 512 字符。第二次在小窗口保存时旧节点失效，现只在桌面进程存活且为
`atspi_error` 时按原时限重查，仍要求成功提示出现且保存按钮消失。两次失败的
`cookie-scope-gecko-linux-native-*-failed.log` 保留在 dist-win。团队和组合分区仍开放。

### 44.5 管理面板撤权与迟到响应隔离（2026-12-16）

应用只保留打开环境的键。刷新成功后环境消失，面板关闭。相同键重新出现时需用户
重新打开。读取错误沿用原列表。管理、导入和导出在绘制前清理权限变更涉及的值、
编辑器、选择、预览、旧结果和确认。旧请求返回的列表、值、写后提示和错误均按
当次权限判断。清除待应用版本与新导入时机分开校验。授权、租约、版本或状态变化
撤回确认，旧响应不会覆盖新版本。稀疏行号按原始编号索引，省去每行重复查找。

`node tools/verify-cookie-panel.mjs` 在真实 App 和 React 面板上使用合成传输。
回归先复现撤权后显示旧值、旧错误和旧导入结果，环境移除后弹窗仍在、清除确认
残留以及选择立即导入后清除无响应。修复后九组检查通过，覆盖恢复权限、延迟刷新、
错误顺序和两种主题尺寸，页面、控制台和网络错误为零。`node tools/test-updates.mjs`
11 项通过。真实团队服务撤权限于原有证据，本次原生环境为本机。构建与读回见 §44.7。

### 44.6 组合分区写入的拒绝边界（2026-12-16）

`verify-environment-data.py --cookie-extension --gecko <159>` 在 Windows、Ubuntu
各自的临时环境中检验了 `firstPartyDomain` 和 `partitionKey` 同时非空的行为。
两种祖先位都返回指定的不兼容错误。逐项比较写入前后所有原生记录，内容相同。
正常关闭浏览器后，以只读方式检查 SQLite，原 FPI 记录仍在。两端都打印
`GECKO_COMBINED_PARTITION_GUARD: PASS`，临时目录回收通过。报告沿用
`dist-win/gecko-cookie-extension-{nt,posix}.json`，组合断言只存位、分类和布尔量。
Windows 首轮端点等待超时，保留 `gecko-cookie-extension-nt-start-failed.json`。
单独复跑通过，超时原因尚未确定。

现有精确身份保护保持生效。组合分区保持只读。EW05–08、EW13 和 AG14 中涉及
写入的部分仍待支持该组合的原生实现通过逐条读回、同名记录保留和重启验收。

### 44.7 双端原生验收与临时构建回收（2026-12-16）

Windows 使用 `verify-cookie-import.py --native-only --isolated --build-ui --export-panel`
打包并验证，复用同一产物去掉 `--build-ui`，将 `--export-panel` 换为 `--pending` 和
空参数分别跑待应用及管理导入。Ubuntu 使用 `verify-focus.py --native-only --isolated
--build-ui --cookie-pending`，再复用同一产物跑 `--cookie-import`。浏览器和 Agent 沿用
§44.3 的 159 与两端二进制。入口 `index-DoN8v6WZ.js`。两端调试 Desktop SHA-256 如下。

| 平台 | Desktop | 1280×800 和 900×560 的实际结果 |
| --- | --- | --- |
| Windows | `7c36f32fcc1c2f6b6e55fe7474f8351fe8f47b64848beb8fc2f31ea63bb81d3a` | 精确编辑删除、文件导入、原生保存与取消、待应用、独立读回和回收通过。10k 预览 1484/1269 ms |
| Ubuntu | `d0c0e6b03f534ec4ee06aa33c75c1d1eb82943e692c1dd63564cddf752a09538` | 同两尺寸管理、导入和待应用，另验 GTK 保存与取消、私有 X11 回收。10k 预览 3226/2573 ms |

调试版 Ubuntu 的两个单次样本超过 2 秒，正式版 20 次 p95 仍见 §44.1。Windows
首轮绝对路径构建出现 `ERR_FILE_NOT_FOUND`。改用相对于 `src-tauri` 的路径，
完整嵌入 Vite 输出，离开构建目录后仍可核验本次入口。导入和导出使用同一入口检查，
`--isolated` 将截图放入本次夹具。GTK 初版在私有 HOME 重复构建，Rust 工具链请求
超时。现由父进程构建一次，子进程只运行验证。`test-fixture-cleanup.py` 共 46 项，
Windows 33 通过、13 跳过，Ubuntu 32 通过、14 跳过。新增相对路径和子进程回归。

### 44.8 清理确认的环境／权限隔离与双端原生回归（2026-12-16）

EW14／23–25 修复已复现的旧确认残留：团队环境停止后，原组件仍显示已勾选的
“清理已确认的数据”。`verify-cookie-panel.mjs` 新断言在旧代码得到 `1 !== 0`。
Agent 原本拒绝未启动团队操作；界面现与该合同一致，关闭时不发能力查询，正常
启动后重新选择目标和预览。本地关闭环境保留原按需预览能力。

同一界面会随环境 ID、本地／团队来源、具体内核版本、团队运行状态、清理权限
和访问记录权限重新建立清理上下文。旧计划、确认、结果、目标、共享域／分区与
存储选择均退出该上下文。HTTP 能力按具体版本重新查询，迟到的能力、计划、错误
和回执不恢复旧内容。网站记录进入时仍预填本次 origin；撤销记录权限或离开该
入口后清除来源，避免重新打开时恢复已撤权的浏览地址。manage-only 授权变化会
使父面板错误与轮询失效，不依赖 Cookie 读取权限是否也发生变化。

原位删除 3 个重复 reset effect、旧 permitted 引用和跨入口的旧 cleanupOrigin
状态；统一清理权限计算。原生站点验证复用 `cookie-native.mjs` 的构建入口检查，
不再读取固定旧 dist。Windows `verify-site-data.py --build-ui` 和 Ubuntu
`verify-focus.py --site-data --native-only --build-ui` 共用现有完整嵌入构建，父进程
只构建一次。新回归覆盖嵌入入口保存及初始化失败后的目录回收。

- `node tools/verify-cookie-panel.mjs`：管理／导出／访问记录／待应用原回归及
  `SITE_CLEANUP_SCOPE_UI: PASS`。合成传输覆盖团队停止／重启、重新授权、同引擎版本
  变化、跨环境／来源变化、能力／计划／错误／回执迟到、来源预填和关闭本地预览；
  仅新确认派发写入。该证据不冒称本轮真实团队服务撤权验收。
- `test-fixture-cleanup.py`：Windows 47 项，34 通过／13 跳过；Ubuntu 47 项，
  33 通过／14 跳过。初版新测试缺少 contextlib 导入，已修复后两端通过。
- Windows `verify-site-data.py --agent target/debug/fury-agent.exe --core
  dist-win/cores/157.0.8103.39/Fury/chrome.exe --desktop target/debug/fury-desktop.exe
  --build-ui` 通过；随后用同一产物和已核验入口运行 Camoufox159 原生验证。
- Ubuntu `verify-focus.py --site-data --native-only --build-ui`，指定现有 Agent／
  Desktop／Chromium／Openbox 缓存路径通过；去掉 build-ui 并指定现有 gecko-root
  后 Camoufox159 同样通过。私有 X11、DBus、浏览器与数据根均正常回收。
- 两端 Chromium 实测 Cookie／LocalStorage／IndexedDB／CacheStorage 清理；Firefox
  实测前三类，CacheStorage 保持禁用且原内容保留。计划变化先拒绝写入；确认后由
  独立浏览器读回核对目标、B／C／其他端口／第三方及容器保留、原页面保留与只读
  重检。Firefox 正常关闭重启后清理状态仍正确，旧签名计划失效。
- Windows 两核 1280×800／900×560、明暗与键盘通过。Ubuntu 两核 GTK 1280×800
  原生通过；不将本次 GTK 单尺寸扩写为全尺寸覆盖。实际入口 `index-DaeDMiYM.js`。
- TypeScript、Vite 嵌入构建、JS 语法、Ruff E9/F、diff 均通过；更新回归 11 通过／
  0 失败。一次更新测试命令从 desktop 下误定位 tools，已在根目录执行通过。

| 平台 | 本次 Desktop SHA-256 | 复用且未改的 Agent SHA-256 |
| --- | --- | --- |
| Windows | `7deae11d1aed777527660529bc4dfd919737b4727e5754862eb81fb37e4c8302` | `fd77b216a145d62c4d4c459c859cf8ef08420df3a6b49570abeb1658c145d2cb` |
| Ubuntu | `c3654d7a517c52bc99bca6d5f3af2969c47a93bfa8b2e6183b1dfa47d8a907c4` | `5c10088699bed457b384775df0dc3051f06743ff867815d303a459972c423910` |

仅关闭本节修复及验证工具缺口。Firefox 完整缓存／自增元数据／组合分区、Windows
缓存内核源码、真实团队分支与最终安装依原合同保留。原总量仍 57＝27 已验收／
17 部分／13 待完成；EW14 等父项状态不以本次子任务完成冲销。

### 44.9 团队清理确认与可访问摘要的原生验收（2026-12-16–17）

接续 §44.8，复用现有隔离 PostgreSQL16、Server、两名已正常交付组织密钥的原生
客户端及 Chromium158。成员先以诊断权限启动，再收敛到 View＋Launch＋ManageSiteData，
通过普通清理控件预览和确认。真实服务撤销该权后应立即清除旧地址和已勾选计划；
重新授权须重新预览。先独立读取确认目标 Cookie 仍在，再用新计划删除并正常关闭／
启动，核对目标删除和原其他 Cookie 均保留。覆盖 1280×800 深色与 900×560 浅色。
只有新的明确确认派发删除；只读核对遇到其他面板持有租约时等待，不重试写操作。

Windows 使用原 `verify-profile-metadata-team.py --handoff --cookie-pending-native`，
Ubuntu 使用 `verify-focus.py --team-cookies --native-only` 和缓存 Server／Agent／
Desktop／Core／Openbox。最终构建的两尺寸场景、原团队待应用、交接与密钥轮换均
通过，两个命令退出 0。日志分别为 `dist-win/site-cleanup-team-windows.log` 和
`dist-win/site-cleanup-team-linux.log`。两端夹具 Server 退出，任务 PostgreSQL 容器
移除且无持久测试卷；Ubuntu 私有 X11、DBus、浏览器和数据根回收通过。

验证工具缺口同时原位修复：既有分组成员预览的即时断言现等待实际授权刷新后仍
断言禁用；真实独立 Cookie 读取只对 `profile.operationBusy` 有界等待。指纹验证
入口曾固定读取旧 dist，改用现有共享构建身份检查；实际 Windows 原生 1280／900
副本／替换／恢复与键盘验证通过，见 `site-cleanup-identity-entry.log`。初次团队
命令误选 identity 模式的固定入口失败、分组刷新早断言和并发只读 Busy 均保留于
本节说明，不称其首次通过。GTK 首轮重检遇失效 AT-SPI 节点，随后发现有可访问名
时旧读取忽略正文；定位器现重查活节点并同时读取名称与正文，仍核对进程存活。
这两个工具修复尚未解决计数缺口：失败截图显示 `Cookies: 0`，AT-SPI 的清理摘要
却没有该计数。`SiteCleanup.tsx` 现用同一个选中类型文本数组生成可见摘要和
status 的 `aria-label`。组件断言排除未选类型，最终 GTK 实际控件确认读到零值。

最终入口 `index-BIx4uHva.js` 的实际输出：

- Windows `SITE_CLEANUP_TEAM_SCOPE_NATIVE_1280/900: PASS`；
  `TEAM_NATIVE_HANDOFF: PASS`、`COOKIE_PENDING_NATIVE_TEAM: PASS`。
- Ubuntu `SITE_CLEANUP_TEAM_GTK_1280/900: PASS`、`COOKIE_PENDING_GTK: PASS`。
- `node tools/verify-cookie-panel.mjs` 全部十组通过，包括摘要名称与选中类型一致。
  JS 语法、Python Ruff、TypeScript 及 diff 检查通过。
- 在同一最终构建上复跑 Windows `verify-site-data.py` 与 Ubuntu
  `verify-focus.py --site-data --native-only` 的 Chromium／Camoufox159：签名旧计划
  拒绝、独立读回、同名分区及其他站点保留、正常重启和回收通过；Firefox
  CacheStorage 仍禁用且原数据保留。日志为 `site-cleanup-accessibility-windows.log`
  和 `site-cleanup-accessibility-linux.log`，两端命令退出 0。

本节最终调试 Desktop SHA-256（替代本节曾沿用的 §44.8 产物标识）：

| 平台 | Desktop |
| --- | --- |
| Windows | `3f19d05028b29cee6fc82942374ca09a6c82bb85ba50b51c6203ea090b292776` |
| Ubuntu | `3a749d7f3e43d773213d5bed4f25465d1dc0a2720588f269930ddb2ae0f12f54` |

Agent 沿用 §44.8。Server SHA-256：Windows
`b4991c26d500d3a3a73337c45df2076576d9db1d12c6e8a34a910f165941f883`，Ubuntu
`ec5954146a4406a616d090df4db1e18dafa11e3bd5db7dddd2702ad422efb5c4`。

本节关闭团队确认隔离和可访问摘要子项。Firefox 团队／完整分区／缓存身份等
父范围保留原合同；原 57＝27 已验收／17 部分／13 待完成不变。未改正式安装或
真实服务、用户库。

### 44.10 原生验证共用构建入口与上传验证收尾（2026-12-17）

EW23–25 延续 §44.7–9 的一次构建／当前入口合同：流程、扩展、本地 API、工作台、
活动和 MCP 普通界面／上传入口共七处仍重复解析固定或可覆盖的 dist。原位复用
`cookie-native.mjs` 的 `verifyEntry`；保留所需文件读取，删除只用于重复入口解析的
导入。stdin 中的 MCP 脚本使用由原脚本目录生成的模块 URL。显式索引缺失、畸形或
实际加载旧入口须失败，不静默回退到历史 dist。用实际浏览器页面验证正反边界，
再用 §44.9 已构建 Desktop 执行正常原生场景；仅修改验证工具，不重复构建产品。

修改前，显式指定 §44.9 索引的真实 MCP 原生命令仍因固定旧 dist 报
`Native window loaded the current frontend` 断言失败，退出 1，保留于
`dist-win/native-entry-mcp-before.log`。同一命令修复后退出 0；四客户端独立
连接／断开、两尺寸主题和两份界面创建的 HAR 授权实际消费通过，日志为
`native-entry-mcp.log`。同类索引读取从 7 处降至 0，只保留共享检查器的一处默认
路径。共享方法返回已核验入口，让调用者继续输出原有类别的证据名称。

`node tools/test-native-entry.mjs` 使用实际 Edge 加载本机页面：显式索引在仓库外
cwd 成功；实际加载旧入口、缺失显式索引、畸形索引和页面无模块全部拒绝。5 通过、
0 失败，无历史索引回退，浏览器／本机 HTTP 服务退出及自有临时根回收通过。
日志 `native-entry-regression.log`。7 个 JS 模块及 2 份生成的 MCP stdin 脚本语法、
Python Ruff、导入链接及 diff 检查通过。

复用 §44.9 Windows Desktop／Agent、`index-BIx4uHva.js` 与已安装只读 Chromium158，
显式设置 `FURY_WORKSPACE_INDEX` 后逐个执行以下原生入口，最终均退出 0。

| 原验证入口 | 实际完成的合同 | `dist-win/` 日志 |
| --- | --- | --- |
| `verify-mcp.py --native-only` | 当前入口、四客户端配置保留、连接、一次性 HAR 确认／消费 | `native-entry-mcp.log` |
| `verify-local-api.py` | 窄 Token 授权、真实 HTTP／IPC、回放与冲突、Trash 失败恢复、原资料保留 | `native-entry-local-api.log` |
| `verify-extension-install.py` | 20 个坏包拒绝、真实升级、原扩展数据、两尺寸正常打开／停止和重开 | `native-entry-extensions.log` |
| `verify-scripts.py --triggers-native-only` | 两次间隔任务、正常打开触发、暂停／恢复／取消、键盘及四尺寸主题 | `native-entry-triggers.log` |
| `verify-profile-workspace.py` | 偏好保存／重开、冲突／撤销、1k／10k 实际环境与虚拟列表 | `native-entry-workspace.log` |
| `verify-activity.py` | 140+ 实际访问、遮罩／分页、两分钟失效、新确认、正常打开／停止、独立读回 | `native-entry-activity.log` |
| `verify-mcp.py --uploads-only` | 普通授权、系统选择器取消／选取、复制、精确文件字节、刷新／撤销、原资料保留 | `native-entry-upload-verified.log` |

上传验证保留三份中途失败日志 `native-entry-upload.log`、`-fixed.log`、`-final.log`：
WebView 剪贴板读取挂起时，原后台线程提前等待第三个选择器，以未出现的窗口超时
掩盖停点；改为每个明确请求启动一次选择器，系统剪贴板只做有界独立读取。父进程
保存原剪贴板文本，成功／失败均恢复且按原 UTF-8 字节核对，不记录内容。进一步
发现原 `.last()` 刷新点选到了后来新增的 HAR 状态；现从文件授权标题定位同一行
按钮。首版修复内部 locator 范围错误也已纠正，未降低原上传或状态断言。
最终 `UPLOAD_WINDOWS_NATIVE`、`UPLOAD_NATIVE_CLIPBOARD_RESTORED`、
`MCP_UPLOAD_CHROMIUM`、`MCP_CLEANUP` 全部 PASS。其余原生夹具也已退出并回收。

本节只关闭重复入口与上传验收工具缺口。产品源码与二进制未再次修改；最终身份
复用 §44.9。GTK 的原生存储／团队结果仍见 §44.9，本次 JS 调用者验证为 Windows。
Firefox 完整能力和其余原父验收不变，原总量仍 57＝27 已验收／17 部分／13 待完成。

### 44.11 EW25 旧桌面 Cookie 导出入口收尾（2026-12-17）

调用核对确认 `api.exportCookies` 已无产品调用，Tauri `export_cookies` 仅由四个原生
验证脚本使用。删除这两个旧桌面入口；验证读回改走现有 `export_preview` 和
`finish_cookie_export` 的签名范围／显式确认合同。复用 `cookie-native.mjs`，不增
产品服务或迁移。CsvImport／AntidetectImport 仍依赖的导入命令及 Agent／HTTP
兼容出口保持各自合同；Firefox 的精确记录读回仍独立，未知完整分区不冒称全量。

验收：当前真实嵌入式桌面拒绝旧命令，原选中／站点／整包导出、文件选择取消／
保存、格式限制与浏览器数据保留通过；四个验证调用者迁移完整，真实团队两客户端
授权／撤权／重授／加密交接仍通过。核对 TypeScript、Rust 桌面测试／构建和删除
后调用关系；退出回收自有夹具。原父项计数不因本子项关闭而改动。

实际删除 `api.exportCookies`、命令实现和注册，以及桌面里无调用的旧方法专用
超时匹配；超时回归转而验证实际使用的 `profile.cookies.manage`，其预算不变。
四个脚本的 13 处旧调用全部迁移，旧命令名只在真实应用拒绝检查中保留。
团队验证同时复用共享入口核对器，检查 owner 和 member 两个实际 WebView。

Windows 当前 `index-_n2xTELQ.js` 的 1280／900 原生导入、导出和两核站点清理均
通过：旧命令拒绝、系统文件保存／取消、选择与站点范围、无损 JSON、格式限制、
独立浏览器读回和其他站点／分区保留。Linux 同一入口的 Chromium／Camoufox
1280／900 原生编辑、导入和 GTK 范围导出／文件保存均通过，私有 X11、DBus、
keyring、浏览器及写入根在退出后回收。Firefox 不完整分区、CacheStorage 只读
身份和自增 IDB 元数据仍保持原限制。

最小日志沿 `dist-win/cookie-export-retirement-*`，源及 Windows／Linux 产物摘要
沿同前缀 `artifacts.json`；两个 `cookie-export-*-build-index.html` 只保留当前
嵌入入口身份。构建目录在 helper 退出时已回收，不复制共享缓存或改真实安装。

最终 `cargo test --locked --offline -p fury-desktop`：Windows 80／Linux 79
通过，零失败；TypeScript 和 5 个 JS 模块语法、diff 检查通过。最后删除超时旧分支
后重新构建两平台，并在最终 Windows 900 导出、Windows 双尺寸 Firefox 导入和
最终 Linux 双尺寸 Chromium 导入／GTK 保存路径实际加载同一新入口，全部退出 0。
团队 `verify-profile-metadata-team.py --handoff` 也退出 0：两实际 WebView 当前入口、
PG 当前授权／撤权／重授、manage-only 清理确认、正常 stop/start、owner→member→
owner Cookie、密钥轮换和同 WebView A/B/A/B/A 账号隔离全部通过。原专用超时
分支只匹配已无桌面调用的方法；最后删除未改变上述团队行为及现有 manage 预算。
团队 PostgreSQL 自动删除，无持久卷；所有本轮原生夹具回收检查通过。

本节完整关闭 EW25 的旧桌面导出入口子项；EW25 原最终清理与跨核整体验收保持
待完成，Firefox 存储／团队及其他原缺口仍按 STATE 记录，57 项原总数和状态不变。

### 44.12 EW25 平台层静态检查与冗余清理（2026-12-17）

接续原最终技术债清理。Windows 的严格 Agent Clippy 检查实际停在平台库：
CreateFileW 传入多余可变引用、Windows 管道地址同类型转换和关闭窗口的重复条件层级。
本子项原位清理这三处，保留 Unix 地址类型转换、句柄继承／所有者权限和逐窗口正常
关闭语义。验收为 Windows／Linux 平台库 all-targets 严格 Clippy 零诊断、现有平台
回归通过，以及重建 Agent 后的两核实际启动／Cookie 保留／正常关闭与夹具回收。
复用既有编译缓存和生命周期验证器，不新增依赖、兼容层或测试专用生产接口。
Linux 首轮另定位四处 u64 同类型转换，位于文件描述符限额和可用空间读取；同样原位
删除，保留原限额、饱和乘法和失败结果。库的发行目标继续为既有 64 位平台。
实际 Linux 生命周期验证另暴露无关模块依赖：为使用一个 BiDi 连接类，验证器四次加载
整份独立资格脚本，连带要求 psutil／websocket。改为复用本仓库标准库 WebSocket
实现，保留连接超时和协议错误断言；用同一实际双核与私有 Cookie 桥接验收替换结果。
原 CI 的 Linux 平台检查和 Windows 交叉检查改用该严格 Clippy 命令；仍只检查轻量
平台库，不将 Agent 的其余诊断忽略或扩展为全仓库零告警声明。自有 custom/main
推送不在既有 main 触发条件内，实际托管 CI 结果与本机验证分别记录。

`cargo clippy --locked --offline -p fury-platform --all-targets -- -D warnings`
Windows／Linux 均退出 0；原诊断分别 3／4 处，现均 0。`cargo test --locked
--offline -p fury-platform` 分别 18／24 通过，零失败。Windows 无关 Unix 变更前的
完整生命周期、Linux 最终构建的 Chromium158／Camoufox159 完整生命周期和两端
私有桥接均实际通过；桥接覆盖六种身份、精确导入导出、限额失败恢复、取消与正常
关闭，保留原页面／其他环境／两跳租约。Linux 首轮的失效 DISPLAY 与后续资格模块
附带 psutil 缺失均保留失败日志；用现有私有 X11 和标准库协议客户端解除，产品边界不改。
验证器的 Python 语法／Ruff E9,F、CI YAML 解析与命令合同、diff 检查通过。

最小证据为 `dist-win/platform-{clippy,tests,lifecycle,bridge,sidecar}-*`。
两个 sidecar 通过既有 sidecar.mjs 同步；Windows Agent／sidecar SHA-256 为
`ed4545cf6aaf348003b079a4afb5f3574a50579c385ec22884f6126d1da99458`，Linux 为
`589ec51c0327e3f326b2c77b4c9c52a45eebca27ab4391d349c5d07549faead5`。
生命周期夹具、Secret Service、私有 X11、浏览器和根均按原 finally 回收；真实安装、
用户环境和外部服务保持原样。该平台清理子项不关闭 EW25／EW26／AG17 原父项，
其余 Agent 静态诊断仍需按实际调用链处理，不计为平台零告警的一部分。
最终 Windows Agent 另用 `python -S -B tools/verify-cookie-lifecycle.py --agent
target/debug/fury-agent.exe --core <现有 Chromium> --gecko-root <现有159>` 完成双核
全流程，退出 0，确认验证器在禁用 site-packages 后仍可运行；对应
`platform-lifecycle-windows-final.log`。源码／两平台产物摘要保存在
`platform-artifacts.json`。托管 CI 尚未在本轮运行，macOS 未在本机动态验证。

### 44.13 EW25 工作流运行上下文原位合并（2026-12-17）

接续原技术债清理。Agent 的 Clippy 基线含 54 处独立诊断，其中现有 runner.rs
有 5 处过长参数列表。可视化流程和脚本的 checkpoint、执行、信任复核和管道发送
反复传递同一 Store／Farms／task／run／profile／Invocation。将这组固定运行身份
原位合成只读上下文，两条执行路径共享，调用点不再复制顺序参数；可变变量、trace、
暂停控制、页面和截止时间继续按原作用域管理。不新增执行器、调度器或兼容接口。

保留 AG06–08 和原可视化流程合同：固定版本、凭据隐藏、每次信任复核、精确 claim、
暂停／单步、取消、脚本各自超时、EOF 进程树回收及崩溃不重放。验收为旧签名／调用
归零、该文件 Clippy 诊断归零、两平台 Agent 回归，以及真实可视化页面流程和两语言
脚本的正常／失败／取消／恢复／触发闭环。原界面、数据库、权限和浏览器归属均不改。
Windows 首轮脚本全套在每个子树已确认退出后，最后的裸 PID 汇总断言仍失败。
为防后续新进程复用旧编号，验证器改为记录所观察进程的创建代次，最终只检查同一
代次；Linux 使用 /proc 启动时钟，Windows 使用同一句柄上的 GetProcessTimes。
每个子任务即时退出断言、错误结果和原限额均保留。新增真实子进程身份／退出回归，
保留首次失败证据，不根据裸 PID 杀掉其他进程或将失败结果转绿。

Windows 实际触发矩阵另在“启动后超时”夹具失败。增加任务终态诊断后确认原 1 秒
预算在解释器启动前已返回正确的 wf.timeout；原检查却继续等源代码 Started。
该夹具仍使用运行 20 秒的原脚本，将固定超时改为 5 秒，要求观察 Started、最终
wf.timeout 和原用户浏览器仍存活。产品超时逻辑、1 秒下限和其他回收断言不改，
源代码未开始就终止时立即报告原任务／trace 状态，不再无效等待整整 30 秒。
首次失败和带具体状态的复现分别保留在 runner-triggers-windows-before.log 和
runner-triggers-windows-startup-before.log。

最终 Windows Agent 独立 Clippy 诊断 54→49，runner.rs 5→0；Linux 总48，runner
同为0，不宣称整个 Agent 零告警。`cargo test --locked --offline -p fury-agent`：
Windows 679／Linux 687 通过，零失败，各保留2项原有忽略。两平台原
verify-workflows.py 实际页面导航／清空填入／凭据／提交、分支循环、加密截图、批量、
暂停单步／取消、崩溃不重放、完整加密备份恢复全部通过。最终 verify-scripts.py
两语言正常／失败／取消／超时／撤信任、秘密隐藏、Agent 崩溃、EOF 回收、背压及
限额通过；两平台 --triggers-only 最终版本也完整退出0，固定间隔、同打开代次、
原用户浏览器保留、换代隔离、崩溃不重放、撤信任后停止通过。

`python -B tools/test-fixture-cleanup.py` 共48项：Windows35通过／13跳过，Linux
34通过／14跳过，零失败；新真实进程代次回归两端通过。Python 语法／Ruff E9,F、
旧签名与唯一调用点、diff 检查通过。最小证据复用 dist-win/runner-{clippy,tests,
workflows,scripts,triggers,cleanup,sidecar}-*；最终 Linux 脚本／触发为 *-final.log，
保留前次成功和失败，不将其混作最终结果。夹具、解释器／浏览器、私有 X11 和根按
既有 finally 回收。重建和原脚本同步的 Windows Agent／sidecar 摘要为
`a5f276dec2796afdf5ec43a4c103a7edba24a92673f4c3e4ede598b17aba3028`，Linux为
`a132eaf6f78630927f58c48c2ffef2207eed1b3edda1d8749135c0de9290f2b0`；
runner-artifacts.json 记录源码、验证器和产物身份。该清理子项完整关闭，EW25 原
最终整体验收保持待完成，57项父任务状态不变；未替换真实安装或部署外部服务。

### 44.14 EW25 过时启动架构说明原位替换（2026-12-17）

现有 docs/01-architecture.md 的流程仍将本地启动写成必经服务器、Agent 取锁、
临时数据目录、pipe 配置、必有 CDP、关闭上传增量并擦除目录，且声称无未同步标记。
本子项仅按现有源码替换这些说明及紧邻的模块／载体合同，不新增产品行为或部署声明。
保留文档俄语，将失效行号改为对应源码链接；区分 Unix fd 与 Windows HANDLE、
Chromium 与 Gecko 原生配置／协议，以及团队限制、持久目录、整包上传、异常关闭、
unsynced/version 与冲突副本。明确这些标记不是自动重试队列或完整断电恢复保证。
原“未来可做”的预热也改为现有 Agent warm/farm 事实，不将其放入浏览器内核。

验收为相对链接有效、逐条对照原桌面／Agent／Carrier／同步源码、过时语句无残留，
并检查 diff。未变生产代码不重复构建或把文档检查当运行验证；本轮实际工作流和
两核生命周期证据仍按 §§44.12–13 各自的产物身份记录，不替代剩余 Firefox 资格。

最终检查13个相对链接全部存在，对照8个当前源码文件的载体／锁／目录／协议／
恢复合同通过；5条旧启动／传参／增量／擦除／缺少标记说法归零，diff检查通过。
该文档子项完成；不改变原父项总数或将现有未完成的断电恢复写成已实现。

### 44.15 EW25 Agent 等价冗余表达式清理（2026-12-17）

沿最终 Clippy 基线逐处核对冗余引用／复制／类型转换、可直接表达的布尔与 Option
判断、成对切片、固定范围判断和旧测试初始化。只原位替换已核对等价的表达式与
文档缩进，保留 DNS 长度／类型、IPv4/IPv6、UTF-16 尾片、HTTP 导入分页终止、
Cookie 权限／关闭结果、调度时刻和取消持锁语义，不新增依赖或 lint 忽略。
结构性的大枚举／长参数／测试串行锁诊断另按实际合同处理，不以本子项一并关单。

验收为两平台目标诊断归零、完整 Agent 现有回归通过、重建同步 sidecar 后的实际
两核 Cookie 生命周期／工作流／备份结果保持，以及源码 diff／旧写法检查通过。

最终 `cargo clippy --locked --offline -p fury-agent --all-targets --message-format=json`
两平台退出 0。本批 Windows 34 处目标诊断移除，Agent 从 49 降至 15；Linux 从 48
降至 16，两端目标诊断均 0。共享库仍有 7 处既有诊断；结构性诊断不计入本批归零。
`cargo test --locked --offline -p fury-agent` 最终 Windows 679／Linux 687 通过，
零失败，各 2 项既有忽略。Linux 首轮设备调度测试在空启动列表 remove(0) 失败，
单项及后续同源码完整套件通过；保留原失败，不将尚未复现的根因写成已修复。

Windows／Linux 均由现有 `sidecar.mjs --debug` 重建并同步。最终产物的
`verify-cookie-lifecycle.py` 双核完整流程及 `--gecko-bridge`、
`verify-workflows.py`、`verify-backup.py`、`verify-mcp.py --console-only`
均退出 0；Windows 另有 `verify-mirror.py` 与
`verify-proxy-import.py --protocol-failures` 通过。覆盖实际 Chromium／Camoufox
启动、Cookie／租约保留、取消与正常关闭、流程调试／恢复、加密备份恢复、控制台
授权／脱敏及同步回执。Linux 使用原私有认证 X11 和独立 Secret Service。

备份验证器首轮 Windows 在手动 CDP 关闭后紧接 Stop，与 Agent 正常回收竞争，
返回 profile.operationBusy。删除这次重复关闭及专用 helper 导入；通过原 Stop
入口断言 stopped=true／forced=false，再用真实浏览器恢复 Cookie／LocalStorage。
最终两平台完整备份创建／恢复／重启／夹具回收通过，产品互斥和失败断言保留。
Linux 包装首轮漏启 Secret Service，后用原隔离环境解除。Windows 桥接首轮
ck.outcomeUnknown 在同产物复测完整通过；原因未确认，无产品代码或断言调整。

最小日志沿 `dist-win/redundant-*`，原失败用 before 后缀保留；
`redundant-artifacts.json` 绑定 21 个 Rust 源文件、最终备份验证器和两平台产物。
Windows Agent／sidecar SHA-256 为
`220336179a5677e12048157991c7478b94a4704505eb1a88fea140651b32d4e0`，Linux 为
`db4714703e0f1737be81fcf77024372b76356ee6b886bf8aeb6f41cf9bd3a80c`。
Python AST、Ruff E9,F、diff 和新增 TODO／忽略／调试宏检查通过；自有夹具均退出
并回收，保留复用缓存及上述最小证据。该清理子项完成；原 57 项仍为 27 已验收／
17 部分／13 待完成，原生资格、团队及其余父项缺口保持，实际安装和外部部署另行验收。

### 44.16 EW25 Agent 测试结构与环境锁清理（2026-12-17）

继续剩余测试诊断。两个写 FURY_HOME 的异步测试在执行器内获取全局同步锁；
改由同步测试入口先持锁，再运行本测试的 current-thread Tokio runtime，保留原
串行环境边界和恢复／真实代理断言。Gecko、MCP tasks 的原测试模块移至文件末尾；
Gecko 的常量断言改为实际 release() 是否符合当前平台，不删除平台资格检查。
只调整测试，不新增生产入口或忽略。验收为两平台对应五处诊断归零、完整 Agent
回归及变更结构检查通过；复用 §44.15 的未变生产代码运行证据，不冒称修复间歇失败。

最终两平台 `cargo clippy --locked --offline -p fury-agent --all-targets
--message-format=json -- -D clippy::await_holding_lock -D clippy::items_after_test_module
-D clippy::assertions_on_constants` 均退出 0，五处目标诊断归零；其余 Agent 为
Windows10／Linux11，共享库仍 7。完整 `cargo test --locked --offline -p fury-agent`
分别 679／687 通过，零失败，各 2 项既有忽略；原核心数据恢复、FURY_HOME 还原、
真实本地 CONNECT／Geo、Gecko 资格和 MCP 脱敏／信任边界测试均通过。
四文件的生产部分与上一提交逐字去空白比对一致，测试名称及数量保持；无新增
allow／TODO／宏调试或重复实现。模块移动时曾带走 endpoint 的说明注释，编译
检查发现后归位；修正后的两平台检查及完整回归通过，原失败保留在 before 日志。
最小证据沿 `dist-win/test-structure-*`，`artifacts.json` 绑定最终四文件及生产等价
核对；本节只关闭测试清理子项，不将已有 lint 忽略或剩余 Agent 诊断写成全仓库归零。

### 44.17 EW25 共享数据类型清理与十六进制输入边界（2026-12-17）

沿剩余共享库诊断核对七处实际调用。保持代理行号／逐行错误和导入限额、权限位
合并／角色上限、Persona 校验和错误原文。两处代理批量解析返回类型共用命名类型，
权限集合将原 from_iter 位合并实现移为标准 FromIterator，不保留平行方法。
十六进制解码的字符串切片对部分偶数字节非 ASCII 输入存在边界 panic；先以实际
SealedProxy／BundleUploadRequest／BundlePart 的六个字段复现，再保留原 ASCII
接受结果并明确拒绝非 ASCII，使其返回原 invalid hex 错误。验收为回归前失败／
后通过、共享库严格 all-targets Clippy 归零及受影响消费者回归，相关证据原位记录。

同因检查又定位 OTP URI 的百分号解码和备份／Cookie 密钥解析两处未保护字符串
切片，均以实际解析入口复现。OTP 改从原始字节借用两位并验证 UTF-8，保留原
无效转义原文、plus／空格及合法百分号编码；备份键在固定长度之外先验证 ASCII，
保留原有效键及失败码。server／desktop 十六进制入口、OIDC challenge 和 Agent
IPC key 已有 ASCII hex 前置判断，保留现有合同。共享库 all-targets 另发现三处
旧测试诊断：TOTP 范围、分组单元素 clone 及移动画像的 Box 测试表，同批原位处理。

实际三项原入口回归均先退出 101，保留 `not a char boundary` 的失败输出：API
六字段、OTP label／issuer、备份 64 字节密钥。最终 `cargo test --locked --offline
-p fury-shared -p fury-agent -p fury-server -p fury-desktop`：Windows 分别
162／680／69／80，Linux 162／688／69／79 通过，零失败；仅 Agent 各两项既有忽略。
新增五项回归覆盖三处边界、全部字节／空值／ASCII 大小写及标准权限 collect 的
空集／重复／序列化兼容。画像的 12 个拒绝场景名称／顺序保持，移除 Box 测试容器。
Linux worker 另原位删除同结果的 Ok／? 包裹，仍保留 UTF-8／端口零值错误合同。

`cargo clippy --locked --offline -p fury-shared --all-targets -- -D warnings`
两平台零诊断，包含 7 个原生产诊断及 3 个补充测试诊断；Agent all-targets 最终
两平台各 10 条结构性诊断，不新增忽略。源码 diff／调用关系／单一权限 fold 检查通过。
重建并用原 sidecar.mjs 同步后，最终两平台实际 Chromium／Camoufox Cookie 生命周期、
两跳租约／取消／正常关闭及完整手工加密备份创建／恢复／重启／Cookie 读回通过；
Windows 代理协议失败矩阵亦通过。Linux 私有 X11／Secret Service 与夹具退出回收。

Windows 生命周期首轮非调试 Gecko 在 asked=true、无协议通道下等待 10484ms 后
强制终止，返回 ck.cleanupFailed；同产物补取关闭诊断后完整复测通过，原关闭请求／
等待／失败断言均未改。该间歇关闭原因保持未确认，仍属原稳定性缺口；不以本批
修复三处输入 panic 代替其根因。日志沿 `dist-win/shared-cleanup-*`，原失败保留
before 后缀；三个 panic 原始证据另沿 `shared-{hex,unicode-*}-before.log`。
最终源／产物摘要为 `shared-cleanup-artifacts.json`。Windows Agent／sidecar 为
`cf010b1dd7a852f1336d1df507844b4fc730ddfb8e03150034912d5062af699a`；Linux 为
`a6ebd53ca05be06644f84350cb6e34cc776f62f05f88bdf3a055020b2adab932`。
开发产物已验证，真实安装／签名发布／外部部署保持原边界；57 个父任务状态不变。

### 44.18 EW25 Agent 剩余结构性诊断收尾（2026-12-17）

接续最终两平台各 10 条诊断，逐调用原位处理：CDP 连接在 tabs／Page 间共享
同一 Box 所有权；上传准备的五元组改为有名结果并迁移生产／测试调用；令牌查询
直接从 SQLite 行解析已有摘要；TCP 私有 Mac 枚举变体统一命名。Cookie 列表参数
沿原序列化字段组合，启动／设备通道／上传 bundle 复用各自真实生命周期数据。
保留 wire shape、角色／撤权、租约、取消持锁、正常关闭、错误码和上传确认语义；
不加忽略、shim 或平行实现。验收为两平台 Agent 严格 all-targets 零诊断、完整
受影响回归和最终双核／上传／团队运行路径验证，不以本节替代仍缺的原功能验收。

现有 Linux CI 的 platform 检查扩为 Agent／shared／platform 同一次严格 all-targets
检查；同命令已在本地 Windows／Linux 各退出 0，YAML 结构核对通过。保留 Windows
轻量平台交叉检查；托管结果仍以 GitHub 实际记录为准，不将配置或 Fork 同步当成
托管 CI 已通过或原生 Agent 运行验收。

设备运行验证首轮在 POST start 的固定 10 秒客户端等待处退出 1；独立同产物
android-host-probe 实测 21.787 秒且所有原固定摘要／KVM／隔离校验通过，失败根已
回收。验证器将仅该实际启动响应的等待设为 100 秒，保留其他 10 秒等待和全部
202／最小 DTO／幂等／实际终态断言；Agent 通道及 SDK 完整校验不因修复时限改变。

Linux TLS／SDK／网络回归另暴露既有端口回收断言：EthernetSink 的线程已退出、
listener fd=-1、连接已拒绝，内核仍有 TCP TIME_WAIT（06），立即无复用 bind
返回 EADDRINUSE98。以真实无效帧及对端 EOF 已定向复现，非存活监听或线程泄漏。
原位将该断言改为已关闭 fd＋拒绝新连接，保留线程退出、错误帧及截断／提前断开
检查；不改网络收发或加入 SO_REUSEADDR。先保存失败与内核观察，再重跑原套件。

最终 `cargo clippy --locked --offline -p fury-agent --all-targets
--message-format=short -- -D warnings` 两平台均退出 0，10 条原结构性诊断归零；
`cargo test --locked --offline -p fury-agent` Windows 681／Linux 689 通过，
零失败，各 2 项既有忽略。新增 Cookie list 回归覆盖默认 100、所有原字段、
未知字段／类型错误拒绝及 metadata／export 权限选择。源码／旧符号核对通过，
设备通道仍由 supervise 持有直到 child.wait 结束，不提前关闭 receiver。

两平台现有 `sidecar.mjs --debug` 重建同步后，实际双核 Cookie 生命周期、
工作流、MCP 全页回归和完整手工加密备份恢复均退出 0。Windows 临时 PG／真实
server／双 Agent 的当前权限、正常加密交接、失锁／撤权和 Cookie 操作通过；
本次不含原生双客户端 UI。Linux `verify-devices.py` 最终退出 0，实际双 AOSP
启动／DNS 双跳／多语言输入／APK／任务／持久化／崩溃恢复／失败项重试及删除
回收均通过。首轮 start 超时和 TIME_WAIT 失败证据按上文保留，不调整 Agent
关闭预算、SDK 摘要、权限或租约规则。

最终 Agent／sidecar Windows SHA-256 为
`94f4317e65c5e3e0d853368b0db4b57cbbe4b9d85f9ff587f6c040cbcfab8a69`，Linux 为
`9943640625118f8169992494e735f8a392a8bb4e8a35150b73edc98f4d01474b`。
证据沿 `dist-win/structure-*`；第一轮退出的设备夹具和最终双平台夹具均已回收。
此子项本地验收完成，原 57 项依旧 27 已验收／17 部分／13 待完成，EW25 原父项
仍依赖完整跨核资格与 EW24。手机响应修复的 APK 与原生回执验收沿 PM §32.15。

### 44.19 EW23 签名预览的时钟回拨边界

§38.2 的 Linux158 首次旧计划断言返回 sc.expired；原断言串行重跑通过，采样
另见约0.68秒 wall-clock 回拨。三条签名预览校验均重复要求 expires_at 不晚于
当前时间加600秒，存在刚签发后时钟回拨便误判的源码条件，精确复现后才修复。
范围为同一 Cookie 清理／导入／导出执行器：有效期仍由服务端签名的到期时刻决定，
不改变签发600秒、真正过期、操作者／环境／数据版本绑定、权限与确认栅栏。
固定任务内时钟覆盖回拨1秒、到期边界、真正过期和篡改未来到期时间，实际执行
原请求并核对结果／零写入；先保留旧条件失败，再完成两平台及原真实双核回归。

三项完整请求测试在原条件下均确定失败于回拨1秒。现仅删除三处冗余未来上限，
保留绝对到期和到期字段本身的签名绑定；三项测试的四类边界全部通过，伪造到期
字段与真正过期均零写入。时钟替身仅限cfg(test)内当前异步任务，不修改宿主时钟。
最终Agent Windows688／Linux697项通过，各2项既有忽略；两平台全target严格Clippy
退出0。原verify-site-data／verify-focus以最终sidecar及重建嵌入桌面，完成两平台
159／158的后端、Windows两尺寸／GTK原生、同领域HTTP、权限／撤权／取消／隐私、
重开／其他来源保留，全部退出0。真实运行未注入时钟；确定回拨因果由前述固定测试
证明，不将首次未采样失败的瞬间写成已证实。signed-preview-clock-artifacts.json
绑定最终源码／产物与原失败／最终日志，全部本轮临时根和会话退出回收。

### 44.20 EW25 桌面代理导入输入与剩余冗余收尾

接续桌面端七处实际 Clippy 诊断：粘贴导入与供应商团队导入共用同一有名输入，
替换原八／九参数传递；所有前端调用仍使用既有 api.importProxies，原位更新唯一
Tauri 传输映射。保留协议优先级、选中行、逐行协议、检查地址、本地／团队路由、
供应商幂等回执和捕获的会话归属。设置路径统一借用 Path；其余只做等价表达式和
文档注释修正。无新依赖、并行导入器、真实代理改写或安装／部署。
验收为 Windows／Linux 桌面严格 all-targets 零诊断、完整桌面回归、真实当前
嵌入入口的本地及团队加密导入、失败／重放／权限与资源回收；原父任务总数不变。

原完整 Windows 原生回归在导入／绑定独立读回之后，打开环境编辑中的国家菜单，
按 Escape 导致整个编辑窗消失。useProxyDialog 在 dialog 上的原生冒泡监听早于
React 根处理子控件事件，Select 的 stopPropagation 来不及阻止父关闭。沿现有
hook 改在 document 冒泡阶段处理，继续核对最近 dialog 归属并尊重已处理事件；
不改菜单样式或新增键盘实现。原严格回归保留失败，补明确的菜单／父窗／焦点与
第二次 Escape 检查，最终实际重跑；此问题亦属于原 EW24 的键盘验收。

两平台 `cargo clippy --locked --offline -p fury-desktop --all-targets -- -D warnings`
退出0；`cargo test --locked --offline -p fury-desktop` Windows82／Linux81通过，
零失败。新增两项输入合同测试覆盖完整字段、默认值、选中行／逐行协议、未知字段
与错误类型拒绝。TypeScript、Python AST／Ruff F,E9、三个JS入口语法及diff通过。
最终前端入口为index-4kthCfhm.js，实际Windows原生1280／900深浅主题的自动检测、
精确选中导入、独立Agent读回、草稿／窗口重启、绑定保护与菜单Escape回归全部
通过。GTK真实来源／迁移六行、四个代理身份、原值／加密／重启保留、普通与搜索
菜单Escape关闭及焦点恢复通过；两平台构建目录与原生夹具均沿原finally退出回收。
真实Cookie组件的合成传输回归全部通过，只证明其组件行为，不替代真实内核验收。

### 44.21 EW25 服务端等价冗余与审计行类型共用

沿当前 Server 的31处诊断，先处理确定等价的排序、十六进制长度和自动解引用，
将错误附着到测试模块的过时RLS历史说明替换为当前授权／连接回收说明；审计分页和真实RLS
测试共用同一已有列合同，避免两处六字段类型同步维护。保留所有SQL、绑定顺序、
事务／RLS／当前租约、错误码、序列化字段与排序稳定性，不修改数据库或部署。
完整Server回归与实际一次性PostgreSQL团队权限／审计／回执验收后关闭此子项，
其余复杂行结构和原父验收继续按实际缺口保留，不以本子项宣称全服务零诊断。

实际Server诊断31→19，两平台剩余均仅type_complexity，未添加allow。普通套件
之外，复用PostgreSQL16-alpine镜像与临时tmpfs，以NOSUPERUSER／NOBYPASSRLS的实际库所有者
分别执行 `DATABASE_URL=<一次性数据库> cargo test --locked --offline -p fury-server
-- --nocapture`：Windows69／Linux69通过、零失败，日志均无SKIPPED；审计查询、
恢复路由和真实RLS按原测试运行。首次双绑定的夹具启动失败保留，改为逐平台单一
loopback／WSL私网绑定完成；每次退出核对容器自动移除，无持久测试卷。
两平台最终桌面均独立核对二进制内嵌server-kit内容与本次四个Server源文件一致，
不将旧壳携带的源码包当成当前交付。源码及产物／日志摘要沿dist-win的
desktop-debt-*／server-debt-*最小证据。原57项状态仍为27已验／17部分／13待完成。

继续收尾剩余19处复杂行：在原查询附近定义有名结果，优先直接复用已有Open／
LoginEntry，删除重复解构映射。仅为表达式和同名连接列添加内部列别名，保持查询
表达式、筛选、排序、锁、绑定、事务与外部JSON合同。记录两平台严格Clippy、
真实非特权PostgreSQL完整套件、现有团队权限／身份／分组／加密交接实际回归的
命令及退出结果；逐项独立读回日志。最终重建并核对桌面嵌入的server-kit，再
同步Fork。此前31→19与中途失败证据继续保留，全部通过后才更新清零结论。

最终 `cargo clippy --locked --offline -p fury-server --all-targets
--message-format=short -- -D warnings` 在Windows／Linux均退出0，31处原诊断全部
清零。新增真实路由／数据库测试建立非空项目／授权／代理／环境／凭据／共享／
回收站及成员／会话／登录记录，核对各自字段、密文、遮罩和计数。夹具首轮缺少
必填timezone／languages而返回422；保留该失败，补齐夹具，不降低生产校验。
最终两平台同一真实PG命令各70通过、零失败、零SKIPPED。最终独立Server已重建；
两端桌面也重建并从实际二进制定位内嵌gzip，10个本轮Server文件逐字节一致。
Windows／Linux均为index-4kthCfhm.js；保留构建入口与源码／产物摘要。

最终Linux独立身份回归和真实团队Cookie全生命周期均退出0：分组／顺序／
身份预览／权限与撤权／租约／强制接管／双Agent加密交接／下次启动不重放及
站点清理后独立读回全部通过。所有对应临时PG、浏览器、私有X11／DBus／keyring
与可写数据退出回收。Windows最终身份回归通过；团队首次终验的入口断言读取了
原desktop/dist的旧index-DoN8v6WZ.js，真实壳已加载本轮index-4kthCfhm.js。
保留该严格失败，使用既有FURY_WORKSPACE_INDEX明确绑定本轮保留的构建index
重验，保持入口一致性断言；不将这次输入身份错误混同于此前未知WebView关闭。

绑定本轮index后的最终Windows同产物团队回归退出0：两原生WebView均核对
index-4kthCfhm.js；真实PG、Cookie／权限／站点清理、加密交接与失锁、供应商
并发一赢家、丢回执重试保留原密文、授权／撤权，以及正在执行和排队导入的
账号切换隔离全部通过。旧团队原值及新团队空记录独立读回，桌面配置摘要保持，
原生窗口、Agent与临时数据库退出回收。EW24键盘与EW25桌面／Server诊断清理
子项已验收；原双核资格、集成平台矩阵和发行／安装条件继续开放。

诊断最小证据desktop-debt-diagnostics.json保留38条基线与两端各19条中间诊断、
位置／消息／源码片段和原摘要，回收三份共1,774,118B的依赖编译消息及退出的
一次性数据库驱动脚本。原生失败与最终日志继续保留；历史拒删目录／参考文件
仍由宿主解除原删除限制，不经其他入口重试。兼容构建缓存与回滚产物继续保留。

### 44.22 EW24 工作流与脚本修复的原生缩放已验证（2026-12-18）

沿§13／T07对当前真实编辑器补齐900×560／1280×800、明暗、100%／150%／200%
页面CSS缩放。复用原verify-ai原生隔离入口、Agent与模型协议夹具；不改系统DPI、
用户设置、真实环境或Docker。先量测现有弹窗、编辑区和控件是否仍在视口及有效
滚动区内，再针对实际失败原位调整尺寸／滚动，不另建编辑器或依赖。

验收覆盖图形工作流与脚本源码、可收起修复面板、长名称、完整发送确认／取消、
差异预览与独立应用确认／取消、Tab焦点可达和Escape关闭／焦点返回。确认弹窗
必须完整可滚动，原编辑区始终可达；取消不改已存原稿和版本、不自动执行脚本。
命令、真实量测和截图保留在既有dist-win；Linux待Ubuntu恢复后在同一合同续验，
Windows子观察完成不关闭EW24或AG12整个父项。

图形步骤的名称须在卡片中换行，不侵入移动／删除按钮；用真实文字宽度与按钮
位置检测，并以Tab确认步骤选择和删除控件可达，取消／关闭后原步骤保持。
编辑器栏数按弹窗实际CSS可用宽度响应，避免页面放大后仍套用原窗口的宽屏两栏；
保留原980／1100断点、正常宽屏布局及各模态确认的有效范围，原位替换断点规则。

同一原生会话连续移除／重建连接后重挂载脚本面板，应保留现存选择；旧回执的
连接已删除时改选现有首项，无连接时为空。旧任务回执保留，不因恢复选择自动
发送。矩阵同时读回选中ID和旧request_id，再经普通控件确认新的修复请求。

Windows真实嵌入UI已完成全部24组合（两种尺寸×两主题×三档缩放×图形／脚本）。
原900×560／150%弹窗量测right1302、bottom780，修复后为right876、bottom530；
200%为right868、bottom520。旧vw／vh尺寸改为遮罩内百分比，编辑区保留最小高度，
确认框可滚动，编辑器断点原位改为实际容器宽度。原步骤名称因按钮nowrap侵入
操作区的断言已复现失败；名称换行、单栏与Tab到选择／删除按钮现全部通过。
移除旧连接并重建后，旧回执中的connection_id曾使发送永久禁用；刷新现在保留
有效选择，失效时选择现存连接，普通控件确认新请求后才发送，旧回执不自动重放。

```text
python tools/verify-ai.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --editor-zoom --build-ui
AI_WINDOWS_EDITOR_ZOOM: PASS (24/24)
AI_WINDOWS_MODEL_SELECTION: PASS (4/4; retained receipt, no automatic resend)
AI_NATIVE_DATA: PASS
AI_NATIVE_CLEANUP: PASS
```

同一最终产物重跑原完整Windows模型／脚本入口退出0：普通对话和MCP独立确认、
停止／429／失联未知、脚本非法／超限／截断／陈旧结果、20版本上限、独立应用
取消、原稿／候选读回、桌面及Agent重启恢复、历史版本还原全部通过。前端回归
13/13、TS未使用检查、Ruff及Node语法通过；未改Rust服务，复用原双平台服务证据。
已查看明暗／900／1280的150%与200%步骤和差异截图，页面及网络错误为0。

最终Desktop SHA256为6fe8f12affc7e6506db7ea745028c8af944e0833814adf3dbab104229fc81cf3，
Agent为f1842882a8b47717d401c93261a10aaed1f4a041d84e0844ab63e1d41a400c32。
既有dist-win内保留editor-zoom-runtime及原超界／步骤遮挡基线日志与矩阵截图，
完整回归仍用ai-workspace-windows-runtime.log；无新增依赖、平行实现或临时入口。
本轮夹具、连接、原生窗口、Agent、监听及构建暂存已由原finally回收，安装设置
摘要不变。历史拒删路径继续保留；Linux同矩阵在Ubuntu恢复后续验，不重启Docker。

Linux续验沿同一`verify-ai --editor-zoom`入口和原生AT-SPI驱动，复用已资格私有
Docker／X11／DBus／Secret Service及现有嵌入页，不重启共享WSL或另建依赖树。
图形／脚本×两主题×900／1280×100／150／200%共24组，普通键盘完成发送确认
取消、完整差异、独立应用取消、Escape及焦点返回，Agent独立读回原稿／版本／
无任务执行。Windows／GTK共享现有观察器和几何／控件可达量测，实际操作仍走各自
原生控件；旧连接回执与新连接的四组重挂载检查保持原合同。先实测原UI，发现真实
失败再原位修复，不以DOM强制点击、隐藏溢出或跳过小窗口关闭该子观察。

原GTK复现1280／150%下弹窗CSS宽821／clientWidth820，而`@container(max-width:
980px)`仍为grid；等待五秒仍同值，900／150%则正常。仅替换该编辑器的断点判定：
沿现有980／1100阈值用真实未缩放clientWidth观察布局，移除旧container规则，不
保留两套相互覆盖的响应实现。正常宽屏仍双栏，窄幅仍原单栏／滚动／控件样式；
新增observer随编辑器卸载断开。最终用两平台24组原生矩阵验证，不将检测绕过作修复。

#### 44.22.1 Linux闭环与双平台新产物复验（2026-12-19）

同一最终UI `index-C9Pe__L-.js`分别嵌入Windows／GTK，两个平台各24组全部通过；
Linux四组移除／重建连接后重挂载保留旧request_id、选中新connection_id且不发送，
只有普通独立确认才新增请求。实际本地模型服务共16次请求，每次无tools且4096
上限；所有取消不新增请求、不改原稿／版本，未创建环境或运行脚本。每个文档关闭
后键盘焦点回到原开门按钮，Agent独立读回原草稿、空版本／无恢复缓冲／无执行任务。
1280／150%实际CSS宽821时原grid现为block，100%宽1180保留grid；900／200%
脚本差异、图形长名与删除按钮均经真实键盘、可见范围和截图核对，不隐藏整区溢出。

```text
python -B tools/verify-ai.py --agent target/debug/fury-agent.exe --desktop target/debug/fury-desktop.exe --editor-zoom
# 每种主题／尺寸／缩放／图形或脚本逐项输出，共24项：
AI_WINDOWS_EDITOR_ZOOM: PASS ...
AI_WINDOWS_MODEL_SELECTION: PASS ...  # 共4项
AI_NATIVE_DATA: PASS
AI_NATIVE_CLEANUP: PASS
docker exec -e FURY_WORKSPACE_INDEX=/workspace/dist-win/ai-workspace-linux-index.html fury-linux-verify python3 -B tools/verify-ai.py --agent /cache/target/debug/fury-agent --desktop /cache/target/debug/fury-desktop --editor-zoom --virtual-display
AI_LINUX_EDITOR_ZOOM: PASS (24/24)
AI_LINUX_MODEL_SELECTION: PASS (4/4; retained receipt, no automatic resend)
AI_NATIVE_DATA: PASS
AI_NATIVE_CLEANUP: PASS
LINUX_X11_CLEANUP: PASS
node --test tools/test-workflows.mjs tools/test-webkit-native.mjs
tests 25; pass 25; fail 0
```

两平台再跑不带`--editor-zoom`的原完整入口均exit0：真实原生模型配置／确认／MCP、
停止／限流／未知结果、脚本完整审阅／非法与超限候选／20版本上限失败保留、正常
桌面及Agent重启／原稿恢复／历史还原／连接删除全部通过，finally及安装设置摘要
检查通过。Node观察器与原Windows量测共享同一几何／控件可达函数；实际GTK输入
和Tab从X11发送，不以页面脚本点击、focus或填值冒充原生。AT-SPI的FOCUSED／SHOWING
在实际Tab后会陈旧，控件已聚焦且独立hit通过仍可能未报SHOWING；普通按钮以实际
键盘焦点＋同WebKit命中／完整尺寸核对，超长源码仍原生滚动后核对有效可读区域。
旧类状态失败、离屏前置搜索及诊断键冲突日志单独保留，未放宽产品权限／确认。

复用Windows锁定依赖只构建一次UI，两平台原target缓存构建Desktop，无新增依赖
或并列编辑器。TS严格unused、Python E9,F、Node语法、前端构建与diff全部通过；
服务源码未改，复用PM§38.24.5最终Agent Win739／Linux747及strict0，不重复重测。
最终Desktop SHA256：Windows
`05771907aada39c84ed8a96ec1a4c556f74cd06311102d3e218460b840bd6969`，Linux
`10da6852ff10f2e0228402cbe64968067a93a34c4e5ae5f58922fb655216a9fa`。
Agent保持Windows `2065e5ef…`／Linux `7b1774a9…`。旧container名称／规则已在实际
源码归零；仅保留本节失败历史，不加fallback或新TODO。

最小证据为dist-win/editor-zoom-{linux,windows}-runtime.log、
editor-zoom-ai-{linux,windows}-regression.log、editor-zoom-focused-tests.log、
editor-zoom-linux-container-query-failed.{log,json}、原明暗矩阵截图及两平台构建日志。
可写fixture、连接、Agent／窗口、X11／DBus和监听均已退出回收；兼容缓存与必要产物
保留，历史拒删路径不重试。此处完成EW24编辑器原生子观察，不把整个EW24／AG17
或依赖它的安装交付改为done；全局仍57=30V／19P／8pending。


### 44.23 EW05–08 Cookie入口可发现性与原生闭环（2026-12-22）

用户继续全局工作并询问Cookie导入／导出／管理／编辑在哪里。当前源码只有App
单选工具栏的“网站与数据”入口，ProfileTable没有行直达，未选中时难以发现。
Cookies.tsx原面板已含Cookie管理和导入／导出；不是缺少第二套Cookie实现。

修复沿原ProfileTable行增加文字Cookie按钮，普通环境列表绑定原cookieKey来源
完整身份；借用列表来自独立shared数据，不在原cookieProfile解析范围，本次维持
原行为、不暴露无效入口或扩展共享数据权限。保留单选“网站与数据”。无callback不出现、busy
禁用，不自动选中环境、不隐式启动、不改权限或读取Cookie值。全部实际管理／
导入／导出仍由原面板与Agent／服务边界执行；默认值遮罩、确认与撤权保持。
按钮title说明管理／编辑／导入导出及环境名；复用原样式，不新增图标／CSS／
依赖，AIGC Radar UI检索只返回无关spark-chart，不采用其源码。用户指南原位补
清晰路径与权限／范围限制，不把来源未知或组合分区当完整保真。

验收：原native Cookie导入和导出Windows及GTK工具从未选中行直接进入，
普通控件预览／确认／编辑／取消和读回、导出实际文件、来源／旁环境保持；原
两主题900／1280与键盘、原React Cookie panel回归。前端构建一次复用两OS
Desktop缓存；无Agent／Server行为变化，匹配原后端证据不盲重跑全套。
先在旧原生构建确认行按钮缺失，再新构建原用户路径验证。只用自有fixture，
不碰运行中的真实安装或Cookie，保持Docker／WSL运行，任务自有资源finally
回收。外部镜像提权挂载沿原问题等待，不把本次Cookie入口修复当其授权。


实测完成：前端tsc／Vite exit0，原Windows与容器缓存custom-protocol构建均exit0，
加载index-CyUNhCu3.js；未改Agent／Server源码，不重复其已匹配的完整回归。
旧桌面red确认为目标行缺Cookie按钮（30s定位超时）；Linux首轮已打开正确面板，
但测试误等Cookie management，截图实际为Cookie manager；修正测试及指南用词后
原native重跑exit0，产品路径无额外补丁。两首败各保留，不把测试误写当产品缺陷。

- Windows原import：1280／900、两主题／键盘直达，精确FPI同名Cookie编辑／
  取消／删除保留默认旁项，Header／实际文件导入、确认／草稿、10k分页／选择与
  独立内核读回均PASS（10k单次975／1152ms，不当20样本p95）。
- Windows原export：两宽均PASS；实际系统文件名／取消／保存及文件读回，
  选中／站点／共享父域／第三方分区、JSON无损及Netscape有损阻止保持。
  每次还选中目标重开原“网站与数据”，关闭后恢复未选中；无旧入口回归。
- Linux原transfer：两宽两主题／原生X11 Enter直达、CRUD精确身份、实际GTK
  文件选择／取消、10k导入及独立读回PASS（2148／2147ms），导出保存／取消与
  文件逐字段比对PASS。原pending另跑两宽并沿旧单选工具栏，300KiB输入／
  显式保存／正常启动／实际读回／应用不重放PASS；Windows同范围新直达PASS。
- 原React panel含真实App／ProfileTable行入口、原工具栏和移除环境自动关面板
  全PASS；权限／迟到响应／遮罩／撤权、创建／编辑／重开／取消等原检查未删。
  Node3脚本语法、Python Ruff E9/F与git diff --check均exit0。

证据复用dist-win/cookie-entry-{windows-import,windows-export,windows-pending,
linux-native,linux-pending,component}.log和原Cookie native截图；失败保留
cookie-entry-windows-red.log、cookie-entry-linux-native-red.log与label-failed.png。
两OS退出fixture／Agent／浏览器／桌面及Linux私有X11／DBus回收PASS，真实数据
与Docker／WSL未动。§44.23入口完整子任务通过，EW05–08原父项仍因团队／组合
分区／稳定性整体验收保持partial，57=30V／19P／8pending不变。当前用户安装
已沿原“都更新到最新”授权在空闲和保留数据条件下更新本按钮；实际安装身份、
原生入口／release文件流程及最终全量保留比对沿PM§38.29.3，不将候选内核安装
或未完成父项混入本次桌面交付。
