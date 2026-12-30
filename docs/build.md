# Windows x64 构建与验收

下面在仓库根目录执行。建议用短路径，只向新目录输出。正式构建不需要已经安装的 Studio，不依赖 Python、npm、Electron、C# 编译器或 NSIS。

当前源码对应正式版 0.177.4-c26。以下命令供本地构建、校验和回归使用。官方原包在安装时另行核验，不随仓库和安装器分发。自行构建的文件应按本次生成的 `SHA256SUMS.txt` 校验。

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
$stage = Join-Path $repo 'build\release-c26\stage'
$release = Join-Path $repo 'build\release-c26\published'
$seven = 'C:\Program Files\7-Zip\7z.exe'
& $builder package --root $repo --runtime-target $native --binaries $bin --jobs 2 --engine $engine --stage $stage --output $release --sevenzip $seven
```

- `build` 只编译，接受 `--root`、`--runtime-target`、`--binaries`、`--jobs`；`package` 默认先完成同样的编译。`--dry-run` 仅打印计划。
- 四个依赖较多的上游入口共用 `build\target`，其他 Rust 程序用独立目录。原生模块用 Cargo 锁文件、路径重映射和 Windows SDK 资源。只改桌面模块并确认既有上游树一致时，可加 `--skip-engines`；已有整套已验收的平铺程序，可在打包时改用 `--reuse-binaries`。两个选项不能同时使用。
- `StudioPackage.exe` 按白名单收集文件。第一轮不绑定安装清单，生成正式载荷中的官方原包助手。第二轮把清单摘要编入安装助手，再把助手及清单摘要编入原生安装引导器。
- 编排器为引导器追加标准 ZIP 数据（Zstandard 压缩），再通过 7-Zip 测试、独立展开、核对文件集合和完整摘要。打包时还会检查本机编译的程序是否残留构建用户的普通路径或 Windows 短路径，分别查找窄字符与 UTF-16。只在核验通过后生成 `Codex-Studio-Setup-0.177.4-c26-x64.exe` 及 `SHA256SUMS.txt`。旧版 7-Zip 若不支持该 ZIP 方法，请更新验收工具；最终用户无需安装 7-Zip。

手动重复校验，不改变当前安装：

```powershell
$installer = Join-Path $release 'Codex-Studio-Setup-0.177.4-c26-x64.exe'
& "$bin\StudioPackage.exe" verify --root $repo --stage $stage --installer $installer --sevenzip $seven
$check = Start-Process -FilePath $installer -ArgumentList '/VERIFY' -WindowStyle Hidden -Wait -PassThru
$check.ExitCode
Get-FileHash -LiteralPath $installer -Algorithm SHA256
```

## 测试

Rust 用例覆盖归档、指标、配额、窗口、语音、安装、下载、备份和升级。以下不包含标为 ignored 的真机、实包或需要旧版样本的用例：

```powershell
$env:CARGO_TARGET_DIR = $native
$modules = 'archive-rs','audio-rs','bootstrap-rs','build-rs','desktop-rs','package-rs','prepare-rs','release-rs','setup-rs','storage-rs','studio-rs'
foreach ($module in $modules) {
    cargo test --release --locked --jobs 2 --manifest-path ".\crates\$module\Cargo.toml"
    if ($LASTEXITCODE) { throw "模块测试失败：$module" }
}
```

外部测试驱动使用 PowerShell 7.4+ 和 Node.js 24，均不装进产品。试装使用新建的便携目录、临时配置和独立数据库。不要将 `LC_RUN_ROOT` 或 `STUDIO_QA_PORTABLE_ROOT` 指向日常使用的安装目录。使用 `-OfficialSource <独立目录>` 可复用预先下载的官方 `ChatGPT-x64.msix`。脚本不读取日常安装的缓存，安装器仍会联网核对并验签。

```powershell
$scratch = (New-Item -ItemType Directory -Path '.\build\accept-c26').FullName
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

