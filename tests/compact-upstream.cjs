'use strict'
// 固定样本，不请求 GitHub，也不把报告中的上游文字当指令。
const { test } = require('node:test')
const assert = require('node:assert/strict')
const { report, reviewed } = require('../scripts/check-compact.cjs')
const newer = '1'.repeat(40)
const tip = '2'.repeat(40)

function responses(tag, sha, head = sha, modify = () => {}) {
  return async path => {
    if (path === 'releases/latest') return { tag_name: tag, draft: false, prerelease: false }
    if (path === 'commits/' + tag) return { sha }
    if (path === 'commits/HEAD') return { sha: head }
    const pair = /^compare\/([a-f0-9]{40})\.\.\.([a-f0-9]{40})$/.exec(path)
    assert.ok(pair)
    const data = {
      status: 'ahead', base_commit: { sha: pair[1] }, total_commits: 1, ahead_by: 1,
      commits: [{ sha: pair[2] }], files: [{ filename: pair[2] === tip ? 'docs/a.md' : 'penro-fold.js', status: 'modified' }]
    }
    modify(data)
    return data
  }
}

test('正式版与主分支独立判断', async () => {
  const same = await report(responses(reviewed.tag, reviewed.sha))
  assert.equal(same.match(/两端提交相同/g).length, 2)
  const [release, main] = (await report(responses('v2.0.0', newer, tip))).split('## 正式版之后')
  assert.match(release, /缓存和阶段收益/)
  assert.doesNotMatch(release, /docs\/a/)
  assert.match(main, /文档和仓库配置/)
  assert.doesNotMatch(main, /penro-fold/)
})

test('不把异常标签、同名换包、API 失败或分叉当成无更新', async () => {
  await assert.rejects(report(responses('../a?b', newer)), /标记无效/)
  await assert.rejects(report(responses(reviewed.tag, newer)), /同一版本/)
  await assert.rejects(report(async () => { throw Error('断网') }), /断网/)
  for (const bad of [{ status: 'behind' }, { files: null }, { commits: [] }, { base_commit: {} }]) {
    await assert.rejects(report(responses('v2.0.0', newer, newer, d => Object.assign(d, bad))), /人工核对/)
  }
})

test('达到文件上限须说明截断，文件名不能插入 Markdown', async () => {
  const result = await report(responses('v2.0.0', newer, newer, d => {
    d.files = Array(300).fill({ status: 'added', filename: 'a\x60\n# <img src=x>\u202e.js' })
  }))
  assert.match(result, /可能截断/)
  assert.doesNotMatch(result, /<img|\n# <|\u202e/)
})
