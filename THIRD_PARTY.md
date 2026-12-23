# 第三方来源与许可

本仓库发布的是 Windows 桌面适配源码及针对上游项目的修改。第三方代码、图标和声明保留各自的版权及许可。公开仓库没有为项目自有部分额外指定统一的再许可条款。

## Codex

基础版本为 [openai/codex 的 rust-v0.177.4](https://github.com/openai/codex/tree/50c90d2e9294930c2a5ee77eb106498f1e2a096e)，采用 Apache-2.0。随附 [LICENSE](third_party/codex/LICENSE) 和 [NOTICE](third_party/codex/NOTICE)。

本项目的[补丁](patches)调整了本地工具结果处理、指令模板、服务入口和逐响应统计。[Rust 模块](crates)使用该版本的库；其中的应用服务入口包含基于上游入口改写的代码。生成的源码工作树、上游发布的命令行程序及 Windows 辅助程序均不随仓库分发。

## 上下文策略

[Tranquillitatis-Lab/dsh-live-compact](https://github.com/Tranquillitatis-Lab/dsh-live-compact) 1.2.1 的部分算法文件保留在 [compact/upstream](desktop/resources/app/compact/upstream)。仅包含本地策略适配所需的文件，不是完整的上游插件或 npm 发行包。

- DSH Live Compact：[MIT](desktop/resources/app/compact/upstream/LICENSE)。
- Penro Loop 派生内容：[Apache-2.0](desktop/resources/app/compact/upstream/LICENSE-PENRO)，见[上游声明](desktop/resources/app/compact/upstream/NOTICE)。
- QuickJS 相关依赖按 [npm 锁文件](desktop/resources/app/compact/package-lock.json) 安装；未提交 `node_modules` 或编译后的 WebAssembly。

## 自制窗口资源

| 组件 | 来源与许可 |
| --- | --- |
| Marked | [Marked](https://github.com/markedjs/marked) · [许可](desktop/resources/app/vendor/marked.LICENSE) |
| DOMPurify | [DOMPurify](https://github.com/cure53/DOMPurify) · [许可](desktop/resources/app/vendor/dompurify.LICENSE) |
| Highlight.js | [Highlight.js](https://github.com/highlightjs/highlight.js) · [许可](desktop/resources/app/vendor/cdn-assets.LICENSE) |
| Lucide 图标 | [Lucide](https://github.com/lucide-icons/lucide) · [许可](desktop/resources/app/vendor/lucide.LICENSE) |

## 运行时边界

Electron 和 OpenAI 的桌面程序、界面资源、Skydive、商店组件均需从各自渠道另行获得。项目没有打包这些程序，也不包含任何个人登录凭据或真实使用记录。名称仅用于描述兼容对象。