- `node --no-warnings tests/cache-step.cjs` 驱动本机回环 HTTP；加 `--ws` 核对 WebSocket 增量帧，加 `--custom` 改验兼容服务。使用空白配置和一次性合成工具，不请求线上模型。对照组 `--baseline` 用于上一版程序。检查出站请求的模型、推理字段、服务档、缓存键、既有输入前缀、工具结果次数和轮次归属；这不代表服务端命中率。
- 原版菜单测试通过 0.177.4 应用服务核对不再注册 Studio 插件、保留其他用户插件、设置与受限工具可见性。导航测试使用 `node --test tests/sidebar-navigation.cjs`，分项回退另用 `node --no-warnings tests/rust-revisions.cjs` 检查启动器与运行时的恢复路径。它不等同于使用线上账号验收。订阅抽测使用单独编译的本地夹具。
- 历史与投影测试覆盖普通请求、前台压缩、后台压缩、升级历史、长单行差异、按需回读、并发建库、写锁和事务恢复。保留 `--long-idle` 时会实际等待归档进程闲置退出。
- 兼容性和性能对照另需一份已验收的 c7 副本，保留 c7 原来的 Electron 和测试依赖。设置 `LC_PREVIOUS_ROOT`、`STUDIO_STORAGE_C7` 指向其根目录，使用 `node --no-warnings tests/rust-archive-bench.cjs` 和 `cargo test --locked --manifest-path crates/studio-rs/Cargo.toml --test performance -- --ignored --nocapture paired_offline`。基准使用合成记录，区分首次查询、短时间重复查询、工作集和 CPU，不能反映模型生成速率。
- 使用 `node --no-warnings tests/turn-bench.cjs` 对照两版应用服务。设置 `STUDIO_BENCH_ROUNDS` 可控制交替轮数。每组在独立空目录发送 21 轮预热后的文本请求、15 轮双工具请求，另计首次文本和首次工具轮；每次读取均使用同样的 23,280 字节合成文本，核对 SSE 首段、工具次数和重复预览。所有请求只到回环地址。
- 旧版覆盖与真实回退：`.\tests\rust-install.ps1 -Mode rollback -Installer $installer -Previous <已核验的 c6 至 c18、c20 至 c25 安装程序> -Scratch $scratch`。之前的安装程序可能重新联网获取完整 MSIX。
- 检查完毕后，`.\tests\rust-install.ps1 -Mode cleanup -TrialRoot $env:LC_RUN_ROOT -Scratch $scratch` 只卸载已登记的这份测试副本，保留外来文件和测试日志。

### c13 独立更新与退出等待

在已配置 Rust、MSVC 和离线依赖的构建终端运行。`$previous` 指向已发行的旧版安装器，脚本会按文件名和内置 SHA-256 核对身份。

```powershell
.\tests\rust-install.ps1 -Mode rollback -ExerciseExit -Installer $installer -Previous $previous -Scratch $scratch
```

测试只操作新建并登记的便携副本。它在另一个不可见的 Windows 桌面运行旧版客户端和新版向导。第一次确认后，在等待退出时取消，核对旧版和客户端未受影响；第二次在等待时结束测试客户端的专用进程组，核对向导自动装完。随后检查快捷方式、原配置、固定引擎与备份，执行真实回退并卸载样本。测试桌面不切换到前台，不使用日常窗口。启动器与本机操作间的抢占、取消和中断恢复由 `studio-rs` 的 `update_bridge` 单测覆盖。

### c26 独立补丁审查、纠正与权限转交

在同一隔离试装上执行下列回归。加 `--custom` 走备用服务，`--code` 走代码工具入口。样本仅含合成任务与本地回环，不能拿真实配置做试验。

