# 官方桌面功能跟进

当前规则见 [AGENTS.md](../AGENTS.md)。按发行版本记录已检查的官方组件，而非只看当前机器安装的版本。

## 2026-12-30 · 0.177.4-c26 正式版

c26 合并 c19 至 c25 本机迭代的有效改动。相对 c18，官方 Windows 窗口由 26.1218.6710.0 更新到 **26.1218.14179.0**，保留两版内置网页组件的身份核对。固定引擎仍为 0.177.4。安装时从官方直链获取窗口，不分发微软商店包。

台北时间 18:42、19:09 分别核对 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)和 [Live Compact 发布记录](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases)。原包 ETag `"0x8DF653DF71B933A"`，855,219,759 字节，签名有效，SHA-256 为 `616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4`。对照 [Codex 更新日志](https://developers.openai.com/codex/changelog/)和 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)，没有需要另换的 Windows 原件。上游正式版仍为 1.4.0，主分支多出的文档和基准与下方 c25 核对结果一致。

原版提供聊天窗口、权限确认、Dot 和 Skydive 的入口，账号服务按官方开放范围使用。Studio 增加会话右键菜单与右侧摘要中的审查区。原 c25 的终端复核和 c23 的本地审批不随 c26 生效；最终行为见[改动审查](edit-control.md)。模型判断用回环响应核验，不将离线样本作为真实服务的判断准确率或订阅节省幅度。

## 2026-12-30 · 0.177.4-c25 本机候选

台北时间 17:47、18:19 两次核对 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,219,759 字节，ETag `"0x8DF653DF71B933A"`。本机原件签名有效，SHA-256 与 c24 相同。对照 [Codex 更新日志](https://developers.openai.com/codex/changelog/)和 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)，沿用 26.1218.14179.0 官方窗口、Dot、Skydive 和 0.177.4 引擎。本轮只改 Studio 审查及其开关、用量记录，按快速交付要求不重跑完整桌面验收。

[Live Compact 正式版](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases/tag/v1.4.0)仍为已审的 1.4.0。[主分支新增的一次提交](https://github.com/Tranquillitatis-Lab/dsh-live-compact/compare/c7f71d33fa604d651d3b52ddf7d8bd2c5eabd1ee...eb6025e7936c5c16c987aad115a74b479286dc00)只改两份说明并增加三份基准资料，无运行代码、测试或许可变动，保留原复核基线。

## 2026-12-30 · 0.177.4-c24 本机候选

台北时间 06:09 初查、06:53 封装前复查，[Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)仍为 855,219,759 字节，ETag 为 `"0x8DF653DF71B933A"`。本机原件签名有效，SHA-256 与 c23 核对值一致；继续使用官方窗口 26.1218.14179.0 和固定引擎 0.177.4。[Codex 更新日志](https://developers.openai.com/codex/changelog/)的 CLI 更新与 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)的账号分批功能，不作为替换 Windows 组件的依据。保留 Dot、Skydive 和原有插件路径。

两次核对 [Live Compact 正式版与主分支](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases)，仍与已审的 [1.4.0](https://github.com/Tranquillitatis-Lab/dsh-live-compact/commit/c7f71d33fa604d651d3b52ddf7d8bd2c5eabd1ee) 相同。此次只补足引擎的工具清单增量更新，沿用原归档格式。独立更新器查到的 GitHub 公开正式版仍是 c18。

## 2026-12-29 至 12-30 · 0.177.4-c23 本机候选

23:04（台北时间）核对 [Windows 原包直链](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,219,759 字节，ETag `"0x8DF653DF71B933A"`，与 c22 已核验的 26.1218.14179.0 一致。[Codex 更新日志](https://developers.openai.com/codex/changelog/)列出的 0.180.0 属于 CLI；[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)中没有新增 Windows 原版入口。固定 0.177.4 引擎，使用官方窗口，不换用商店包。

[Live Compact 1.4.0 正式发布](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases/tag/v1.4.0)，标签与主分支均为 `c7f71d33fa604d651d3b52ddf7d8bd2c5eabd1ee`。相对 1.3.5 的 26 次提交、102 个文件与 c22 封包前复核的一致。核对发布说明、源码、回归样本及 MIT、Apache-2.0 归属说明，未发现新的许可变更。更新已读基线，不把上游版本当成本机实现版本。

升级重点是已见原文可核对、提前保护近期工作、区分可用窗口和名义长度。Studio 不按代理地址推断模型免费，不照搬其他宿主的预留公式，不从会话文件恢复外部授权，也不在运行中加载第三方脚本。使用同一批本机页逐行展开验证，区分真实回读、已见引用和新增输入。

12 月 30 日 02:44 集成复查、03:20 初次封装前复查、04:06 计划工具纳入审查后复查，原包标记均未变化，保留 26.1218.14179.0 和固定 0.177.4，原包 SHA-256 为 `616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4`。Live Compact 的正式版和主分支与上面的已审提交都没有差异。官方更新说明未列出新的 Windows 安装版变更。不改变账号分批开放的声音、Dot 或 Skydive 能力。03:16 由独立更新器的元数据检查确认 [公开正式版仍是 c18](https://github.com/qazplm1208-tech/codex-studio/releases/tag/v0.177.4-c18)。

原版侧栏、原生问题卡、选项、菜单键盘路径和确认流程用独立资料实测。会话右键入口、四档开关和用量归集由 Studio 接入，不改原版 ASAR、不注册插件。模型由独立的本机回环提供合成回复；明确拒绝、允许写入、不确定转人工都核对实际落盘。未在真实用户聊天里试写，也未用上述离线结果评价线上模型的判断质量。

## 2026-12-29 · 0.177.4-c22 本机候选

18:56（台北时间）核对 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,219,759 字节、ETag `"0x8DF653DF71B933A"`，与 c21 已验的 26.1218.14179.0 相同。[Codex 更新日志](https://developers.openai.com/codex/changelog/)中的 0.180.0 是 CLI 更新。[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)里的声音生成按账号开放，Dot 会议功能的说明针对 macOS。未发现要替换的 Windows 原版窗口。继续使用 0.177.4 引擎，Dot 和 Skydive 沿用官方入口；不以离线回环推断账号权限。

初查时 [Live Compact 正式版](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases/tag/v1.3.5) 仍为 1.3.5。[主分支新增 25 次提交、102 个变更文件](https://github.com/Tranquillitatis-Lab/dsh-live-compact/compare/fef1c7b4549197cb38e5c0106a7253a212c5d2ac...1b6adde9c81903c76572f1652df41cc8fa0e0389)，不能把主分支写入的 1.4.0 直接算成已发布或全量移植。复核变更、发布说明、回归样本及归属文件，许可和声明未变。

| 上游方向 | Studio 的处理 |
| --- | --- |
| Windows 临时目录、占用和工作进程边界 | 不套用上游会话目录扫描。B22 仅管理自己刚创建的独立浏览器配置，靠本次匿名作业、存活管道及文件身份决定能否释放。 |
| 归档接纳与容量不足 | 用已有 SQLite 写事务计量，B23 仅对相互独立、已校验的本轮新读取按剩余容量接纳。不会拆分阶段材料，也不为了给新记录腾地方而丢弃旧原件。 |
| 可见顺序、来源和直接回读 | B24 逐行核验仍可见的尾段，标注历史原件行号，常规命中优先。B15、B16、B19 已覆盖长行命中窗、原始数字和压缩前证据。 |
| 原生压缩与首步衔接 | 复验现有请求前缀、换窗、任务接续和子代理。继续使用 Codex 自己提供的工作区与工具清单，不从上游的会话文件恢复授权或把旧指令追加到请求。 |
| 本地费率、L3 优先和宿主预留公式 | 本机地址可能只是计费代理，不能直接视为免费。Codex 没有相同的宿主预算接口，不套用上游固定费率、窗口预留或额外的摘要模型调用。 |

20:10（台北时间）封包前复核：官方原包长度、ETag、最后修改时间以及上游差异清单均与初查一致。用本轮 Rust 安装助手独立验证原包签名、发布者、架构、块表和版本，SHA-256 为 `616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4`。工作区和子代理规则在两套服务中均可直接核对。原版、备用引擎分别重放并逆向恢复 38、35 份补丁，生成树与重放结果一致。

20:31 再次核对后重新封装安装助手。仍为同一原包和上游提交。首次试装中，独立资料路径长达 204 个 UTF-16 码元，Chromium 网络目录报 Windows 0xCE，连接服务启动但渲染器没有发出完成事件。同一目录的系统短名对照恢复正常。因此改为在启动前核对短路径与原目录的卷及文件身份，保留原版渲染器握手要求，不把后台连接当作可用窗口。

20:58 完成设置页键盘操作复测前的封装复核。Windows 原包、两份官方更新说明和上游正式标签仍相同。主分支比初查增加[一次并发回收与 Windows 元数据发布顺序的调整](https://github.com/Tranquillitatis-Lab/dsh-live-compact/commit/c7f71d33fa604d651d3b52ddf7d8bd2c5eabd1ee)，累计 26 次提交。复核了 `raw.js`、`shadow.js` 和四份测试，许可未变。Studio 的归档正文和元数据在同一个 SQLite 事务内核验和提交，不通过两份影子文件发布，也不扫描退役会话目录。因而未移植其目录扫描、参与者标记及重试代码。

21:17 经完整窗口实操后，最终改用已激活的设置齿轮 Enter 定位，保留原版聊天命令键。再次核对 Windows 官方源、更新说明、上游正式版和主分支；原包标记、公开入口与 20:58 的清单一致。新版未修改原版窗口资源。

## 2026-12-29 · 0.177.4-c21 本机候选

17:22 初查、18:17（台北时间）封包前复核 [Windows 官方安装源](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,219,759 字节、ETag `"0x8DF653DF71B933A"`，与 c20 已验签的 26.1218.14179.0 一致。[Codex 更新日志](https://developers.openai.com/codex/changelog/)与 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)未显示需要另行适配的 Windows 窗口入口。仍使用官方完整界面及原有 Dot、Skydive 通道，不改变依赖登录的服务能力。固定引擎仍为 0.177.4。

[Live Compact 正式版](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases/tag/v1.3.5)仍为 1.3.5，发布后主分支的差异仍只有说明和基准图。c21 的项目内工作约束由 Studio 自己提供，未更换归档策略或加载外部脚本。

## 2026-12-29 · 0.177.4-c20 本机候选

07:08（台北时间）核对 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,231,348 字节、ETag `"0x8DF614B1C6697CB"`，与 c19 已验签的 26.1218.6710.0 一致。[Codex 更新日志](https://developers.openai.com/codex/changelog/)中的 0.180.0 是 CLI 版本，[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)里的声音生成与 Dot 会议由官方按账号开放。初查时原包未变。账号能力不属于本机合成数据的验收范围。

**08:29 复核时官方原包已换版。** c20 改按下表验收，不沿用上一次原包的结果。固定引擎仍为 0.177.4，默认窗口仍由官方提供。

| 官方 x64 安装源 | 复核结果 |
| --- | --- |
| 应用标识与版本 | OpenAI.Codex，26.1218.14179.0 |
| 修改时间与文件标记 | 2026-12-28 23:54:52 UTC，`"0x8DF653DF71B933A"` |
| 字节数与 SHA-256 | 855,219,759，`616b57398349bc3585363302bf6033517cb80a796fa4b2ee545b9415c12f2fd4` |
| 来源验证 | 原包、ChatGPT.exe 和 Skydive.exe 的 Windows 签名有效。核对 3,526 个文件、32,851 个数据块。 |
| 内置网页 | 组件版本 26.1218.102019，节点 28,991,280 字节，SHA-256 `1746c6eb93fce7b777249ad3085890ec73d55d5c9ca4b7dcf0e23759ad6edda0` |

原包文件清单中 3,360 项内容不变，166 项发生变化，无新增或移除路径。窗口资源中语言包未变，部分变动涉及置顶顺序、编辑标签、需关注状态和工作树相关字段，这些入口列入复测。新旧两版的五个内置插件清单仅版本字段变化；内置网页的节点文件长度相同但内容摘要不同。不能仅凭长度复用旧验收或把任意新旧组件拼成可用组合。没有从更新说明或资源差异确认需要另行新增或取消的独立窗口入口。

**隔离窗口核对结果**：用临时 Git 项目、合成会话和独立桌面验证，不借用日常账号或项目。

| 范围 | 验证情况 |
| --- | --- |
| Studio | 侧栏进出、缓存诊断和“阶段收益”定位、B14–B20 设置、重开恢复及原有浅色玻璃入口通过。对新旧两份签名原件分别验证 B09 组件身份，交叉配对、同长度替代、切换版本后沿用旧凭证均拒绝。 |
| 官方界面 | 保持原置顶顺序，实际执行置顶、改名、取消置顶、标记未读、全部已读、优先事项、Codex 与 ChatGPT Work 往返。从会话分叉到新工作树后核对分支会话和项目内容。Dot 页可进入，并可返回新聊天。 |
| 账号边界 | Skydive 的启动参数已送达；匿名离线环境没有打开独立窗口。未用登录账号测试 Skydive 会话、Dot 会议或内置网页工具的服务端开放情况。 |

同时复核了 [DSH Live Compact v1.3.5](https://github.com/Tranquillitatis-Lab/dsh-live-compact/releases/tag/v1.3.5)。相对[初始移植版本 v1.2.1](https://github.com/Tranquillitatis-Lab/dsh-live-compact/compare/v1.2.1...v1.3.5)，差异为 69 次提交、120 个文件；[正式版之后的提交](https://github.com/Tranquillitatis-Lab/dsh-live-compact/compare/fef1c7b4549197cb38e5c0106a7253a212c5d2ac...4f818bae75e5a69435904fe2431507a7aa6a8213)只涉及文档和基准图。

- **移植或改写**：收益观察、回读去重、超长行定位、异常和数值证据、工具调用分类、退避、压缩前证据引用。反馈调节只依据本机可比较样本。
- **沿用本机机制**：Studio 的输入量已包含缓存读取，沿用当前线程的加密原件、前缀保护和原生压缩；不按模型名一律禁用阶段交接。既有缓存诊断负责展示，不新增上下文面板。
- **不启用**：上游 JavaScript 自动加载、DSH 专属界面、模型预设及进程锁。已使用原生 Rust 宿主，暂不移植异步写入；改写前仍须确认原件可读。

## 2026-12-29 · 0.177.4-c19 本机试用

01:35（台北时间）核对 [Windows x64 官方原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：855,231,348 字节，ETag `"0x8DF614B1C6697CB"`，对应已验签的 26.1218.6710.0。与 c18 相同。[Codex 更新日志](https://developers.openai.com/codex/changelog/)与 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)未显示需要更换 Windows 原包的新版本。

本次调整本地工具、阶段整理和子代理的工作上下文，不更换 0.177.4 引擎版本。原版窗口仍是默认入口，Dot、Skydive 和账号相关的服务能力由官方提供。

## 2026-12-29 · 0.177.4-c18 正式版

12 月 28 日 23:57 初查、12 月 29 日 00:01（台北时间）复核 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)。文件为 855,231,348 字节，ETag `"0x8DF614B1C6697CB"`，与已验签的 26.1218.6710.0 一致。引擎仍固定为 0.177.4。

[Codex 更新日志](https://developers.openai.com/codex/changelog/)中的 0.180.0 是 CLI 版本。[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)中的声音生成和 Dot 会议仍由官方服务按账号开放，不属于本次本机新增功能。保留官方窗口、Dot 和 Skydive 的原有入口。

本次 Studio 改动包括设置页局部更新、摘要栏浅色玻璃，以及 c16、c17 本机候选的入口、缓存诊断、内置网页边界和推理强度调整。原版窗口使用隔离资料和合成会话验收；账号相关的内置网页操作和服务端实际缓存命中率未做线上验收。

## 2026-12-28 · 0.177.4-c17 本机候选（未发布）

21:34 初查、22:18（台北）复核 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：ETag `"0x8DF614B1C6697CB"`、855,231,348 字节，仍对应 26.1218.6710.0。[Codex 更新日志](https://developers.openai.com/codex/changelog/)与 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)未显示本次需更换的 Windows 原包。继续固定 0.177.4，保留官方窗口、Dot、Skydive 和备用入口。B10 仅调整当前任务接收推理强度的时机；本机回环可检查请求连续性，不能证明线上实际缓存命中或账单变化。

## 2026-12-28 · 0.177.4-c16 本机候选（未发布）

19:34（台北）复核 [Windows x64 原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)，ETag `"0x8DF614B1C6697CB"`、855,231,348 字节，与已验签的 26.1218.6710.0 一致。两份官方更新日志没有显示新的本机 Windows 原包。本轮保留固定 0.177.4。内置页只对本次核验的应用与组件设置受限入口，真实登录和平台是否授予该工具另行确认。

## 2026-12-28 · 0.177.4-c15 正式版

[c15 正式版](https://github.com/qazplm1208-tech/codex-studio/releases/tag/v0.177.4-c15)默认打开完整官方窗口，在左侧提供 Studio 入口。c14 仍为已撤回版本。c13 和已安装的 c14 均已实测覆盖升级、等待退出、取消及程序回退。

16:52（台北）复核 [Windows x64 官方原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：ETag `"0x8DF614B1C6697CB"`，855,231,348 字节，最后修改 2026-12-23 23:18:53 UTC。与下方已验签的 26.1218.6710.0 一致。终包试装再次核对官方发行签名、摘要、窗口组件和与 0.177.4 应用服务的连接。

[Codex 更新日志](https://developers.openai.com/codex/changelog/)的 0.180.0 是 CLI 更新，未替换本项目的固定引擎。[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)中的声音生成、Dot 会议等仍依赖官方服务与账号权限，不作为本项目新开放的能力。

## 2026-12-27 · 0.177.4-c15 本地试用

20:37（台北）复核 [Windows x64 直链](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)：ETag `"0x8DF614B1C6697CB"`，855,231,348 字节，最后修改 2026-12-23 23:18:53 UTC。另下载一份到隔离目录，Windows 发行签名有效，SHA-256 为 `d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912`，与 c13 所用的 26.1218.6710.0 原包一致。

[Codex 更新日志](https://developers.openai.com/codex/changelog/)的 0.180.0 是 CLI 更新，不换固定引擎。[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)的声音生成、Dot 会议等仍由官方服务按账号提供。c15 改的是 Studio 的本机入口和运行方式，不把这些服务列为本机新增能力。

## 2026-12-27 · 恢复 0.177.4-c13

c14 已撤回，正式版恢复为 [c13](https://github.com/qazplm1208-tech/codex-studio/releases/tag/v0.177.4-c13)，默认打开官方完整界面。两版使用同一个官方 Windows 原包。已安装 c14 的用户可以打开“原版界面（备用）”，或在“更新和备份”中回退到保留的 c13。撤回发布不会自动降级已安装的程序。

| 项目 | 检查结果 |
| --- | --- |
| [Windows x64 官方原包](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix) | 26.1218.6710.0，855,231,348 字节 |
| 远端文件标记 | `"0x8DF614B1C6697CB"`；最后修改 2026-12-23 23:18:53 UTC |
| 已验签原包 SHA-256 | `d98ac5f5b85e76103f81706838c31a6efb944c6ae358f1cfad10b2970bbdf912` |
| 与 c13 比较 | 官方直链的文件标记、长度与 c13 对应的已验签原包一致，未发现新的 Windows 安装包。 |

[Codex 更新日志](https://developers.openai.com/codex/changelog/)中的 CLI 新版不是桌面版本。[ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)里的声音生成、Dot 会议等按账号开放的能力仍依赖官方服务，不能以安装包版本宣称已开通。
