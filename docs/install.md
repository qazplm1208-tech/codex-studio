# Windows x64 安装版

从 [GitHub Releases](https://github.com/qazplm1208-tech/codex-studio/releases) 下载 `Codex-Studio-Setup-0.177.4-c3-x64.exe` 和同版本 `SHA256SUMS.txt`。

已有 c1 或 c2 安装版可以直接覆盖升级。无需清空会话、登录信息或本地归档。更新后，旧会话在后续普通请求中会建立当前窗口使用的预览记录；不会补回已经消耗的用量。

## 安装前

- 需要 Windows x64、系统自带的 Windows PowerShell 5.1 和 .NET Framework 4.8。无需预装 Codex，也无需打开 Microsoft Store。
- 首次安装需联网下载约 820 MiB 的[官方 x64 MSIX](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)，可使用 Windows 系统代理。请预留至少 8 GB 可用空间。覆盖安装前先退出旧版 Studio 和托盘程序，新版本通过检查前保留旧安装。
- 这是非官方安装器，当前发行文件没有代码签名。请从项目发布页获取文件，并在 PowerShell 中核对 SHA-256。摘要应与发布页和校验文件一致。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\Codex-Studio-Setup-0.177.4-c3-x64.exe'
```

## 安装和启动

1. 双击安装程序。默认安装到 `%LOCALAPPDATA%\Programs\Codex Studio`，只对当前用户生效。
2. 安装器从 [OpenAI 官方 Windows 部署渠道](https://learn.chatgpt.com/docs/enterprise/windows-deployment)获取最新原包，检查 Windows 发行签名、产品标识、发布者、架构和 SHA-256 分块校验表，再验证桌面程序与 Skydive 的 OpenAI 签名。不会安装 MSIX、读取本机商店版、改动其目录权限或注册服务。
3. 安装器核对固定引擎与专用服务文件，并以临时用户目录测试窗口能否连接 0.177.4。该步骤可能短暂显示原版窗口，不发送对话请求。如果失败会停止，保留已安装的版本。
4. 从开始菜单或桌面打开 **Codex Studio**。默认使用本机装配的原版窗口。安装目录另有自制窗口和 Skydive 入口。

安装器已包含 0.177.4 引擎、两套 Studio 服务、Electron 及运行依赖。**GitHub 发布内容不含 MSIX、OpenAI 桌面界面、Skydive 或用户数据。** 不需要另装 Node.js、Python、Rust 或 Git。模型、账号和特定桌面功能仍取决于上游服务与授权。

## 数据和更新

- 启动后默认沿用 `CODEX_HOME` 或当前用户的 `.codex`，与原版共用聊天、配置和登录状态。不同版本的历史库格式可能不同。重要数据请先备份，避免两边同时操作同一会话。安装和卸载程序不会迁移或清空聊天。
- 本版包含精简指令。部分模型级确认文字与官方默认值不同。请先了解[窗口、权限与用量](usage.md)。
- Studio 本身在启动时检查 GitHub 最新正式版。选择“下载并安装”后，核验文件大小和 SHA-256，再打开向导。选择“稍后”则照常启动。可将安装目录中 `live-compact.json` 的 `checkStudioUpdates` 设为 `false` 关闭此项。
- 官方界面采用另一条更新路径。后台检查原包的文件标记（ETag），发生变化才下载。下次启动时，新窗口必须通过签名、组件和固定引擎连接检查才能替换旧版。断网时仍可打开已经安装的 Studio。首次安装或覆盖安装必须联网核实最新版本。
- 通过验证的 MSIX 缓存在 `%LOCALAPPDATA%\CodexPinned-0.177.4\official-source`。再次安装时如果官方版本和摘要一致就复用缓存。压缩策略仍单独更新。
- 从 Windows 的“已安装的应用”或安装目录的 `Uninstall.exe` 卸载。保留用户的 `.codex` 与 `%LOCALAPPDATA%\CodexPinned-0.177.4` 数据。

## 静默部署及独立验证

`/S` 为静默安装，`/NODESKTOP` 跳过桌面快捷方式。用 `/PORTABLE /D=D:\Apps\Codex Studio` 安装到单独目录，无注册表卸载项，不创建系统快捷方式。`/D=` 放在最后且不加引号，目标目录名必须是 `Codex Studio`。便携模式只隔离程序位置；启动后的聊天路径仍由 `CODEX_HOME` 决定。

## 安装失败时

请确认 Windows 系统代理和网络能够访问 `persistent.oaistatic.com`。若官方原包无法下载、签名不符或窗口与固定引擎不兼容，安装会停止并保留之前的程序。反馈时只需提供安装器版本、原包版本和错误代码，不要上传账号、聊天、原包或本地归档。
