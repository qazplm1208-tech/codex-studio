# Windows x64 安装版

从 [GitHub Releases](https://github.com/qazplm1208-tech/codex-studio/releases) 下载 `Codex-Studio-Setup-0.177.4-c1-x64.exe` 和同版本 `SHA256SUMS.txt`。

## 安装前

- 需要 Windows x64、系统自带的 Windows PowerShell 5.1、.NET Framework 4.8 和当前用户已安装的 Microsoft Store 版 OpenAI Codex。包名为 `OpenAI.Codex`。仅有命令行版、网页端或非商店的同名程序不能作为来源。
- 请为安装和解压过程预留至少 6 GB 可用空间。覆盖安装会保留旧目录直到切换完成。请先退出已安装的 Codex Studio 副本及其托盘程序。
- 这是非官方安装器，当前发行文件没有代码签名。请从项目发布页获取文件，并在 PowerShell 中核对 SHA-256。摘要应与发布页和校验文件一致。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath '.\Codex-Studio-Setup-0.177.4-c1-x64.exe'
```

## 安装和启动

1. 双击安装程序。默认安装到 `%LOCALAPPDATA%\Programs\Codex Studio`，只对当前用户生效。
2. 安装器核验本机商店包身份、平台、状态与 OpenAI 发布者签名。从该安装目录复制桌面程序、界面资源、Skydive 等文件，跳过需要固定的引擎文件。不会更改原版安装目录、权限或 Windows 服务。
3. 安装器核对固定引擎与专用服务文件，并以临时用户目录测试窗口能否连接 0.177.4。该步骤可能短暂显示原版窗口，不发送对话请求。如果失败会停止，保留已安装的版本。
4. 从开始菜单或桌面打开 **Codex Studio**。默认使用本机装配的原版窗口。安装目录另有自制窗口和 Skydive 入口。

安装器已包含 0.177.4 引擎、两套 Studio 服务、Electron 运行时及配套依赖。**不分发 OpenAI 商店版桌面程序、界面包、Skydive 或用户数据。** 安装时不从第三方下载这些文件。无需另装 Node.js、Python、Rust 或 Git 才能使用已打包的桌面入口。模型和账号功能仍需要相应的服务和授权。

## 数据和更新

- 启动后默认沿用 `CODEX_HOME` 或当前用户的 `.codex`，与原版共用聊天、配置和登录状态。不同版本的历史库格式可能不同。重要数据请先备份，避免两边同时操作同一会话。安装和卸载程序不会迁移或清空聊天。
- 本版包含精简指令。部分模型级确认文字与官方默认值不同。请先了解[窗口、权限与用量](usage.md)。
- 桌面同步只更新符合清单和连接检查的商店界面组件。引擎保持 0.177.4。压缩策略单独更新。Studio 在启动时检查 GitHub Release，有新版会提示。只有选择“下载并安装”才获取文件并校验 SHA-256，再打开安装向导。选择“稍后”可以照常启动。在安装目录的 `live-compact.json` 中将 `checkStudioUpdates` 设为 `false` 可关闭此项。
- 从 Windows 的“已安装的应用”或安装目录的 `Uninstall.exe` 卸载。保留用户的 `.codex` 与 `%LOCALAPPDATA%\CodexPinned-0.177.4` 数据。

## 静默部署及独立验证

`/S` 为静默安装，`/NODESKTOP` 跳过桌面快捷方式。用 `/PORTABLE /D=D:\Apps\Codex Studio` 安装到单独目录，无注册表卸载项，不创建系统快捷方式。`/D=` 放在最后且不加引号，目标目录名必须是 `Codex Studio`。便携模式只隔离程序位置；启动后的聊天路径仍由 `CODEX_HOME` 决定。

## 安装失败时

可以运行 `Get-AppxPackage -Name OpenAI.Codex` 查看当前账户的商店版状态。若窗口与固定引擎无法连接，请保留原版并报告商店包版本、安装器版本及错误代码。无需上传账号、聊天或本地归档。
