# Fury Android 管理端

原生 Android 应用，连接自托管 Fury 节点，管理该节点的本机环境、云设备与任务。
使用 Android 平台控件，没有 WebView、Google Play/GMS、订阅或 Pro 功能锁。
手机端不复制浏览器用户目录、Cookie 或代理凭据；团队环境仍沿用原团队客户端。

## 桌面端自托管 Android 设备

桌面侧栏“云设备”管理真实 AOSP 设备，与手机管理客户端和浏览器 Android 网页画像分开。
运行节点采用 Linux x86_64、Android Emulator、固定 AOSP 15 镜像与 KVM；Windows 通过
已运行的 WSL 节点连接，不后台开启分发版，不使用 Google Play 或订阅解锁功能。

1. 在“设置 → 设备节点”选择 Linux 节点，检查并保存已有 Android 运行目录。
2. 在“云设备”点击“创建设备”，填写名称、资源和屏幕规格，选择一个固定代理或代理池，
   并明确填写 HTTPS DNS-over-HTTPS 服务。自有 DNS 证书可在高级配置中添加。
3. 创建后设备处于停止状态；点击“启动设备”才运行。全局前置代理在 Windows Agent
   侧解析和连接，再接所选出口；WSL 的 `127.0.0.1` 不替代 Windows 入口。
4. “打开画面”提供截图刷新、点击、滑动、返回、主页、最近应用和旋转；“安装 APK”
   使用系统文件选择器，传输按大小和 SHA256 校验。文字输入支持中文、多语言、emoji
   和换行；先在设备中点选输入框，接收确认后才清空待发送文字，失败时保留以便修改。
5. “停止设备”保留已安装应用和数据，确认进程退出后才释放池内占用。Agent 或节点中断后
   显示“待恢复”，不会自动重启；“恢复设备”先核对系统存储锁，保留数据，再允许启动。
6. 删除须单独确认，并在设备停止后进行；删除只作用于所选设备，不动其他设备或浏览器环境。

“任务中心 → 新建任务”可选择“启动 Android 设备”或“停止 Android 设备”，勾选设备、
选择立即／指定时间／每日时段后明确确认；不需要填写浏览器网址或画像参数。设备使用本机
时区，执行时核对已保存节点和代理池。已在目标状态时显示“无需变更”，不重复启动。
取消仅停止后续派发：已提交的动作继续核对真实结果，已生效则明确标为部分完成，不发送
反向操作。中断后先在云设备页检查、必要时恢复，再明确重试失败项；不自动重放。
点击任务详情中的目标设备名称可返回对应工作台。手机端沿用任务查看／取消的独立权限，
会显示已生效或仍在核对的结果；未因这项任务整合开放远程 ADB 或任意命令接口。

同一池的成员由浏览器与云设备共用唯一事务选择器，保持池内独占；手工绑定固定代理沿用
原共享规则。DNS 与 TCP 走同一代理链，无系统 DNS/直连回退；其他 UDP、IPv6 与宿主私网
访问保持阻断，因此依赖这些传输的 Android 应用功能不属于当前已交付网络能力。

Android 用户盘位于 Linux 节点的 Fury 数据目录，管理记录在操作者本机加密保存。
Linux 节点本地完整备份包含其 `devices` 数据；Windows 本机备份不等于 WSL 节点的磁盘备份。
备份前停止设备，并分别备份存有用户盘的节点；不要把安装包或截图当作设备数据备份。

## 安装与连接

本地 APK：`dist-win/fury-manager-0.7.3-android.apk`。最低 Android 8.0 / API 26。
当前 APK 使用本机持久测试签名；正式发行身份属于 PM14 的独立验收。

1. 主机“设置 → 本地 API”启用服务，创建单独的手机令牌。只读连接选
   `status:read`、`profiles:read`、`tasks:read`、`health:read`；需要操作时再
   单独选择 `profiles:start`、`profiles:stop`、`tasks:cancel`。不授予代理密码读取权限。
   仅管理云设备可只选 `status:read`、`devices:read`，需要启停时分别添加
   `devices:start`、`devices:stop`；任务查看／取消另选 `tasks:read`／`tasks:cancel`。
   设备权限须明确授予，已有通配令牌不自动获得新增设备权限。
