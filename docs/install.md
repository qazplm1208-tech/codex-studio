# Windows x64 安装版

从 [GitHub Releases](https://github.com/qazplm1208-tech/codex-studio/releases) 下载 `Codex-Studio-Setup-0.177.4-c4-x64.exe` 和同版本 `SHA256SUMS.txt`。

已有 c1、c2 或 c3 安装版可以直接覆盖升级。无需清空会话、登录信息或本地归档。更新后，旧会话在后续普通请求中会建立当前窗口使用的预览记录；不会补回已经消耗的用量。

## 安装前

- 需要 Windows x64、系统自带的 Windows PowerShell 5.1 和 .NET Framework 4.8。无需预装 Codex，也无需打开 Microsoft Store。
- 首次安装需联网下载约 820 MiB 的[官方 x64 MSIX](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)，可使用 Windows 系统代理。请预留至少 10 GB 可用空间；如果用户历史数据库较大，还需留出数据库快照和新增备份块的空间。覆盖安装前先退出旧版 Studio 和托盘程序，新版本通过检查前保留旧安装。
- 这是非官方安装器，当前发行文件没有代码签名。请从项目发布页获取文件，并在 PowerShell 中核对 SHA-256。摘要应与发布页和校验文件一致。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\Codex-Studio-Setup-0.177.4-c4-x64.exe'
```

## 安装和启动

1. 双击安装程序。默认安装到 `%LOCALAPPDATA%\Programs\Codex Studio`，只对当前用户生效。
2. 安装器从 [OpenAI 官方 Windows 部署渠道](https://learn.chatgpt.com/docs/enterprise/windows-deployment)获取最新原包，检查 Windows 发行签名、产品标识、发布者、架构和 SHA-256 分块校验表，再验证桌面程序与 Skydive 的 OpenAI 签名。不会安装 MSIX、读取本机商店版、改动其目录权限或注册服务。
3. 安装器核对固定引擎与专用服务文件，并以临时用户目录测试窗口能否连接 0.177.4。该步骤可能短暂显示原版窗口，不发送对话请求。如果失败会停止，保留已安装的版本。
4. 从开始菜单或桌面打开 **Codex Studio**。默认使用本机装配的原版窗口。安装目录另有自制窗口、Skydive、用量查询、接续任务、更新和备份及上一版回退入口。

安装器已包含 0.177.4 引擎、两套 Studio 服务、Electron 及运行依赖。**GitHub 发布内容不含 MSIX、OpenAI 桌面界面、Skydive 或用户数据。** 不需要另装 Node.js、Python、Rust 或 Git。模型、账号和特定桌面功能仍取决于上游服务与授权。

## 数据和更新

- 启动后默认沿用 `CODEX_HOME` 或当前用户的 `.codex`，与原版共用聊天、配置和登录状态。不同版本的历史库格式可能不同。重要数据请先备份，避免两边同时操作同一会话。安装和卸载程序不会迁移或清空聊天。
- 本版包含精简指令。部分模型级确认文字与官方默认值不同。请先了解[窗口、权限与用量](usage.md)。
- Studio 本身在启动时检查 GitHub 最新正式版。选择“下载并安装”后，核验文件大小和 SHA-256，再打开向导。选择“稍后”则照常启动。可将安装目录中 `live-compact.json` 的 `checkStudioUpdates` 设为 `false` 关闭此项。
- 官方界面采用另一条更新路径。后台检查原包的文件标记（ETag），发生变化才下载。下次启动时，新窗口必须通过签名、组件和固定引擎连接检查才能替换旧版。断网时仍可打开已经安装的 Studio。首次安装或覆盖安装必须联网核实最新版本。
- 通过验证的 MSIX 缓存在 `%LOCALAPPDATA%\CodexPinned-0.177.4\official-source`。再次安装时如果官方版本和摘要一致就复用缓存。压缩策略仍单独更新。
- 从 Windows 的“已安装的应用”或安装目录的 `Uninstall.exe` 卸载。保留用户的 `.codex` 与 `%LOCALAPPDATA%\CodexPinned-0.177.4` 数据。

## 升级备份和回退

**程序回退与数据备份分开处理。** 覆盖到不同版本时保留一套旧程序。同一版本重新安装不应丢掉此前保留的版本。首次全新安装没有旧版本可退。

- **升级前快照**：已有安装默认备份 `live-compact.json`、用户配置、会话索引、可用的会话/历史/记忆数据库，以及本地上下文归档和受保护的归档密钥。使用 SQLite 在线备份与一致性检查；已存在的相同内容块会复用，不重复复制整个聊天目录。不备份登录文件、整套插件、原始会话目录或附件，因此这不是全盘迁移备份。迁机和重要资料请另存原始文件与附件。
- **保存与核对**：按 1 MiB 分块、压缩和加密；备份密钥受当前 Windows 用户的 DPAPI 保护。普通安装默认保存在 `%LOCALAPPDATA%\CodexStudioBackups\managed-01774`，便携安装在程序上级目录的 `.studio-user-backups`。默认保留 3 份。关闭自动备份可将安装目录的 `live-compact.json` 中 `autoBackup` 设为 `false`。旧版文件没有此字段时默认开启。
- **核验和导出**：从“更新和备份”选择快照，只读校验或确认导出。导出结果是新的明文目录，含私有设置，请自行妥善保管；不会写回正在使用的数据库。不要公开快照、导出文件或密钥。
- **升级失败**：如果备份、原包校验或握手失败，安装器会在替换前停止。如果目录已经切换，但安装登记过程中发生可捕获的错误，则自动切回原程序。此机制不意味着任何断电情形下都能自动修复。
- **手动回退程序**：先完全退出 Studio，从开始菜单打开“回退上一版 Studio”或运行安装目录的 `StudioRollback.exe`。确认后会逐项核验旧程序，保留当前设置和共享的聊天记录，恢复上一版。旧程序有变化时拒绝切换。回退后如需重新升级，运行对应版本的安装器。卸载会移除仍可确认归属的旧程序，数据快照继续保留。

## 静默部署及独立验证

`/S` 为静默安装，`/NODESKTOP` 跳过桌面快捷方式。用 `/PORTABLE /D=D:\Apps\Codex Studio` 安装到单独目录，无注册表卸载项，不创建系统快捷方式。`/D=` 放在最后且不加引号，目标目录名必须是 `Codex Studio`。便携模式只隔离程序位置；启动后的聊天路径仍由 `CODEX_HOME` 决定。

## 安装失败时

请确认 Windows 系统代理和网络能够访问 `persistent.oaistatic.com`。若官方原包无法下载、签名不符或窗口与固定引擎不兼容，安装会停止并保留之前的程序。反馈时只需提供安装器版本、原包版本和错误代码，不要上传账号、聊天、原包或本地归档。
