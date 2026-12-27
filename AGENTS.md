# Codex Studio 迭代规则

## 每次迭代先核对官方桌面端

用户要求下一版、升版或继续迭代时执行。即使用户没有再次提醒，也要在实现前检查，发布前复核。不是定时任务。

1. 比对[上次核对记录](docs/official-tracking.md)、[官方 Windows x64 直链](https://persistent.oaistatic.com/codex-app-prod/ChatGPT-x64.msix)的 ETag 与长度，并查阅 [Codex 更新日志](https://developers.openai.com/codex/changelog/)及 [ChatGPT 更新说明](https://help.openai.com/en/articles/6825453-chatgpt-release-notes)。区分桌面功能、分批开放的服务功能及纯 CLI 更新。无法访问就标记“未确认”并重试，不能按未更新处理。
2. 发现变更，先用项目现有官方组件检查路径核对原包签名、身份、版本和摘要。在新建的隔离配置里核对功能差异，列出新增、改变、取消的功能。不要从 Microsoft Store 抽取，也不要覆盖相同版本的公开附件。
3. 正式版默认打开官方完整界面。将新增桌面功能纳入当版适配，逐项验证展示、实际操作和退出路径，保留 Dot、Skydive、权限设置和聊天。自制界面仅作为备选，不以样本截图相似代替实际功能验收。
4. 在核对记录和发行说明里标明原包版本与变更，分别写清 Studio 已实现、由官方入口完成和受账号或平台限制尚未验证的部分。验证通过再发布。不要根据桌面或 CLI 新版本擅自更换固定 0.177.4 引擎。
5. 不重启日常窗口；验证使用临时安装、合成聊天和独立桌面。仓库及发行包不包含闭源桌面文件或个人资料。