2. 节点管理员为 API 配置明确的 HTTPS 入口和有效证书，并提供节点地址、
   证书 SHA256 指纹和一次性显示的令牌。原回环 API 的监听地址不变。
3. 手机安装 APK，输入节点名称、HTTPS 地址、指纹与令牌，点击“验证并连接”。
   应用校验证书、地址、节点身份和权限后才保存；凭据用 Android Keystore
   的 AES-GCM 加密，关联节点 URL/ID/指纹，禁止备份或明文网络传输。
4. 在环境页搜索、刷新、启动/停止或查看已有体检记录；任务页显示本机任务
   摘要并按权限取消。写操作须确认，超时后只提示刷新核对，不自动重发。
5. 设备页按权限显示列表、实际状态及启动／停止按钮；每次启停单独确认。
   启动前节点检查可能需要数十秒，等待回执期间请保留连接；超时先刷新核对实际状态。
   请求提交后只读跟踪实际状态，确认设备已启动或退出后才显示完成。
   断网后保留只读摘要，手动刷新恢复；重新连接不重放启停。画面、触控、
   文字、APK 安装、恢复和删除仍在桌面端操作。

离线时保留上次摘要并关闭执行按钮；主机撤销或令牌到期后擦除手机秘密并回到
配对页。断开连接只清除本机秘密和缓存，保留非秘密节点信息，不删除或停止远端环境。
尚无体检证据显示“待检测”。证书或节点身份变化需要重新核对。
节点重装后可在配对页选择“移除此节点记录”，核对新的节点身份再连接。
没有下一页时不显示“加载更多”；横屏会将搜索与刷新放在同一行。明暗主题
跟随系统，较大字体与旋转重建保留连接和当前列表。

## 节点管理员的 TLS 入口

`tools/mobile-gateway.py` 是显式启动的节点入口，转发固定的回环 API；不改动
原 API 配置，不创建新令牌系统，不提供任意 IPC、ADB 或命令执行接口。
仅开放身份、环境及设备列表/启停、任务摘要/取消和体检历史路径；拒绝 Origin、
错误 Host、未登记路径、重复请求头与超限请求。默认没有 LAN 入口。

```powershell
python tools/mobile-gateway.py --bind HOST --port PORT --authority HOST:PORT `
  --api-port 35000 --cert CERT_PATH --key KEY_PATH
