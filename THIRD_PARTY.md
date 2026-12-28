# 第三方来源与许可

本仓库发布的是 Windows 桌面适配源码及针对上游项目的修改。第三方代码、图标和声明保留各自的版权及许可。公开仓库没有为项目自有部分额外指定统一的再许可条款。

## Codex

基础版本为 [openai/codex 的 rust-v0.177.4](https://github.com/openai/codex/tree/50c90d2e9294930c2a5ee77eb106498f1e2a096e)，采用 Apache-2.0。随附 [LICENSE](third_party/codex/LICENSE) 和 [NOTICE](third_party/codex/NOTICE)。

本项目的[补丁](patches)调整了本地工具结果处理、指令模板、服务入口和逐响应统计。[Rust 模块](crates)使用该版本的库；其中的应用服务入口包含基于上游入口改写的代码。生成的源码工作树、上游发布的命令行程序及 Windows 辅助程序均不随仓库分发。

## 上下文策略

Rust 归档组件从 [Tranquillitatis-Lab/dsh-live-compact 1.2.1](https://github.com/Tranquillitatis-Lab/dsh-live-compact/tree/v1.2.1) 开始适配。c20 又参考了 [1.3.5](https://github.com/Tranquillitatis-Lab/dsh-live-compact/tree/fef1c7b4549197cb38e5c0106a7253a212c5d2ac) 及其采用的 Penro Loop 1.2.0 中有关压缩收益、按来源回读、工具分类、证据选取和退避的设计。两次移植均针对本机协议改写，保留来源声明及许可证。从 c8 起不再加载上游 JavaScript 策略包。

- DSH Live Compact：[MIT](desktop/resources/app/compact/upstream/LICENSE)。
- Penro Loop 派生逻辑：[Apache-2.0](desktop/resources/app/compact/upstream/LICENSE-PENRO)，见[上游声明](desktop/resources/app/compact/upstream/NOTICE)。

## 原生依赖

[Rust 第三方组件和许可索引](third_party/rust/NOTICE.txt)按本次 x64 发行构建的锁定依赖整理，列有包名、版本、来源、许可证表达式和许可文本。包括 egui、Windows API 绑定、SQLite、Zstandard、相关字体等。发布的安装包也包含这份索引；原始许可文本按原语言保留。

开发时的 Node、PowerShell、7-Zip、MSVC 和 Cargo 不作为额外运行环境随包发布。项目不再分发原来的 Electron 备用客户端、浏览器端 Markdown 库或 NSIS 安装框架。旧版本对照测试需要另行提供经过核验的旧版副本。

## 运行时边界

- 固定运行时和辅助程序取自 [Codex 0.177.4 公开发行材料](scripts/runtime-sources.json)，使用[固定清单](desktop/resources/app/pin.json)逐文件验证。部分上游程序包含自带许可和素材声明。
- 官方桌面窗口和 Skydive 由安装器在用户电脑上从官方分发地址获取。项目不在 GitHub 重新分发这些闭源组件，不为用户授予这些组件的额外权利。模型、订阅、登录及官方服务仍受各自条款约束。
