# Windows x64 构建与验收

下面在仓库根目录执行。建议用短路径，只向新目录输出。正式构建不需要已经安装的 Studio，不依赖 Python、npm、Electron、C# 编译器或 NSIS。

## 工具和输入

- Git、Rust 的 x86_64-pc-windows-msvc 工具链、Visual Studio 2022 C++ 构建工具、Windows SDK（含 rc.exe）及 CMake。本版用 Rust 1.99.1 验收。
- 进入 x64 Developer PowerShell，确保 `cargo.exe`、`rustc.exe`、`cl.exe`、`link.exe`、`rc.exe` 可用。单独打包需要支持 ZIP 中 Zstandard 条目的 7-Zip，验收用 26.03 x64。
- [Codex 源码](https://github.com/openai/codex/tree/50c90d2e9294930c2a5ee77eb106498f1e2a096e) 固定在 `50c90d2e9294930c2a5ee77eb106498f1e2a096e`。
- 从 [OpenAI 0.177.4 的 GitHub 发行页](https://github.com/openai/codex/releases/tag/rust-v0.177.4) 下载 `codex-npm-win32-x64-0.177.4.tgz` 和 `codex-windows-sandbox-service-x86_64-pc-windows-msvc.exe`，放在同一目录，例如 `D:\sdk\codex-0.177.4`。来源与 SHA-256 见[输入清单](../scripts/runtime-sources.json)。
- 首次构建由 Cargo 按锁文件解析依赖。依赖已备齐时，在 Cargo 子命令及 StudioBuild 的参数里分别加 `--offline`。构建过程中不获取闭源窗口；试装时才需联网核对官方 MSIX。

## 准备源码与固定文件

```powershell
$repo = (Get-Location).Path
$sdk = 'D:\sdk\codex-0.177.4'
$env:CARGO_TARGET_DIR = Join-Path $repo 'build\tools-target'
git -c core.longpaths=true -c core.autocrlf=false clone --depth 1 --single-branch --branch rust-v0.177.4 https://github.com/openai/codex.git upstream
cargo build --release --locked --jobs 2 --manifest-path .\crates\prepare-rs\Cargo.toml
$prepare = Join-Path $env:CARGO_TARGET_DIR 'release\StudioPrepare.exe'
& $prepare --root $repo --upstream .\upstream --check
& $prepare --root $repo --upstream .\upstream
& $prepare --root $repo --upstream .\upstream --check --verify-built
& $prepare --root $repo --engine-source "$sdk\codex-npm-win32-x64-0.177.4.tgz" --service "$sdk\codex-windows-sandbox-service-x86_64-pc-windows-msvc.exe" --engine-output .\build\engine
```

每一步都应以 0 退出。已有固定提交的本地 Git 仓库时，跳过克隆并把 `--upstream` 改为对应目录。准备器从固定对象导出三份独立构建树，不改上游工作区。`--check` 检查补丁的正反向回放；`--verify-built` 还会把受影响文件与已有构建树比对。`--variant official`、`custom`、`voice` 可分别准备；已有同名目标时不会直接覆盖。

**为什么优先用官方 npm 压缩包？** 固定清单以其中的 45 份文件和独立沙箱服务为准，不会启动 npm。另一个官方 `codex-package-x86_64-pc-windows-msvc.tar.gz` 中的 `codex-package.json` 含额外入口且换行不同，不能用它替换原件。若使用后者作为主来源，必须同时提供补充包：

```powershell
& $prepare --root $repo --engine-source "$sdk\codex-package-x86_64-pc-windows-msvc.tar.gz" --supplement "$sdk\codex-npm-win32-x64-0.177.4.tgz" --service "$sdk\codex-windows-sandbox-service-x86_64-pc-windows-msvc.exe" --engine-output .\build\engine-mixed
```

该路径只从独立包取 44 个合格文件，用已校验的 npm 压缩包补回 1 个元数据文件，再加入服务。也可以把旧版已解压的固定引擎目录作为 `--engine-source`。无论来源如何，46 份输出都必须逐项符合 [pin.json](../desktop/resources/app/pin.json)，不会引入旧版定制服务、未列出的程序或闭源组件。

## 编译、装配与独立复核

```powershell
cargo build --release --locked --jobs 2 --manifest-path .\crates\build-rs\Cargo.toml
$builder = Join-Path $env:CARGO_TARGET_DIR 'release\StudioBuild.exe'
$native = Join-Path $repo 'build\runtime-target'
$bin = Join-Path $repo 'build\binaries'
$engine = Join-Path $repo 'build\engine'
$stage = Join-Path $repo 'build\release-c8\stage'
$release = Join-Path $repo 'build\release-c8\published'
$seven = 'C:\Program Files\7-Zip\7z.exe'
& $builder package --root $repo --runtime-target $native --binaries $bin --jobs 2 --engine $engine --stage $stage --output $release --sevenzip $seven
```

- `build` 只编译，接受 `--root`、`--runtime-target`、`--binaries`、`--jobs`；`package` 默认先完成同样的编译。`--dry-run` 仅打印计划。
- 四个依赖较多的上游入口共用 `build\target`，其他 Rust 程序用独立目录。原生模块用 Cargo 锁文件、路径重映射和 Windows SDK 资源。只改桌面模块并确认既有上游树一致时，可加 `--skip-engines`；已有整套已验收的平铺程序，可在打包时改用 `--reuse-binaries`。两个选项不能同时使用。
- `StudioPackage.exe` 按白名单收集文件。第一轮不绑定安装清单，生成正式载荷中的官方原包助手。第二轮把清单摘要编入安装助手，再把助手及清单摘要编入原生安装引导器。
- 编排器为引导器追加标准 ZIP 数据（Zstandard 压缩），再通过 7-Zip 测试、独立展开、核对文件集合和完整摘要。打包时还会检查本机编译的程序是否残留构建用户的普通路径或 Windows 短路径，分别查找窄字符与 UTF-16。只在核验通过后生成 `Codex-Studio-Setup-0.177.4-c8-x64.exe` 及 `SHA256SUMS.txt`。旧版 7-Zip 若不支持该 ZIP 方法，请更新验收工具；最终用户无需安装 7-Zip。

手动重复校验，不改变当前安装：

```powershell
$installer = Join-Path $release 'Codex-Studio-Setup-0.177.4-c8-x64.exe'
& "$bin\StudioPackage.exe" verify --root $repo --stage $stage --installer $installer --sevenzip $seven
$check = Start-Process -FilePath $installer -ArgumentList '/VERIFY' -WindowStyle Hidden -Wait -PassThru
$check.ExitCode
Get-FileHash -LiteralPath $installer -Algorithm SHA256
```

## 测试

Rust 用例覆盖归档、指标、配额、窗口、语音、安装、下载、备份和升级。以下不包含标为 ignored 的真机、实包或需要 c7 样本的用例：

```powershell
$env:CARGO_TARGET_DIR = $native
$modules = 'archive-rs','audio-rs','bootstrap-rs','build-rs','desktop-rs','package-rs','prepare-rs','release-rs','setup-rs','storage-rs','studio-rs'
foreach ($module in $modules) {
    cargo test --release --locked --jobs 2 --manifest-path ".\crates\$module\Cargo.toml"
    if ($LASTEXITCODE) { throw "模块测试失败：$module" }
}
```

外部测试驱动使用 PowerShell 7.4+ 和 Node.js 24，均不装进产品。试装使用新建的便携目录、临时配置和独立数据库。不要将 `LC_RUN_ROOT` 或 `STUDIO_QA_PORTABLE_ROOT` 指向日常使用的安装目录。用例需要联网核对官方包时，会把已有缓存复制到隔离目录并重新验证。

```powershell
$scratch = (New-Item -ItemType Directory -Path '.\build\accept-c8').FullName
.\tests\rust-install.ps1 -Mode smoke -Installer $installer -Scratch $scratch
# 仅使用上一条命令打印的 TrialRoot 完整路径。
$env:LC_RUN_ROOT = 'D:\示例\rolltest-012345abcdef\Codex Studio'
$env:STUDIO_QA_PORTABLE_ROOT = $env:LC_RUN_ROOT
$env:STUDIO_QA_RUNTIME_EXE = Join-Path $env:LC_RUN_ROOT 'desktop\resources\app\StudioRuntime.exe'
node --no-warnings .\tests\run.cjs --integration --stress --long-idle
cargo test --release --locked --manifest-path .\crates\setup-rs\Cargo.toml -- --ignored --nocapture mcp_updates
cargo test --release --locked --manifest-path .\crates\setup-rs\Cargo.toml -- --ignored --nocapture portable_official_update
cargo test --release --locked --manifest-path .\crates\storage-rs\Cargo.toml -- --ignored --nocapture real_service_import
cargo test --release --locked --manifest-path .\crates\bootstrap-rs\Cargo.toml -- --ignored --nocapture native_wizard
```

- 原版菜单测试通过 0.177.4 应用服务核对插件注册、禁用、设置、MCP Apps 资源、受限工具可见性和一轮模拟响应。它不等同于使用线上账号验收。订阅抽测使用单独编译的本地夹具。
- 历史与投影测试覆盖普通请求、前台压缩、后台压缩、升级历史、长单行差异、按需回读、并发建库、写锁和事务恢复。保留 `--long-idle` 时会实际等待归档进程闲置退出。
- 兼容性和性能对照另需一份已验收的 c7 副本，保留 c7 原来的 Electron 和测试依赖。设置 `LC_PREVIOUS_ROOT`、`STUDIO_STORAGE_C7` 指向其根目录，使用 `node --no-warnings tests/rust-archive-bench.cjs` 和 `cargo test --locked --manifest-path crates/studio-rs/Cargo.toml --test performance -- --ignored --nocapture paired_offline`。基准使用合成记录，区分首次查询、短时间重复查询、工作集和 CPU，不能反映模型生成速率。
- 使用 `node --no-warnings tests/turn-bench.cjs` 对照两版应用服务。设置 `STUDIO_BENCH_ROUNDS` 可控制交替轮数。每组在独立空目录发送 21 轮预热后的文本请求、15 轮双工具请求，另计首次文本和首次工具轮；每次读取均使用同样的 23,280 字节合成文本，核对 SSE 首段、工具次数和重复预览。所有请求只到回环地址。
- 旧版覆盖与真实回退：`.\tests\rust-install.ps1 -Mode rollback -Installer $installer -Previous <原 c6 或 c7 正式安装程序> -Scratch $scratch`。之前的安装程序可能重新联网获取完整 MSIX。
- 检查完毕后，`.\tests\rust-install.ps1 -Mode cleanup -TrialRoot $env:LC_RUN_ROOT -Scratch $scratch` 只卸载已登记的这份测试副本，保留外来文件和测试日志。

## 发布约定

固定引擎仍是 0.177.4。更新 Studio 版号时同步修改应用与插件清单、运行时和引导器的 Cargo 版本及相应锁文件、资源版本、补丁中的计数构建标识、文档和测试。重新准备并校验受影响的构建树后再出包；不能只重命名安装器。

发布使用 `v0.177.4-cN` 正式标签、同版 x64 安装程序和摘要文件。更新器只接受本仓库满足名称、版本、状态、大小和 SHA-256 要求的 GitHub 正式附件。仓库与附件均不应包含私有配置、真实计数、会话、工具归档、凭据或官方闭源界面文件。