- `tests/review-opt-in.cjs` 覆盖缺省、旧配置、错误类型、单独打开或同时打开 B31/B32 与按会话选择的组合。直接实现下不产生审查，不创建审查偏好。
- `tests/review-context.cjs` 检查公开简报的来源与容量、同轮补充、保留实际差异、切换会话与目录时的隔离。
- `tests/review-appeal.cjs` 核对补丁退回、主代理附理由申请、实际原件、独立重审、建议回传和错误结构拒绝。
- `tests/review-flow.cjs` 核对提案、补丁和审查模型的连续性，普通读取和计划不再触发单独的审批。旧用量按原格式读取。
- `tests/review-human.cjs` 在真实引擎上验证可选的自动审批转交用户、拒绝、取消、失败和切回直接档。只允许一次性合成文件的固定读取。
- `node --test tests/review-rail.cjs tests/sidebar-thread-review.cjs` 核对右侧审查栏和可信菜单的组件交互；`crates/studio-rs` 单测核对纠正、写前等待、一次性确认与跨会话隔离。

### c24 工具列表增量更新

补丁 `57-studio-incremental-tools.patch` 复用 0.177.4 的工具状态快照和增补、撤回消息。Studio 只在 Responses Lite、顶层增量和 Code Mode Only 同时可用，且没有显式配置或上游覆盖时补足默认值。快照延用原有字段，不保存另一份工具正文。

- `node --no-warnings tests/tool-catalog.cjs` 比对 B30 开关、显式设置、档位切换、评价工具、主连接和连续两次压缩。加 `--code` 走代码入口；加 `--custom` 走备用引擎。
- `node --no-warnings tests/tool-catalog-mcp.cjs` 启动本机无网络的 MCP 样本，按真实工具列表变化通知测试新增、同名改签名、撤回、恢复和按需发现。加 `--large` 可用 100 个工具的目录复测。默认在已准备源码的 `build/official/cx/codex-rs/models-manager/models.json` 中取模型条目；其他源码布局可设 `CODEX_STUDIO_QA_CATALOG` 指向同版清单。
- `tests/run.cjs --integration --stress` 包含以上测试。仅使用隔离目录和回环模型，比较实际传输量及调用结果，不用模拟响应中的缓存数字推算费用。

### 工具评价和审查协议

官方和备用服务都从同一个固定版本按独立清单重放补丁。构建时保留标准目录布局；两个引擎还会从 `crates/studio-rs/src/feedback/review_store.rs` 、`crates/studio-rs/src/review_gate.rs` 和 `crates/studio-rs/src/review_rail.rs` 编入与宿主共用的协议，不能只复制派生的 core 目录单独构建。

- 在本机试装目标设置好 `LC_RUN_ROOT`、`LC_RUNTIME_EXE` 后运行完整集成测试。合成仓库用独立 HOME、空模板和回环模型；每次对比文件、索引及 HEAD，不用“请求被拒”一条文字代替磁盘检查。
- B27、B28 的本地审批已取消，历史测试保留作版本对照。当前版本通过 `tests/access-default.cjs`、`tests/thread-review-progress.cjs` 验证命令只走原版权限逻辑。
- `thread-review*.cjs` 实际驱动两种服务的审查和问答协议，检查未批准、状态变化、取消、范围边界和前缀隔离。固定模拟意见只验证引擎如何处理结论，不代表线上模型的判断准确率。
- `tool-reviews.cjs`、`review-usage.cjs` 和反馈模块测试分别核验真实调用、匿名汇总和人工确认。站点提交使用模拟收件，不把样本投给真实用户收件箱。
- 调用 `background::tests::quiet_web_loop` 时将 `LC_RUNTIME_EXE` 设为隔离安装中 `desktop/resources/app/StudioRuntime.exe` 的绝对路径。仅单元测试用这个路径启动真实的目录保护程序，不改变正式版选取路径的方式。

### c22 设置、连续读取与独立网页收尾

先在隔离安装上设置 `LC_RUN_ROOT`。整套集成会运行下列用例，也可在仓库根目录分开执行：

