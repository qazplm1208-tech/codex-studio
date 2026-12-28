'use strict'
// 仅在迭代时由维护者运行。只查询公开元数据；不加载上游脚本或本机 Git 凭据。
const repo = 'Tranquillitatis-Lab/dsh-live-compact'
const web = 'https://github.com/' + repo
const api = 'https://api.github.com/repos/' + repo + '/'
const original = { tag: 'v1.2.1', sha: 'fe2bd6676b541db822afed442366a5a32c9e7d0f' }
const reviewed = { tag: 'v1.3.5', sha: 'fef1c7b4549197cb38e5c0106a7253a212c5d2ac' }

async function query(path) {
  const reply = await fetch(api + path, {
    signal: AbortSignal.timeout(20000), redirect: 'error',
    headers: { Accept: 'application/vnd.github+json', 'User-Agent': 'Codex-Studio-review', 'Cache-Control': 'no-cache' }
  })
  if (!reply.ok) throw Error('GitHub 返回 HTTP ' + reply.status)
  return reply.json()
}

function commit(data) {
  if (!/^[a-f0-9]{40}$/.test(data?.sha)) throw Error('未取得完整的提交编号')
  return data.sha
}

function group(file) {
  if (/^(?:LICENSE|NOTICE|COPYING)/i.test(file)) return '许可与来源'
  if (/^(?:test[s]?\/|benchmarks?\/)|\.test\./i.test(file)) return '测试与基准'
  if (/^(?:docs\/|\.github\/)|\.md$/i.test(file)) return '文档和仓库配置'
  if (/^penro-(?:economics|route|rates|policy|fold|estimators)\./.test(file)) return '缓存和阶段收益'
  if (/^(?:penro-(?:ingress|tool-operation|subagents|inheritance)|adapter)/.test(file)) return '工具入站和线程归属'
  if (/^(?:penro-(?:evidence|vault|tables|structure|json|read|revisions)|shadow|raw)/.test(file)) return '回读和证据'
  return '其他变更，需人工核对'
}

async function changes(get, base, head) {
  if (base === head) return ['两端提交相同。']
  const pair = base + '...' + head
  const d = await get('compare/' + pair)
  if (d?.status !== 'ahead' || d.base_commit?.sha !== base || !Number.isSafeInteger(d.ahead_by)
      || d.ahead_by <= 0 || d.total_commits !== d.ahead_by || !Array.isArray(d.files)
      || d.commits?.at(-1)?.sha !== head) {
    throw Error('提交历史分叉、回退或返回不完整，需人工核对 ' + web + '/compare/' + pair)
  }
  const capped = d.files.length >= 300
  const out = ['[查看差异](' + web + '/compare/' + pair + ')：' + d.ahead_by + ' 次提交，'
    + (capped ? '至少 ' : '') + d.files.length + ' 个变更文件。']
  if (capped) out.push('**清单可能截断**：已触及 GitHub 比较接口的文件上限，须分段复查。')
  const blocks = new Map()
  const verbs = { added: '新增', removed: '删除', modified: '修改', renamed: '改名', copied: '复制' }
  for (const f of d.files) {
    if (typeof f?.filename !== 'string' || !f.filename) throw Error('文件名缺失，不能生成完整清单')
    const section = group(f.filename)
    if (!blocks.has(section)) blocks.set(section, [])
    // 上游文件名只作为纯文本列出，防止在报告中插入链接、标签或双向控制符。
    const safe = f.filename.replace(/[\p{C}\x60<>]/gu, '�')
    blocks.get(section).push('- ' + (Object.hasOwn(verbs, f.status) ? verbs[f.status] : '变更') + ' \x60' + safe + '\x60')
  }
  for (const [name, files] of blocks) out.push('', '### ' + name, '', ...files)
  return out
}

async function report(get = query, baseline = reviewed) {
  const latest = await get('releases/latest')
  const tag = latest?.tag_name
  if (typeof tag !== 'string' || !/^v\d+\.\d+\.\d+$/.test(tag)
      || latest.draft !== false || latest.prerelease !== false) throw Error('正式版标记无效')
  const release = commit(await get('commits/' + tag))
  if (tag === baseline.tag && release !== baseline.sha) throw Error('同一版本标签已改指其他提交')
  const head = commit(await get('commits/HEAD'))
  const title = (name, sha) => '[' + name + '](' + web + '/commit/' + sha + ')'
  const out = [
    '# Live Compact 迭代核对', '',
    '已审基线 ' + title(baseline.tag, baseline.sha) + '；最新正式版 [' + tag + '](' + web + '/releases/tag/' + tag + ')。',
    '仅按路径分组，不代表已经移植或可直接使用。', '', '## 正式版差异', '',
    ...(await changes(get, baseline.sha, release)),
    '', '## 正式版之后的主分支（单独评估）', '',
    ...(await changes(get, release, head))
  ]
  return out.join('\n') + '\n'
}

module.exports = { report, original, reviewed }
if (require.main === module) {
  const args = process.argv.slice(2)
  if (args.length > 1 || args.some(x => x !== '--since-port')) {
    console.error('用法：node scripts/check-compact.cjs [--since-port]')
    process.exitCode = 2
  } else {
    report(query, args.length ? original : reviewed).then(text => process.stdout.write(text))
      .catch(err => { console.error('上游更新未确认：' + err.message); process.exitCode = 1 })
  }
}
