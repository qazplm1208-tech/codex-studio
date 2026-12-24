# Codex Studio

Windows x64 上的非官方 Codex 桌面适配项目。它把本地引擎固定在 **0.177.4**，在本机装配桌面窗口，并提供工具结果归档、按需回读和逐响应的 Token 用量统计。

**当前版本：`0.177.4-c1`。** [下载 Windows x64 安装包](https://github.com/qazplm1208-tech/codex-studio/releases/download/v0.177.4-c1/Codex-Studio-Setup-0.177.4-c1-x64.exe) · [发布说明与 SHA-256](https://github.com/qazplm1208-tech/codex-studio/releases/tag/v0.177.4-c1)

**安装前请先安装 Microsoft Store 版 OpenAI Codex。** 安装器核验本机原版签名，再将桌面窗口、Skydive 和配套资源复制到独立的 Studio 目录。不会替换原版程序，不分发商店桌面资源或账号数据。本版安装器未签名，请先核对发布页摘要。默认复用当前用户的 Codex 配置与聊天，首次使用前请阅读[安装及卸载说明](docs/install.md)。

[构建与验证](docs/build.md) · [使用与统计](docs/usage.md) · [第三方组件及许可](THIRD_PARTY.md)

### 更新从哪里来

- **Studio 自有代码和补丁**：启动原版或备用窗口时会查询本仓库的 [GitHub 最新正式版](https://github.com/qazplm1208-tech/codex-studio/releases/latest)，发现新版本时提示。选择“下载并安装”后才下载、校验并打开向导。可以选“稍后”继续启动。源码改动见 [main 提交记录](https://github.com/qazplm1208-tech/codex-studio/commits/main/)。
- **OpenAI 原版界面和 Skydive**：继续从本机已安装的商店版读取。只有通过签名与连接检查的界面更新才会启用，GitHub 不分发这些文件。
- **Live Compact 算法**：沿用单独的策略更新流程。[配置说明](docs/usage.md)列出检查方式和关闭选项。

## 功能

| 组件 | 行为 |
| --- | --- |
| 窗口与引擎 | 默认连接本机装配的原版窗口，也保留独立的自制窗口。两者都可以使用同一套定制引擎逻辑 |
| 历史与指令 | 识别已知旧版默认模板，在发送副本中处理重复的历史指令。保留手动覆盖，不批量改历史数据库 |
| 上下文管理 | 将较长的工具正文写入本机加密归档，模型可按编号、行号或关键词取回原文 |
| 重复结果 | 命令仍然执行。对符合条件的读取，只缩短与近期结果逐字相同的长段，保留变化和原文引用 |
| 用量统计 | 区分普通响应、前台和后台压缩、主会话与子代理。单独展示缓存读取、写入和未命中输入 |
| 听写 | 自制窗口包含流式与整段转写模块；原版窗口沿用其自带能力 |
| 更新 | Studio 新版通过 GitHub 提示安装，原版界面从本机商店版同步，引擎固定，压缩策略单独更新 |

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