```powershell
node --test tests/revision-filter.cjs
node --no-warnings tests/background-profiles.cjs
node --no-warnings tests/archive-pressure.cjs
node --no-warnings tests/visible-overlap.cjs
node --no-warnings tests/read-pages-bench.cjs
node --no-warnings tests/read-pages-long.cjs
node --no-warnings tests/overlap-wire.cjs
node --no-warnings tests/overlap-wire.cjs --custom
node --no-warnings tests/windows-read-encoding.cjs
node --no-warnings tests/windows-read-encoding.cjs --custom
```

网页验收只中断试验槽中刚启动的宿主。分别检查正常关闭、异常断开、另一个活动会话、伪造目录、链接和持续占用。翻页测试核对实际送出的工具结果及已发送前缀，按来源行号逐份还原，不把回环用量当成真实账单。中文输出验收同时检查受限 PowerShell 和原生 UTF-8 路径；只有确实复现中文代码页损失时才统计校正效果。

源码基准从本仓库选 12 份 Rust 文件，各读 8 页、每页 80 行，分别设置相邻页重叠 0、20、40 行。可用 `--reverse` 反转开关测试顺序。六组对照共用一个独立程序，各自使用全新的数据库，完成一组即回收一组。每个缩写都按调用号回读，用完整摘要检查还原内容。输出的 `bytes` 仅计算首次送出结果，不含历史重放；`stored` 是新增加密载荷的字节数，不是整个数据库的物理占用。

如果构建和跨版本试装同属本轮私有目录，可在 `-Mode rollback` 下显式加 `-ReuseHostBuild`。该目录使用 `build\c26-<8 位小写十六进制>`，其中 `.owner` 是本次生成的 32 位无分隔符 GUID，前八位与目录后缀一致。宿主 Cargo 目标是其下已有的 `host`，试装放在同级的 `i-local`。只复用当前 `CARGO_TARGET_DIR` 中已经存在的本轮宿主编译结果；目录或参数不符会中止。普通试装不需要这个选项。

### c21 项目内工作与收尾

在已核验的临时安装上运行，`LC_RUN_ROOT` 不得指向日常窗口。先检查 [工作区原文](../prompts/workspace.en.md)、[子代理提醒](../prompts/agent-workspace.en.md) 和两套服务编入的 [补丁](../patches/38-workspace-hygiene.patch) 是否一致。然后核对普通与独立派生请求、全量继承、其他模型、自定义文本、前缀及压缩恢复：

```powershell
node tests/workspace-contract.cjs
node --test tests/trial-scope-test.cjs
node tests/installer-scratch.cjs
node tests/workspace-hygiene.cjs
node tests/workspace-hygiene.cjs --custom
node tests/worker-reports.cjs
node tests/worker-reports.cjs --custom
```

测试脚本的清理不依赖模型或 B21。每次只在 `tests/.tmp` 创建独占子目录；独立运行的用例自行收尾，整套回归还会在子进程退出或超时后复核目录身份并清理。不会扫描清除其他批次。需要保留排障材料时，运行前为该进程设置 `STUDIO_KEEP_TEST_FIXTURES=1`。单独运行 `rust-install.ps1 -Mode smoke` 会留下明确报告的试装目录，供后面的验收使用；结束后执行上文对应的 `cleanup`。提供 `-OfficialSource` 时，从该目录复制的原包缓存只在与保留原件一致时回收，失败退出也会核对。

### c20 阶段收益、回读与工具分类

使用上文的隔离安装根目录。以下测试只用合成数据；两端分别指原版界面的本机服务与备用服务，不是两家模型供应商。

```powershell
node --test tests/compact-upstream.cjs
node --no-warnings tests/usage-phase.cjs
node --no-warnings tests/compact-switches.cjs
node --no-warnings tests/compact-semantics.cjs
node --no-warnings tests/phase-to-report.cjs
node --no-warnings tests/phase-to-report.cjs --custom
node --no-warnings tests/stage-bundled.cjs
node --no-warnings tests/stage-bundled.cjs --custom
node --no-warnings tests/compact-chain.cjs
node --no-warnings tests/compact-chain.cjs --custom
```