```

`HOST` 为管理员明确选择的本机接口，证书 SAN 必须匹配手机使用的地址。
证书文件可使用服务器叶证书或完整 PEM 证书链；入口输出叶证书的
`TLS_SHA256`，不输出令牌或私钥。私钥留在节点，手机只
接收指纹。此入口不处理团队授权；本机令牌不会获得团队执行权限。

## 构建与回归

需要已有 Java 17、Android SDK build-tools 37.0.0、SDK platform 35。
构建直接使用 aapt2/javac/d8/zipalign/apksigner，不引入 Gradle、Maven 下载或
另一套依赖缓存。构建暂存位于系统临时目录，退出时回收；测试签名密钥留在
用户私有应用目录，不进入源码或安装包。

```powershell
python tools/android-sdk.py --sdk-root ANDROID_SDK_ROOT platform
python mobile/build.py --sdk-root ANDROID_SDK_ROOT
python tools/test-mobile.py
cargo test -p fury-agent http::tests
```

`tools/verify-mobile.py` 在 Linux 的私有 DBus/Secret Service 会话中使用真实
AOSP/KVM 设备测试 APK，隔离 ADB、设备数据、主机 API、TLS 与代理夹具。
固定共享缓存为 Emulator 37.3.10、AOSP 35 r2 x86_64、platform-tools 37.0.3；
镜像无 Google APIs/Play。官方 SDK 二进制分发条款和各组件开源许可证分别
保存在安装目录，核对后使用；不随 Fury APK 分发模拟器镜像。

PM12.3b 桌面云设备工作台已交付设备启停、专用代理池、实际两跳 TCP／DNS、
双设备隔离、数据持久化、崩溃恢复及任务中心内的定时启停。手机首批设备管理
范围为列表、实际状态和单独授权的启停；真实手持设备验收仍单独保留。


## 云设备节点准备

桌面“设置 → 设备节点”可选择正在运行的 WSL 节点（Windows）或本机 Linux，
填写已有 Android 运行目录后检查 KVM、独立网络边界、固定版本文件与资源。
留空时使用节点用户的 `~/.cache/fury/android-sdk`；Windows 目录不能填入此处。
检查通过后点击“保存已验证节点”，保存会重新校验，失败保留原配置。
“节点检查通过”仅代表运行底座通过检查；设备操作从桌面侧栏“云设备”进入。

Windows 连接到所选分发版中已安装的 `/usr/lib/fury/fury-agent`。提示更新节点
时，先安装同一版本的 Fury Linux 包，再重试；不会自动启动分发版、下载镜像
或更改宿主代理。固定包清单由 `assets/android-runtime.json` 维护，SDK 安装工具
和节点检查共用，修改本地 `fury-package.json` 不会让损坏文件变成已验证。

开发验收 `tools/verify-android-network.py --sdk SDK_PATH --apk APK_PATH --evidence EVIDENCE_PATH`
只访问任务自建的 TCP/DNS 服务，先验证有网对照，再检查独立命名空间内的
TCP/DNS/IPv6 阻断；运行结束回收设备与临时数据。仅 `-net-socket` 会留下额外
Wi-Fi NAT，不能作为全部流量隔离的依据。该命令用于网络资格检查。维护者在
Linux 节点中使用独立测试 APK 完成实际代理、租约、隔离、持久化和恢复回归：

```bash
python3 tools/verify-devices.py --agent AGENT --sdk SDK_PATH --apk dist-win/fury-input-test-android.apk
```


## 云设备多语言输入

云设备画面中的“输入文字”使用独立的 Fury 原生输入桥接：先在设备画面中点选
输入框，再发送中文、日文、阿拉伯文、重音字母、emoji、制表符或换行，最多
4,096 个 Unicode 字符。确认由输入框接受后，桌面文字栏会清空；拒绝或结果
未确认时保留文字，且不会自动重发。无焦点时先点选设备内的输入框。

`mobile/input` 是无网络权限、无 Activity／Receiver 的小型 IME，仅由设备
worker 安装和选用在 Fury 自有 AOSP 云设备中；个人手机上的管理 APK 不包含、
安装或启用此输入法。文字走 namespace 内专用 ADB forward／LocalSocket，
服务只接受 root／shell UID；不通过 shell argv、广播、剪贴板或日志传递。
桌面会校验节点协议2，旧节点需更新 Linux 包；不会静默退回 ASCII 输入。

桥接的完整 Java 源码、协议回归与测试编辑器分别位于 `mobile/input/src`、
`mobile/input/test`、`mobile/input-test`。约17KiB的 `assets/android-input.apk`
是与源码一起维护、内嵌于 Linux Agent 的交付组件，不是临时测试输出。
节点不需要 JDK 或 Android 构建工具；维护者复用现有 SDK/JDK 构建：

```powershell
python mobile/build.py --target input --sdk-root ANDROID_SDK_ROOT
python mobile/build.py --target input-test --sdk-root ANDROID_SDK_ROOT
python tools/test-mobile.py JavaPolicyTests
```

本机验收签名仍使用原持久化私有测试密钥，未当作正式发布签名。升级须维持
输入组件签名身份；签名不兼容时保留原 App／设备数据并显示错误，不自动卸载
规避。测试编辑器仅用于隔离设备验收，不进入 Fury 安装包或个人手机管理 APK。
