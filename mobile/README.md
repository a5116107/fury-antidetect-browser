# Fury Android 管理端

原生 Android 应用，连接自托管 Fury 节点，管理该节点的本机环境与任务。
使用 Android 平台控件，没有 WebView、Google Play/GMS、订阅或 Pro 功能锁。
手机端不复制浏览器用户目录、Cookie 或代理凭据；团队环境仍沿用原团队客户端。

## 安装与连接

本地 APK：`dist-win/fury-manager-0.7.3-android.apk`。最低 Android 8.0 / API 26。
当前 APK 使用本机持久测试签名；正式发行身份属于 PM14 的独立验收。

1. 主机“设置 → 本地 API”启用服务，创建单独的手机令牌。只读连接选
   `status:read`、`profiles:read`、`tasks:read`、`health:read`；需要操作时再
   单独选择 `profiles:start`、`profiles:stop`、`tasks:cancel`。不授予代理密码读取权限。
2. 节点管理员为 API 配置明确的 HTTPS 入口和有效证书，并提供节点地址、
   证书 SHA256 指纹和一次性显示的令牌。原回环 API 的监听地址不变。
3. 手机安装 APK，输入节点名称、HTTPS 地址、指纹与令牌，点击“验证并连接”。
   应用校验证书、地址、节点身份和权限后才保存；凭据用 Android Keystore
   的 AES-GCM 加密，关联节点 URL/ID/指纹，禁止备份或明文网络传输。
4. 在环境页搜索、刷新、启动/停止或查看已有体检记录；任务页显示本机任务
   摘要并按权限取消。写操作须确认，超时后只提示刷新核对，不自动重发。

离线时保留上次摘要并关闭执行按钮；主机撤销或令牌到期后擦除手机秘密并回到
配对页。断开连接只清除本机秘密和缓存，保留非秘密节点信息，不删除或停止远端环境。
尚无体检证据显示“待检测”。证书或节点身份变化需要重新核对。
节点重装后可在配对页选择“移除此节点记录”，核对新的节点身份再连接。
没有下一页时不显示“加载更多”；横屏会将搜索与刷新放在同一行。明暗主题
跟随系统，较大字体与旋转重建保留连接和当前列表。

## 节点管理员的 TLS 入口

`tools/mobile-gateway.py` 是显式启动的节点入口，转发固定的回环 API；不改动
原 API 配置，不创建新令牌系统，不提供任意 IPC、ADB 或命令执行接口。
仅开放身份、环境列表/启停、任务摘要/取消和体检历史路径；拒绝 Origin、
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

完整设备管理页、设备代理资源池、两设备隔离/持久化与崩溃恢复属于 PM12.3b；
真实手持设备验收单独保留，不用模拟器截图替代。


## 云设备节点准备

桌面“设置 → 设备节点”可选择正在运行的 WSL 节点（Windows）或本机 Linux，
填写已有 Android 运行目录后检查 KVM、独立网络边界、固定版本文件与资源。
留空时使用节点用户的 `~/.cache/fury/android-sdk`；Windows 目录不能填入此处。
检查通过后点击“保存已验证节点”，保存会重新校验，失败保留原配置。
“节点检查通过”仅代表当前节点的运行条件已通过检查；完整设备管理仍按下方范围交付。

Windows 连接到所选分发版中已安装的 `/usr/lib/fury/fury-agent`。提示更新节点
时，先安装同一版本的 Fury Linux 包，再重试；不会自动启动分发版、下载镜像
或更改宿主代理。固定包清单由 `assets/android-runtime.json` 维护，SDK 安装工具
和节点检查共用，修改本地 `fury-package.json` 不会让损坏文件变成已验证。

开发验收 `tools/verify-android-network.py --sdk SDK_PATH --apk APK_PATH --evidence EVIDENCE_PATH`
只访问任务自建的 TCP/DNS 服务，先验证有网对照，再检查独立命名空间内的
TCP/DNS/IPv6 阻断；运行结束回收设备与临时数据。仅 `-net-socket` 会留下额外
Wi-Fi NAT，不能作为全部流量隔离的依据。此命令仍是网络资格验证，正式代理
转发、设备租约、持久化与恢复继续按 PM12.3b 验收。
