# Windows 构建与验证

适用目标为 Windows x64。本项目将源码、构建树和运行目录分开。以下命令从仓库根目录执行，建议克隆到短路径。

## 1. 工具与本机材料

- PowerShell 7.4+、Git、Python 3.11+、Node.js 24 和 npm。
- Rust MSVC x64 工具链、Visual Studio 2022 C++ 构建工具、Windows SDK、CMake、.NET Framework 4.x 的 C# 编译器和 System.Speech。当前版本使用 Rust 1.99.1 构建过。建议从 x64 Developer PowerShell 启动 PowerShell 7。
- [OpenAI Codex 上游源码](https://github.com/openai/codex)，固定提交 `50c90d2e9294930c2a5ee77eb106498f1e2a096e`。
- 完整装配时需要下方列出的固定引擎、Electron 和联网获取的 OpenAI 官方原包。仓库不附带这些程序。

## 2. 准备源码

```powershell
git -c core.longpaths=true -c core.autocrlf=false clone --depth 1 --single-branch --branch rust-v0.177.4 https://github.com/openai/codex.git upstream
python scripts/prepare.py --upstream upstream --check
python scripts/prepare.py --upstream upstream
npm ci --prefix desktop/resources/app/compact --ignore-scripts --no-audit --no-fund
```

已有该版本的 Git 仓库时，可以传入它的路径，不需要重新克隆。脚本不会改它的工作树。生成的目录位于 `build/`，已有同名目录时停止，避免覆盖本地改动。可以用 `--variant official`、`custom` 或 `voice` 单独准备一组。只做 `--check` 时不生成构建树。

| 构建树 | 补丁顺序 |
| --- | --- |
| `build/official` | `01-live-compact` → `02-instructions` → `03-native` → `04-context-official` → `05-compact-prefix` → `06-request-diagnostics` → `07-checkpoint-import` → `08-local-studio-plugin` → `09-studio-full-access` |
| `build/custom` | `01-live-compact` → `02-instructions` → `04-context-custom` → `05-compact-prefix` → `06-request-diagnostics` → `07-checkpoint-import` |
| `build/voice` | 直接使用固定版上游库 |

两份 `04` 补丁互斥。两套服务在各自的 `04` 后应用同一份 [05 压缩前缀补丁](../patches/05-compact-prefix.patch)、[06 请求诊断](../patches/06-request-diagnostics.patch)和[07 本机续接](../patches/07-checkpoint-import.patch)。仅原版入口使用[08 本机应用插件目录](../patches/08-local-studio-plugin.patch)和[09 完全访问选项](../patches/09-studio-full-access.patch)。Rust 入口的路径依赖是相对于生成后的目录设计的，请勿在 `crates/` 中直接执行构建命令。输入源文件要改在 `crates/` 或 `patches/` 中，重新准备后才会反映到新构建树。

## 3. 编译

```powershell
.\scripts\build.ps1 -Jobs 3
```

C# 辅助程序写入 `build/helpers`。Rust 程序写入 `build/target/release`。只需 C# 时用 `-HelpersOnly`，已缓存 Cargo 依赖时可用 `-Offline`。构建脚本按四份锁文件编译，不修改正在运行的程序。

使用近期 MSVC 的发布构建可以额外加 `-ReleasePaths`，将 Rust 和原生依赖的诊断路径改成通用名称。它会在当前构建进程中设置编译器参数。发布前请核对最终文件不含本机构建目录。

## 4. 准备本机运行时

1. 使用 [Codex 0.177.4 的 Windows x64 发行包](https://github.com/openai/codex/releases/tag/rust-v0.177.4)。候选文件名、来源和原始摘要见 [runtime-sources.json](../scripts/runtime-sources.json)。解压后找到直接包含 `codex-package.json`、`bin`、`codex-path` 和 `codex-resources` 的目录，作为 `--engine`。如果缺少 `codex-windows-sandbox-service.exe`，可将同一版本的独立服务程序解压后用 `--service` 指定。
2. 准备 [Electron 45.4.1](https://github.com/electron/electron/releases/tag/v45.4.1) 的 Windows x64 分发目录。`--electron` 指向包含 `electron.exe`、`version`、`locales` 等文件的解压目录。
3. 装配时由 `OfficialDesktop.exe` 从 [OpenAI 官方直链](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)下载最新 x64 原包并验签。无需预装商店应用。已验证 `26.1218.6710.0`。如果新版与固定引擎不兼容，会保留当前安装，不转用其他本机程序。

下列路径是示例，请替换为本机实际位置：

```powershell
node scripts/package.cjs --engine "D:\sdk\codex-0.177.4" --electron "D:\sdk\electron-45.4.1"
```

默认输出为 `dist/Codex-0.177.4`。可另行传入 `--service`、`--out` 或 `--binaries`，后者指向四个 Rust 可执行文件所在的目录。脚本校验 [pin.json](../desktop/resources/app/pin.json) 中的引擎文件，创建独立运行目录，按本次编译结果生成两个服务摘要。输出位置必须尚不存在。失败时请检查提示，避免将半成品用于日常工作。

## 5. 验证和运行

```powershell
node --no-warnings tests/run.cjs
node --no-warnings tests/run.cjs --integration
```

自定义输出位置时，在测试前将 `$env:LC_RUN_ROOT` 设置为该位置的绝对路径。基础检查只需要 Node.js。集成测试需要完整装配；使用独立的临时项目、`CODEX_HOME` 和回环模型，结果来自合成请求。临时文件位于 `tests/.tmp/`。此目录及构建产物均由 Git 忽略。

### 请求前缀回归

`tests/compact-prefix.cjs` 通过真实 0.177.4 App Server 连接回环服务，比较相邻普通请求与 V2 压缩请求的模型、工具、格式、缓存参数及每个输入条目。覆盖上游对照、旧会话恢复、新会话、自定义指令、长输入、工具预览、手动压缩、轮中压缩、后台压缩和两个入口。普通请求应是压缩请求历史的完整前缀，压缩触发项只出现在末尾。测试还会回查原始工具结果。回环服务的用量是测试数据，不代表实际命中率。

```powershell
node --no-warnings tests/compact-prefix.cjs --history=stock --inline
node --no-warnings tests/compact-prefix.cjs --history=upgrade --inline --long
node --no-warnings tests/compact-prefix.cjs --history=upgrade --custom --background
```

在测试旧版本时附加 `--observe` 可查看首个差异位置，不输出正文。非默认的 `--history=first`、`catalog`、`cross` 需要本机已有历史模板测试材料，通过 `TEST_CATALOG` 指定对应的模型目录 JSON，通过 `TEST_BASE` 指定第一版精简文本。请勿将个人配置、历史或登录信息放入仓库。

完整测试通过后，可先用一个独立的数据目录启动：

```powershell
$env:CODEX_HOME = Join-Path $env:LOCALAPPDATA 'CodexStudio-Sandbox'
New-Item -ItemType Directory -Force -Path $env:CODEX_HOME | Out-Null
& '.\dist\Codex-0.177.4\desktop\Codex Studio.exe' --official
```

测试前退出之前的 Studio 副本，以免已运行的窗口接管新入口。日常配置和各入口说明见[使用与统计](usage.md)。

## 6. 生成独立的用户安装器

完成第 3 步编译及第 4 步运行时准备后，使用 NSIS 3 Unicode、7-Zip、Python 3.11+ 和 PowerShell 7。打包只读取固定引擎、Electron、已编译模块与源码清单。**不要将 MSIX、装配后的 app 目录或原包缓存提交或打进安装器**。生成安装器不需要官方窗口，联网试装时会从官方渠道获取它。

```powershell
.\installer\build.ps1 -Engine 'D:\sdk\codex-0.177.4' -Electron 'D:\sdk\electron-45.4.1' -MakeNSIS 'C:\Program Files (x86)\NSIS\makensis.exe'
```

输出位于 `dist/release/`。只发布安装器和 `SHA256SUMS.txt`。脚本会验证固定文件、编译安装辅助程序、生成安装包，并通过 7-Zip 独立解压校验每个载荷文件。不要公开中间目录。试装使用随机中文目录，不会覆盖现有安装：

```powershell
$version=(Get-Content -LiteralPath '.\desktop\resources\app\package.json' -Raw -Encoding UTF8 | ConvertFrom-Json).version
.\installer\smoke.ps1 -Installer ".\dist\release\Codex-Studio-Setup-$version-x64.exe" -Integration -Upgrade
```

### 原生插件验收

- 保留官方的两个界面归档和可执行程序。新增部分位于 [studio](../desktop/resources/app/studio)；[本机注册逻辑](../crates/native-rs/src/studio_app.rs)仅在专用桌面标准输入服务启用。用户禁用和插件管理策略继续有效。目录由程序自带，服务以子进程的标准输入输出通信，不监听本机端口。
- 源码装配和安装版分别由 `registry.cjs` 和安装器在程序安装目录写入本地启动清单。不要把生成的绝对路径、用户配置或原包提交进仓库。上游 CLI 和共享插件缓存均不需要修改。
- 在 [官方扩展规范](https://github.com/openai/mcp-extensions/blob/main/docs/spec.md)中，`openai/settings` 定义原生属性与操作按钮，`openai/ui` 声明入口。应用视图是随安装器发布的离线资源，采用 MCP Apps 交互和宿主主题。设置、报告等工具只对应用可见。

[完全访问测试](../tests/access-test.cjs)使用隔离的用户目录和回环服务，在新建、切换、恢复和分叉时核对实际批准设置。测试只执行一次输出固定文本的普通命令，不修改执行规则或强制校验。

### 路由与资源回归

- [应用入口测试](../tests/menu-test.cjs)通过真实标准输入连接检查 5 组 25 项设置、用量和路由双向查询、无额外模型调用及模型端工具隔离。
- [观测测试](../tests/route-signal.cjs)运行本机 HTTP 和 WebSocket 回环，分别验证一致、异名、缺失、冲突和复用连接。重连时只采用当前流的数据。不能将前次握手、回显或自报身份视作单条请求的证明。
- [判定与定时测试](../tests/route-state.cjs)使用模拟时钟和合成数据，覆盖停止、去重、次数上限、标识变化、缺测、同模型样本隔离和开销变化。[合成题测试](../tests/route-problems.cjs)用第二套算法独立验算。自动化测试套件不请求真实订阅。
- [用量索引](../tests/history-index-test.cjs)、[预览复核](../tests/preview-integrity.cjs)、[增量投影](../tests/tool-compact.cjs)与[启动时序](../tests/launch-test.cjs)均包含在回归套件。对超长单行和普通按行结果，两个引擎都要经过回环请求、归档回读、线程重开和压缩前缀检查。

要单独验收真实空闲回收，设好 `$env:LC_RUN_ROOT` 后在源码目录运行以下命令。该项实等约 186 秒，不纳入默认短套件。

```powershell
node --no-warnings tests/flow.cjs --delta --idle
```

### c7 回归

[预算校准与长间隔恢复](../tests/budget-test.cjs)、[缓存归因](../tests/cache-health.cjs)、[模拟额度窗口](../tests/quota-guard.cjs)和[内存门槛](../tests/memory-governor.cjs)都不调用线上模型。HTTP、WebSocket 测试还会发送一次可继续的中断事件，核对真实引擎能继续并只记一次。正式试装额外关闭校准、路由、诊断和计量，验证各自独立。

可单独运行 `pwsh -NoProfile -File tests/installer-cache.ps1`。它把官方原包助手与只在测试目录使用的入口一起编译，用两份合成小文件验证只读占用、有限重试、正常恢复、签名和完整性错误仍然阻止切换，以及无目录泄漏的阶段错误提示。不要把测试程序集装进发布包。

### 其他验收范围

基础测试包括压缩与未压缩历史的统一编号、双来源计数冲突、时间段筛选、异常与额度报告、GitHub 断网重试及已下载安装器的二次验证。集成测试另覆盖行级差异的逐字复原、真实引擎的缓存诊断、断点笔记导入后的重开和分页查询、SQLite 在线快照、加密增量复用与独立导出。

试装脚本要求 PowerShell 7.4+，使用独立的配置与 SQLite 路径。启用集成测试后通过固定应用服务核对插件列表、原版插件详情、应用专用工具、原生设置、可读资源和本地回环请求；另检查强度变化、关闭诊断和关闭统计。程序回退测试应另选全新便携目录，先安装上一正式版、修改两项试验偏好，再覆盖本版，确认两个服务更新、旧 CLI 和偏好保留、快照可核验；关闭试装窗口后回退并再次检查版本。不要在用户正式目录进行破坏性故障测试。

## 7. 让已安装的客户端收到更新提示

1. 将 [应用清单](../desktop/resources/app/package.json) 中的 `version` 递增，例如从 `0.177.4-c7` 改为 `0.177.4-c8`。启动器、安装向导、安装记录和文件名均读取该版本；不要改固定引擎清单。同步插件清单的版本、后台计数器构建标识、README 和安装文档的下载链接。
2. 完成打包、独立解压校验和试装后，推送源码。以该提交创建正式 Release，例如 `v0.177.4-c8`。先在草稿中上传 `Codex-Studio-Setup-0.177.4-c8-x64.exe` 与 `SHA256SUMS.txt`，核对 GitHub 返回的文件大小和 SHA-256，再发布为最新正式版。
3. 仅推送代码、标签、草稿或预发布版不会触发安装提示。旧版启动器只接收此仓库更新的正式版，且必须同时满足预期文件名、下载来源、大小和摘要要求。
