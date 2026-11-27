# Fury desktop — Windows 原生客户端

桌面端使用 Tauri 2 + React。正式客户端通过 Rust 命令调用本机 agent；
agent 负责环境、代理、浏览器启动与本地自动化接口。浏览器开发页不等于原生客户端。

## 使用

- Windows：运行当前构建的 NSIS 安装包，安装后从开始菜单打开 Fury。
- 浏览器内核与桌面程序分别安装、分别更新。缺少内核时，在客户端的内核设置中安装；
  仅安装桌面程序不代表浏览器内核已就绪。
- 本机环境不要求登录团队服务器。团队模式沿用服务器授权与组织密钥，不把本机数据自动上传。
- 默认本机数据在 %APPDATA%\Fury；FURY_HOME 可覆盖。数据目录包含数据库、环境和内核，
  与 %LOCALAPPDATA%\Fury 中的桌面程序区分。

## 代理工作流

1. **设置 → 网络连接**：读取系统固定代理或手填前置入口，检测后明确保存。
   “读取系统设置”只复制到草稿，不自动打开系统代理，不代表持续跟随或 PAC 执行。
2. **代理 → 导入代理**：粘贴混合格式或打开 TXT/CSV，自动解析，逐行预览、勾选、
   检测、确认导入。导入和检测互不代替；检测受限不等同于整个代理不可达。
3. **代理 → API 提取**：选择 1024proxy 或 Bestgo/RRP，填完整接口地址，手动提取。
   复用同一预览表、检测队列和保存路径，不自动请求供应商或重试消耗额度。
   Bestgo 明文 HTTP 接口需要明确确认；请求只走已保存前置，不回退直连。
4. 提取 URL 和返回原文只在本机加密保存。页面展示脱敏摘要；
   取消、限流、超时和响应错误保留上次有效预览及正式代理。
   丢弃 API 预览只清对应操作者的来源草稿，不删除已导入代理。
5. 会话显示请求地区、摘要标签和时长参数，不猜测实际到期时间、不显示倒计时。
   更换会话和重新提取均需显式操作，不改变运行中的环境身份。

详细网络行为见 [代理与网络](../docs/05-proxy-networking.md)；
功能范围和未完成项见 [产品成熟化方案](../docs/project/PRODUCT_MATURITY.md)。

## 开发与构建

在 desktop 目录中，已有锁文件匹配的依赖可直接复用；首次安装用 npm ci。

~~~powershell
npm run dev                         # localhost:5273，仅前端开发
npm run app                         # Tauri 开发窗口
npm run app:build -- --bundles nsis   # Windows 当前用户安装包
~~~

打包前的 scripts/sidecar.mjs 自动构建并放置 fury-agent，
不需要手工往安装目录补复制 sidecar。产物：
target/release/bundle/nsis/Fury_0.7.2_x64-setup.exe（相对仓库根目录）。

前端开发模式使用 Vite 代理和开发用会话存储；正式原生模式的团队 Token 留在 Rust /
系统钥匙链，不进入页面。开发页成功不证明原生 IPC、系统代理或实际浏览器路径已通过。

## 验证

从仓库根目录执行。原生流程使用隔离 FURY_HOME、回环代理和供应商响应夹具；
先正常关闭其它 Fury 管理窗口，避免单实例冲突。

~~~powershell
cargo test -p fury-agent
cargo test -p fury-desktop
python tools/verify-proxy-source.py --agent target/release/fury-agent.exe --desktop target/release/fury-desktop.exe
~~~

真实供应商的来源 IP 白名单、额度和动态出口需要在用户自己的接口上另行观察；
本地夹具不代表真实供应商已验证。Windows 原生安装/加载/交互与 Linux、Firefox、
移动设备的交付分开验收，不以 Rust 编译成功替代实际平台测试。

签名、更新渠道和备份恢复仍按产品方案的 PM14 独立验收；
本地构建不等于已取得生产签名或上线自动更新。
