# 使用与统计

## 窗口选择

运行装配目录下的 `desktop\Codex Studio.exe`。无参数时与 `--official` 相同。

| 参数 | 功能 |
| --- | --- |
| `--official` | 本机装配的原版窗口，使用定制的 0.177.4 应用服务 |
| `--custom` | 备用的自制窗口，使用独立听写与本地 0.177.4 服务 |
| `--stock` | 上游固定版引擎，适合对照排查，不加载本项目的指令与归档补丁 |
| `--skydive` | 通过本机原版副本请求打开 Skydive，实际可用性取决于对应客户端和账号 |

账户和聊天默认沿用 `CODEX_HOME`，未指定时为当前用户的 `.codex`。窗口偏好和本地归档位于 `%LOCALAPPDATA%\CodexPinned-0.177.4`，不同副本可能共用这个位置。切换构建版本请完整退出旧进程。

## 看用量

默认装配路径可以双击 [scripts/usage.cmd](../scripts/usage.cmd)。它使用附带的 Electron 运行时，优先展示今天的 Studio 统计，没有记录时会标注并单独读取共享历史。

也可以直接在仓库根目录调用查询脚本：

```powershell
$usage = 'desktop/resources/app/compact/usage.cjs'
node --no-warnings $usage
node --no-warnings $usage --days 7 --turns
node --no-warnings $usage --history --days 2
node --no-warnings $usage --study
node --no-warnings $usage --json
```

- 默认只统计定制服务报告的用量。`--history` 读取本机共享的原生历史，可能包含其他客户端。不会把两个来源累加。
- `--study` 在历史汇总中增加各类工具定义、技能目录和指令的新增次数及字节数。它不代表每轮完整上下文。
- `--date YYYY-MM-DD` 选择本地日期。`--days N` 包含指定日期，最长 365 天。`--thread` 按报告中的匿名会话编号过滤。
- 缓存命中率按总缓存读取除以总输入计算。未命中为输入减去缓存读取。推理已经计入输出，缓存写入也不重复加总。报告区分普通请求、前台压缩和后台压缩。只计服务已返回的用量，历史模式无法还原没有写入历史的后台请求。

## 归档与按需回读

已配对的纯文本工具结果可在发送给模型的副本中缩短。多段纯文本保留执行状态和分段顺序。失败、交互审批、混合媒体和归档回读结果跳过重复处理。工具仍按实际请求执行。遇到目录不可用、归档达到上限或验证失败时保留原文。

模型可用 `live_compact_context` 的 `help`、`list`、`find`、`read` 查询归档，在获得有效的阶段提示后使用 `fold`。如果要核对某条结果，可直接要求它回读指定行。原文以本地引擎接收到的内容为限，无法恢复外部程序已经丢弃的字节。

本机工具存档受 Windows 当前用户的 DPAPI 密钥保护。统计只保留数字、版本和匿名分组，原始工具正文另存于本地加密归档。请勿发布归档目录、密钥、日志或真实用量报告。

## 配置

编辑**装配目录**中的 `live-compact.json`，重启副本生效。仓库根目录的[同名文件](../live-compact.json)是装配默认值。

| 字段 | 默认值 | 用途 |
| --- | --- | --- |
| `mode` | `hybrid` | 混合模式；`classic` 仅小切，`penro` 入站归档与阶段折叠，`off` 关闭压缩 |
| `deduplicate` | `true` | 在混合和 Penro 模式下识别相同或连续重叠的读取结果 |
| `repeatMinBytes` | `1024` | 参加重复比较的最小正文字节数 |
| `protectPrefix` | `true` | 自动跨轮整理时先估算前缀改写代价 |
| `lazyInputs` | `true` | 按需向本地归档进程传输历史正文，延迟初始化策略 |
| `diagnosticPreview` | `true` | 在长日志预览中标注诊断和警告位置 |
| `usageStats` | `true` | 是否新增本地用量记录，与压缩开关独立 |
| `usageRetentionDays` | `60` | 新版用量记录保留时间，1–365 天 |
| `maxMB` | `256` | 本机归档原文容量上限 |
| `autoUpdate` | `true` | Live Compact 稳定策略检查，与桌面窗口更新分开 |

## 更新边界

原版界面只从本机已安装、通过检查的商店包同步指定组件，候选版本必须连接到固定引擎。桌面同步不会自动重编译 Rust 补丁。

Live Compact 随附一份离线策略。自动升级程序校验 npm 公钥签名、包摘要、内容白名单和兼容性，不执行上游安装脚本。下载增量版本需要另行安装兼容的 Phuket Switch 下载器。可在启动器环境中用 `STUDIO_PYTHON` 与 `STUDIO_DOWNLOADER` 指定解释器和下载脚本的绝对路径。缺少下载器时继续使用本地策略；不需要联网检查可将 `autoUpdate` 设为 `false`。