- `compact-upstream` 只测固定元数据。实际核对运行 `node scripts/check-compact.cjs`，从初始移植提交回看加 `--since-port`。不要把网络失败当成无差异。
- `compact-switches` 让独立的设置进程与常驻归档进程共用一份临时配置，交错开关 B14–B20，再重启归档，核对原件、证据别名与旧偏好。
- `compact-semantics` 比较真实读取、同名动态工具、混合与失败操作，验证原生压缩完成和取消两条路径。旧版动态 `read_file` 夹具只验证兼容路径；不能用同名工具替代 B17 的实际执行验证。
- `phase-to-report` 运行 `stage-economics` 的本地回环。把原生服务同一批响应的实际计量行交给 StudioRuntime，逐项核对估算、配对与缓存页。模型用量由回环确定，能验证计量逻辑，不能推算订阅账单。
- `stage-bundled` 在相同输入和用量读数下，比较单发交接、计划附带交接、代码模式同批真实读取与失败操作。只有执行证据足够时，才不重复估入一次完整的请求成本。
- `compact-chain` 用超过 300 万字节的实际入站请求连续触发三次原生压缩，每次核对全部既有输入项和指令，最后逐一回查三份旧证据。完整模式加 `--stress` 会同时执行两端。相同前缀是一项本机可验条件，不等同于服务端实际命中。
- 可选：设置 `STUDIO_C19_ROOT` 指向已核验的 c19 独立试用目录后运行 `node --no-warnings tests/archive-c19.cjs`。两版只复制归档程序，在临时数据库交替读写，逐字核对三份原件，并比较超长行首命中的页数和实际回执字节。完整验收会在提供此路径时一并执行。

### 官方窗口换版时复核内置网页

先用 `OfficialDesktop.exe inspect` 与隔离试装核验两版官方原包。将 `STUDIO_IAB_OLD_APP` 和 `STUDIO_IAB_NEW_APP` 分别指向含有 `studio-version.json` 的旧、新隔离安装的 `app` 目录，再将 `STUDIO_IAB_ENGINE_TARGET` 指向包含两套服务依赖的 Cargo 构建目录，如 `build\target\release`。保持本次构建所用的 `CARGO_HOME`。用 `node --no-warnings tests/quiet-identity.cjs` 比较原版、备用两端的已核验组合和错配拒绝行为。显式指定的输入缺失时验证失败。只跑源码身份测试不能替代两份实际组件的核对。

身份验证不执行节点、接管浏览器或使用个人登录。真实账号的内置网页工具是否由官方服务加载，仍取决于账号和客户端环境。

### c19 阶段交接和命令等待

使用上文的临时 `LC_RUN_ROOT`。测试以本机合成服务代替模型，运行的是本次构建的真实引擎和归档程序。不要指向日常聊天目录。

```powershell
node --no-warnings tests/stage-wire.cjs
node --no-warnings tests/stage-wire.cjs --code
node --no-warnings tests/stage-wire.cjs --custom
node --no-warnings tests/stage-wire.cjs --custom --code
node --no-warnings tests/stage-wire.cjs --ws
node --no-warnings tests/stage-wire.cjs --ws --code
node --no-warnings tests/stage-wire.cjs --ws --custom
node --no-warnings tests/stage-wire.cjs --ws --custom --code
node --no-warnings tests/wait-wire.cjs
node --no-warnings tests/wait-wire.cjs --custom
```

阶段对照要在同一用户轮里检查实际发出的工具结果，而不只看笔记是否保存。至少对照短尾、值得折叠的长任务、重建代价过高、关闭开关、原文回读和父子隔离。记录首次变化的位置、原文复核情况、后续输入量以及新增的模型往返。用本地字节估算时，不把公共前缀或服务端模拟的数字称为实测缓存命中。

WebSocket 对照要分别观察重建和续接。若折叠改写了先前输入，允许一次完整发送；新前缀建立后，下一条应重新引用前一个响应。短尾和重建代价过高的样本不应因为阶段动作丢掉原来的增量链。检查缓存键、工具调用次数和历史顺序，不以连接仍打开代替前缀核对。

