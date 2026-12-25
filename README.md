# Codex Studio

Windows x64 上的非官方 Codex 桌面适配项目。它把本地引擎固定在 **0.177.4**，在本机装配桌面窗口，并提供逐响应的路由观测、Token 统计、工具结果归档和按需回读。

**当前版本：`0.177.4-c7`。** [下载 Windows x64 安装包](https://github.com/qazplm1208-tech/codex-studio/releases/download/v0.177.4-c7/Codex-Studio-Setup-0.177.4-c7-x64.exe) · [发布说明与 SHA-256](https://github.com/qazplm1208-tech/codex-studio/releases/tag/v0.177.4-c7)

**无需预装 Microsoft Store 版 Codex。** 首次安装时会从 OpenAI 下载[最新 x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)（约 820 MiB），核验签名和文件内容后提取官方窗口、Skydive 等组件，不向系统注册 MSIX。安装器本身未签名，请先核对发布页摘要。默认复用已有 Codex 聊天和配置，详见[安装及卸载说明](docs/install.md)。

[构建与验证](docs/build.md) · [使用与统计](docs/usage.md) · [第三方组件及许可](THIRD_PARTY.md)

### c7 更新

- **修复安装错误 10 的一类原因**：官方包已验签、完整提取后，旧缓存的共享冲突不再让整个安装失败。原包已存在但缺索引时，可按在线标记和已验签样本重建索引。真正的写入、签名、内容和连接失败仍会中止，错误中增加阶段与系统代码。详见[安装故障排查](docs/install.md#安装失败时)。
- **缓存与上下文**：把新增输入、旧段未复用和无法拆分的部分分列，附间隔曲线和样本数。有效前缀和工具预览未改变时，用上一条真实输入校准本地策略。默认不因为闲置就重写旧内容。
- **用量保护**：低额度或读数不可用时，默认暂停额外的自动订阅抽测。记录流中断和未确认结束标记，不冒充普通失败。路由详情按需生成，内存紧张时才考虑整理后台空闲渲染进程。

### 在原版窗口里使用

在原版窗口打开 **插件 → 管理 → Codex Studio**。Windows 开始菜单不再单独列出四个管理工具。无需输入命令、发消息或另外打开工具窗口。

| 原版插件详情页 | 可执行的操作 |
| --- | --- |
| 用量统计 → 查看用量 | 对照历史与后台计数，按日期、会话、强度、子代理、档位与版本查询 |
| 路由与速度 | 检查模型名称变化、差异占比和首字耗时，按会话筛选，按需发起能力抽测 |
| 缓存与工具结果 → 查看缓存诊断 | 查看间隔曲线，核对净增长、旧段差额、压缩前缀和估算误差 |
| 任务续接 → 接续任务 | 打开完整原会话，或预览并确认将本机笔记放到新会话 |
| 更新和备份 → 更新和备份 | 检查发布版、下载并核验、验证和导出备份、退出后回退程序 |

5 组 25 项设置由原版桌面通过 [OpenAI 插件扩展](https://developers.openai.com/plugins/build/extensions) 显示。详细报告和操作页使用宿主提供的 MCP Apps 视图，跟随宿主明暗主题。不注入脚本，不更改官方可执行文件或两个界面归档，不增加常驻上下文面板。

**路由检测默认不额外消耗额度。** 插件服务运行时每 15 分钟检查一次本机记录，也可以手动点“立即检测”。订阅抽测另有确认，自动抽测默认关闭。服务端有时只回显请求的型号；本机只能核对标识、能力变化和时延，不能证明底层实际部署。详见[路由检测说明](docs/usage.md#路由检测)。

Studio 内置一个只在原版 Studio 窗口注册的本地插件。目录和服务随程序安装；不要求向共享的 `config.toml` 填写 MCP 配置。工具只对应用可见，不加入模型的工具清单。入口显示依赖桌面客户端支持、登录状态和插件策略。已关闭本地插件的环境不会被强行启用。

**完全访问权限** 仅在主动选择该预设时生效。普通操作不再请求审批或调用自动审核模型；引擎明确拒绝的操作、管理员约束及单独的维护确认依然有效。不会自动扩大其他模式的权限。

详见[界面操作与统计说明](docs/usage.md)和[安装与版本管理](docs/install.md)。

### 更新从哪里来

- **Studio 自有代码和补丁**：启动原版或备用窗口时会查询本仓库的 [GitHub 最新正式版](https://github.com/qazplm1208-tech/codex-studio/releases/latest)，发现新版本时提示。选择“下载并安装”后才下载、校验并打开向导。可以选“稍后”继续启动。源码改动见 [main 提交记录](https://github.com/qazplm1208-tech/codex-studio/commits/main/)。
- **OpenAI 原版界面和 Skydive**：使用 [OpenAI 官方 Windows 部署文档](https://learn.chatgpt.com/docs/enterprise/windows-deployment)提供的直链。启动后在后台检查，只有原包变化时才下载；下次启动验证候选界面和固定引擎能连接后再切换。不读取本机商店安装目录，GitHub 不分发官方桌面文件。
- **Live Compact 算法**：沿用单独的策略更新流程。[配置说明](docs/usage.md)列出检查方式和关闭选项。

## 功能

| 组件 | 行为 |
| --- | --- |
| 窗口与引擎 | 默认连接本机装配的原版窗口，也保留独立的自制窗口。两者都可以使用同一套定制引擎逻辑 |
| 历史与指令 | 识别已知旧版默认模板，在发送副本中处理重复的历史指令。保留手动覆盖，不批量改历史数据库 |
| 上下文管理 | 将较长的工具正文写入本机加密归档，模型可按编号、行号或关键词取回原文 |
| 压缩请求缓存 | 普通请求和远程压缩使用相同的基础指令与已发送的工具预览，不改写原始历史。实际缓存读取以服务端返回为准 |
| 重复结果 | 命令仍然执行。对符合条件的读取，支持正文去重、同源行差异和长单行局部变更。保留当次执行回执，可查新旧原文 |
| 用量统计 | 按响应核对后台和历史记录，标明可读范围及重叠项。分开显示前后台压缩、命中率和未命中输入 |
| 性能 | 复用本机用量索引，按需启动归档服务，空闲 3 分钟后回收；首次检查 GitHub 慢时不阻挡已校验窗口启动 |
| 听写 | 自制窗口包含流式与整段转写模块；原版窗口沿用其自带能力 |
| 更新 | Studio 新版通过 GitHub 提示安装，官方界面从 OpenAI 直链同步，固定引擎不随界面升级，压缩策略单独更新 |

## 从源码验证

只看统计逻辑或验证补丁时，无需安装桌面程序，也无需登录账号。在仓库根目录使用 Node.js 24、Python 3.11+ 和 Git：

```powershell
node --no-warnings tests/run.cjs
git -c core.longpaths=true -c core.autocrlf=false clone --depth 1 --single-branch --branch rust-v0.177.4 https://github.com/openai/codex.git upstream
python scripts/prepare.py --upstream upstream --check
```

验证脚本从本机 Git 对象读取固定版本，按顺序应用补丁并逆向还原。完整桌面构建需要本机的 Windows x64 运行时和合法安装的桌面应用，详见[分步构建说明](docs/build.md)。

## 使用前须知

- 默认读取 `CODEX_HOME`，未指定时使用当前用户的 `.codex`。与其他版本共用可写历史时存在格式兼容风险，建议第一次使用独立目录，不要让两个客户端同时操作同一条会话。
- [指令补丁](patches/02-instructions.patch)修改了 GPT-6.3 Astra 的默认文字和部分审核提示，移除了两项模型级确认文档覆盖。工具自身校验仍然适用，提示行为可能与上游不同。部署前请审阅这份补丁。
- 默认开启本机用量统计，保留 60 个自然日，可用 [live-compact.json](live-compact.json) 的 `usageStats` 关闭。执行 `--history` 或 `--study` 会只读解析本地已有历史，报告不需要上传任何聊天。
- 模型权限、额度、服务可用性和桌面功能由对应服务与登录状态决定。固定版本不能保证与未来的桌面界面兼容。

## 仓库结构

| 目录 | 内容 |
| --- | --- |
| [crates](crates) | 两套 App Server 入口、两套听写客户端以及 Cargo 锁文件 |
| [patches](patches) | 基于 [OpenAI Codex 0.177.4](https://github.com/openai/codex/releases/tag/rust-v0.177.4) 的分层补丁 |
| [desktop/resources/app](desktop/resources/app) | Electron 启动器、自制界面、录音程序和更新逻辑 |
| [compact](desktop/resources/app/compact) | 本地归档、压缩策略、按需回读与用量查询 |
| [scripts](scripts) | 还原源码、编译、装配和校验 |
| [tests](tests) | 合成数据、回环模型、状态恢复和归档测试 |

本项目与 OpenAI 没有隶属或背书关系。上游代码和第三方组件保留各自的许可与署名，详见 [THIRD_PARTY.md](THIRD_PARTY.md)。