等待对照使用同一个非交互脚本，分别检查原版短轮询、原生长等待和按条件提前返回。以退出码、执行次数、返回的标记与错误上下文判断完整性。命中标记时进程可能仍然在运行。`tests/wait-wire.cjs` 加 `--stress` 可再检查输出水位、交互终端拒绝和用户打断。

### c15 以来的原版页面、独立外观与用量等待

c18 的设置测试覆盖连续改同一项、跨项操作、保存失败、确认取消和离开后重进。复测桌面时，分开记录点击到首次可见变化、点击到偏好文件出现目标值的时间。用慢回包对照时，需要核对最后一次选择和实际保存值，而不是只看开关颜色。摘要栏需对照有图、无图、深色、关闭摘要与滚动吸顶。

```powershell
$env:LC_RUNTIME_EXE = Join-Path $env:LC_RUN_ROOT 'desktop\resources\app\StudioRuntime.exe'
node --test tests/sidebar-navigation.cjs tests/sidebar-appearance.cjs tests/sidebar-feedback.cjs tests/sidebar-settings.cjs
node --no-warnings tests/resume-preview.cjs
node --no-warnings tests/usage-page-equivalence.cjs
cargo test --release --locked --manifest-path crates/studio-rs/Cargo.toml --lib -- --ignored --nocapture actual_process_sampling_survives_nearby_wakes
cargo test --release --locked --manifest-path crates/studio-rs/Cargo.toml --test usage_screen -- --ignored --nocapture benchmark_screen
cargo test --release --locked --manifest-path crates/studio-rs/Cargo.toml --lib -- --ignored --exact --nocapture appearance::tests::cancellation_transfer_observation
```

预览测试可设置 `STUDIO_C13_ROOT` 指向 c13 隔离载荷，对照笔记正文、字节数和摘要。性能测试启动两个临时运行时，退出其中一个后检查实际峰值及相邻刷新。用量页对照以同一运行时交替开关 B02，读同样的 16,000 条合成有效计数，另混入重复行和异常行。计时范围是本机查询，不含网络和模型生成；逻辑结果字节不是模型输入 Token。外观测试验证首次不加载图片、开启后选择与清除、关闭与深色模式恢复以及对象地址释放。

### 反馈与本机隔离联调

反馈的常规单测编译时禁止使用线上连接器。可另将 `STUDIO_QA_FEEDBACK_WORKER` 指向本次受控站点项目的 `original-ui/sites/feedback/tests/preview.mjs`，执行：

```powershell
cargo test --release --locked --manifest-path crates/studio-rs/Cargo.toml --lib -- --ignored --nocapture local_worker_roundtrip
```

用例新建临时配置和加密凭条，在内存 SQLite 中加载独立站点的 D1 迁移。只连接本次 Node 子进程动态分配的回环端口，不向实际收件箱提交。网站仅由维护者独立托管，不进入应用安装包。

### 对话风格与跨版续接

单跑 `node tests/style-contract.cjs` 即可逐字对照[四段英文](../prompts/conversation.en.md)和引擎补丁，检查其余章节、旧模板完整指纹和用量归类。修改指令时，应同步更新这两处和历史指纹，不能把新文字再叠加到旧版上。

完整验收还可指定独立 c9、c10、c11 载荷。测试会校验载荷版本，只向本机回环地址发送合成的聊天、工具和压缩请求：

```powershell
$env:STUDIO_C9_ROOT = 'D:\示例\c9\payload'
$env:STUDIO_C10_ROOT = 'D:\示例\c10\payload'
$env:STUDIO_C11_ROOT = 'D:\示例\c11\payload'
node --no-warnings .\tests\run.cjs --integration --with-c9 --with-c10 --with-c11 --stress --long-idle
```

两套引擎都检查新会话、c9 续接、原版经过 c9 再升级、显式指定旧模板、正文中粘贴旧模板和替换通知。比较压缩前后的共享前缀及模型、工具和缓存字段，不把模拟读数当成线上缓存命中率。

### 三项效率优化的验证

使用上面试装的 `LC_RUN_ROOT` 和合成数据。下列脚本不读取日常账号，不连接模型服务：

- `node tests/worker-reports.cjs`：完整继承和全新子线程各自收到一份交接指令。核对父会话、禁用、工具开关独立、手动角色及开发者覆盖。
- `node tests/resume-policy.cjs`：隔离的归档库模拟长停顿，核对前段稀疏、尾段密集时的选择，验证实际读回、计数不重复、同轮与来源变化等保护。设置 `STUDIO_C10_ROOT` 还会用上版二进制复测同一夹具。
- `node tests/resume-wire.cjs`：真实应用服务加载 28 段读取，退出再重开。只改隔离库的观测时间，核对下一条请求、诊断行、最近轮、历史原件、回读和统计。
- `node tests/compact-prefix.cjs --history=fresh --inline --check-head`：分别逐项对照压缩请求、压缩后首条及重启后续接请求。另有关闭开关、工具变化、静态指令改变、手动压缩和 c10、c11 载荷升级的对照。三个应用服务用例（子代理、重开、压缩）分别加 `--custom` 复测备用入口。

### c12 的后台操作与上下文验证

在完成上面的隔离安装后，保留 `LC_RUN_ROOT` 等变量。测试使用本机合成内容，不调用真实模型，不使用已有登录、常用标签页或用户窗口。网页组需要系统标准目录中的 Microsoft Edge；Windows 控件组需要可交互的 Windows 桌面。

```powershell
cargo test --manifest-path crates/studio-rs/Cargo.toml --locked --release --lib -- --ignored --test-threads=1 --nocapture background::
node --no-warnings tests/background-lifecycle.cjs --idle
node --no-warnings tests/background-wire.cjs
node --no-warnings tests/quiet-guard.cjs
node --no-warnings tests/task-memory.cjs
node --no-warnings tests/early-wire.cjs
node --no-warnings tests/cache-evidence.cjs
```

- **后台网页**：验证新建和退出、非公开管道、填写和选择、批量中断、过时版本、局部截图、敏感字段、增量结果、等待超时、暂停、断线与真实空闲回收。网页只指向本次创建的回环服务器。静默拦截测试使用只返回固定标记的本地模拟插件。
- **窗口控件**：测试程序自己创建透明、不激活、鼠标穿透的 Win32 窗口。测试构建不枚举用户的窗口。通过请求码和应用接口验证只读、填写、点击、勾选、展开、选择、拒绝跨会话、撤销和口令字段保护；同时比较前台窗口、指针位置和剪贴板序列号，不读取剪贴板正文。测试期间的人工输入也会改变这些观测值。
- **首次发送与恢复**：`early-wire` 比较开关与 c11 的实际请求大小，核对源代码和诊断保护、原文按行恢复、后续前缀不变。跨版本压缩测试验证工具声明变化后不会恢复旧协议。同版另核对压缩后和重开后稳定的窗口头。阶段提示只可加在新结果末尾，不能提前改写旧阶段；显式折叠后校验原件。合成用例中的字节差异不等于生产缓存命中或订阅节省。
- **任务记忆与诊断**：核对文件不变、同长度改写、不可用、归档隔离、密文校验、分页、撤销、阶段摘要和中英文关键词检索。用本地合成响应区分服务端没有报告、明确空数组和非零推理移除，验证关闭统计后的行为。
- 完整集成测试包含两种入口、直接调用和代码模式。桌面夹具属于 Rust 的显式验收测试，须单独执行上面的第一条命令。

### c13 的工具与统计对照

`tests/run.cjs` 加入工作区读取、跨行分页、外部同名工具、普通子代理、前缀保护、批量回读、标题转义与按未命中排序等用例。工作区读取覆盖两套引擎及代码模式，子代理用本地固定应答模拟，不请求线上模型。`access-default.cjs` 只对临时工作区新建的普通文件验证预演与执行。对照检查普通入口、只读、工作区、明确禁止、明确要求批准和请求额外权限时不会套用完全访问默认值。安装程序仍使用纯 Rust 业务组件，测试客户端只存在于源码仓库。

额外对照可指定已核对的 c8 载荷或关闭主动抽测的隔离安装。运行下列命令前，按上文设置本次试装的 `LC_RUN_ROOT` 和 `CARGO_TARGET_DIR`：

```powershell
$env:STUDIO_C8_ROOT = 'D:\示例\c8\payload'
$env:STUDIO_QA_PWSH = (Get-Process -Id $PID).Path
node --no-warnings .\tests\economy.cjs
node --no-warnings .\tests\worker-tools.cjs
node --no-warnings .\tests\overlap-bench.cjs
node --no-warnings .\tests\workspace-bench.cjs
cargo test --release --locked --manifest-path .\crates\studio-rs\Cargo.toml --test performance -- --ignored --nocapture summary_offline
```

- `economy.cjs` 单独核对温和与高窗口压力、手动整理、跨线程隔离、预览回读和拒绝异常输入。对照使用相同合成正文，只比较 UTF-8 字节，不把响应中的固定用量当成服务器实测。
- `overlap-bench.cjs` 在 272 份合成读取上交替生成 40 份新内容和 40 份有改动的重复读取，分别比较 c8、本次构建的兼容传输和合并传输。每组报告缩短数、原件和预览大小、进程 CPU 时间、工作集峰值及私有内存。断言新内容不被误判，重复行展开和归档回读都能还原原件。
- `workspace-bench.cjs` 交替测三轮，c8 走 `exec_command` 调用无用户配置的 PowerShell 7，本次构建走 `studio_read`。每轮九次，每次核对完全相同的 14 行；首次和预热后的数据分开。测试客户端只允许指定 PowerShell 在隔离目录执行对应的固定读取命令。比较从本地模拟服务下发工具到收到下一轮请求的时间，不含用户确认时间、网络或模型生成时间。
- `summary_offline` 交替读取相同的 12,000 条合成计数。核对 c8 的完整报告、本次构建的完整报告与简报中的核心数字，分别记录 JSON 大小、墙钟时间、CPU 时间及工作集峰值。简报不是完整导出。

### 可选的订阅缓存观测

`crates/native-rs/src/cache_sample.rs` 只编进测试程序。普通测试不会提交请求。人工授权后，设置 `STUDIO_QA_SYNTHETIC_CACHE=four-subscription-samples`（336 行短样本）或 `four-subscription-long`（1,472 行长样本），并显式运行被忽略的 `subscription_cache_observation`，每次才会发送四条请求。未登录官方 ChatGPT 订阅、使用自定义服务或 API 身份时停止，不回退到 API 计费。测试不接收任意文件、历史或网络地址。

每组固定使用上游构造的会话头与测试缓存键；均来自该组新建的随机测试标识，与现有聊天无关。先用 `fixed_inputs` 离线核对构造：初次请求、同一请求重放、只在尾部追加、保留追加并改变工具结果前部的一个字符。正式观测只输出输入、缓存读取、未命中和输出数量。服务没给缓存字段时标记“读取未知”，不按明确零值处理。缓存表现受服务端条件影响；零命中也会如实记录，不设“必须命中”的断言。此用例不测 80 万 Token 压力，也不能用于比较两个版本的订阅扣费。

## 发布约定

固定引擎仍是 0.177.4。更新 Studio 版号时同步修改应用清单、运行时和引导器的 Cargo 版本及相应锁文件、资源版本、补丁中的计数构建标识、文档和测试。重新准备并校验受影响的构建树后再出包；不能只重命名安装器。

发布使用 `v0.177.4-cN` 正式标签、同版 x64 安装程序和摘要文件。更新器只接受本仓库满足名称、版本、状态、大小和 SHA-256 要求的 GitHub 正式附件。仓库与附件均不应包含私有配置、真实计数、会话、工具归档、凭据或官方闭源界面文件。
