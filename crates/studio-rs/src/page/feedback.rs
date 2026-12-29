//! 反馈页只提供本机静态控件。草稿、凭码和用户文字不进入通用页面返回值。
use super::*;

pub(super) fn entry(active: bool) -> String {
    let current = if active { r#"aria-current="page""# } else { "" };
    let action = bind(&go("feedback", json!({})));
    format!(
        r#"<button type="button" id="feedback-entry" class="feedback-entry" {current} {action} aria-label="反馈与建议" title="反馈与建议">
<svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true"><path d="M5.5 3h9a3 3 0 0 1 3 3v6a3 3 0 0 1-3 3H9l-4 2.5V15a3 3 0 0 1-2.5-3V6a3 3 0 0 1 3-3Z"/><path d="M6.5 7.3h7m-7 3.5h4.5"/></svg><span>反馈与建议</span></button>"#
    )
}

pub(super) fn page() -> String {
    r#"<section id="feedback-panel" aria-labelledby="feedback-title">
  <div class="title between">
    <div><h1 id="feedback-title" tabindex="-1">反馈与建议</h1><p class="muted">产品：Codex Studio。无需登录，反馈仅维护者可见。</p></div>
    <div class="line">
      <button type="button" class="btn" id="feedback-review-page" data-feedback="review-page">AI 工具评价</button>
      <button type="button" class="btn" id="feedback-switch" data-feedback="lookup-page">查询进度</button>
    </div>
  </div>
  <p id="feedback-service" class="note" role="status">正在读取本机服务设置…</p>
  <div id="feedback-edit" class="feedback-pane">
    <div id="feedback-reviews" hidden>
      <div class="between">
        <h2 id="feedback-review-heading" tabindex="-1">AI 工具评价 · 近 30 天</h2>
        <button class="btn" type="button" id="feedback-review-toggle" data-feedback="reviewToggle" disabled>开启本机统计…</button>
      </div>
      <p id="feedback-review-state" role="status" class="muted"></p>
      <p class="help">只在本机汇总。AI 可自主评价实际用过的工具，评分可能占用少量工具调用。未评不计入均分或低分。不会自动提交。</p>
      <p class="note" id="feedback-review-priority" hidden></p>
      <p class="help" id="feedback-review-measured"></p>
      <p class="help" id="feedback-review-rated"></p>
      <div class="line feedback-actions">
        <button class="btn" type="button" id="feedback-review-draft" data-feedback="reviewDraft" disabled>生成反馈草稿</button>
        <button class="link" type="button" data-feedback="reviews">刷新统计</button>
        <button class="link" type="button" id="feedback-review-clear" data-feedback="clearReviews" disabled>清除本机工具统计…</button>
      </div>
      <details class="detail" id="feedback-review-detail" open hidden>
        <summary><div><b>按工具查看</b></div><div><svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="m6 3 5 5-5 5"/></svg></div></summary>
        <div class="tablebox" tabindex="0" aria-label="工具调用与 AI 评价">
          <table>
            <thead><tr><th scope="col">工具</th><th scope="col">实际调用</th><th scope="col">AI 评价</th><th scope="col">常见反馈</th></tr></thead>
            <tbody id="feedback-review-rows"></tbody>
          </table>
        </div>
      </details>
    </div>
    <div id="feedback-editor">
    <div class="feedback-actions" id="feedback-review-title-row" hidden>
      <label for="feedback-review-subject"><b>工具评价反馈标题</b></label>
      <input class="search" type="text" id="feedback-review-subject" maxlength="100" autocomplete="off" spellcheck="false">
    </div>
    <div class="between">
      <label for="feedback-body"><b id="feedback-body-label">想反馈什么？</b></label>
      <select id="feedback-kind" aria-label="反馈类型（可选）">
        <option value="other">类型（可选）</option>
        <option value="bug" hidden>问题报告</option>
        <option value="style">回答风格</option>
        <option value="performance">卡顿或内存</option>
        <option value="usage">用量</option>
        <option value="interface">界面与安装</option>
        <option value="feature">功能建议</option>
      </select>
    </div>
    <textarea id="feedback-body" rows="6" maxlength="4000" spellcheck="false" autocomplete="off" aria-describedby="feedback-input-help feedback-count" placeholder="写一句遇到的问题或希望改进的地方，也可以自行粘贴一小段文字。"></textarea>
    <div class="between">
      <p class="caption" id="feedback-input-help">不会自动附带聊天或截图。预览时在本机处理常见敏感信息，请核对后再提交。</p>
      <span class="caption" id="feedback-count">0 / 4000</span>
    </div>
    <fieldset class="feedback-diagnostics" id="feedback-diagnostics">
      <legend>附加诊断（可选）</legend>
      <div class="line">
        <label class="checkbox"><input id="feedback-version" type="checkbox">版本信息</label>
        <label class="checkbox"><input id="feedback-performance" type="checkbox">CPU 与内存</label>
        <label class="checkbox"><input id="feedback-usage" type="checkbox">用量汇总</label>
      </div>
      <p class="help">仅在预览时读取你勾选的项目，每项都会列在预览里。</p>
    </fieldset>
    <div class="between feedback-actions">
      <div class="line" id="feedback-draft-actions">
        <button type="button" class="btn" data-feedback="save">保存草稿</button>
        <button type="button" class="link" id="feedback-restore" data-feedback="draft" hidden>恢复草稿</button>
        <button type="button" class="link" id="feedback-clear" data-feedback="clear" hidden>删除草稿…</button>
      </div>
      <button type="button" class="btn primary" data-feedback="preview">预览反馈</button>
    </div>
    <p class="help" id="feedback-draft-info">草稿只保存在本机，不会自动发送。</p>
    </div>
  </div>
  <div id="feedback-view" class="feedback-pane" hidden>
    <div class="between"><h2 tabindex="-1" id="feedback-preview-title">完整预览</h2>
      <button class="btn" type="button" data-feedback="edit">返回修改</button>
    </div>
    <p class="help" id="feedback-redaction"></p>
    <div class="note" id="feedback-extra" hidden>
      <b id="feedback-extra-label"></b>
      <pre id="feedback-extra-values" aria-labelledby="feedback-extra-label"></pre>
    </div>
    <div id="feedback-content">
      <p id="feedback-category" class="muted"></p>
      <p id="feedback-overflow" class="help" hidden>正文较长，可在下方滚动查看全文。</p>
      <pre id="feedback-markdown" tabindex="0" aria-label="反馈正文" aria-describedby="feedback-category feedback-overflow"></pre>
    </div>
    <p id="feedback-privacy" class="help">反馈先进入私有队列。只有维护者另行审核、整理并移除私人信息后，才可转为公开 Issue。</p>
    <div class="between feedback-actions">
      <div class="line">
        <button type="button" class="btn" id="feedback-copy" data-feedback="copy">复制 Markdown</button>
        <button type="button" class="btn" id="feedback-export" data-feedback="export">导出 Markdown…</button>
      </div>
      <button type="button" class="btn primary" id="feedback-send" data-feedback="send" disabled>提交反馈…</button>
    </div>
  </div>
  <div id="feedback-lookup" class="feedback-pane" hidden>
    <h2 tabindex="-1" id="feedback-query-title">凭查询码查看进度</h2>
    <p class="help">这里仅查询 Codex Studio 的反馈，不显示原文。请妥善保管查询码。</p>
    <div class="line feedback-lookup-line">
      <input type="password" id="feedback-code" maxlength="80" autocomplete="off" spellcheck="false" placeholder="FB1-…" aria-label="查询码">
      <button type="button" class="btn" data-feedback="show-code" id="feedback-show-code">显示</button>
      <button type="button" class="btn primary" data-feedback="lookup" id="feedback-query">查询进度</button>
    </div>
    <div id="feedback-receipt" class="card inset" hidden>
      <h3 id="feedback-receipt-title"></h3>
      <p class="muted" id="feedback-receipt-time"></p>
      <p id="feedback-message"></p>
      <p class="help" id="feedback-issue" hidden></p>
      <div class="line feedback-actions">
        <button class="btn" type="button" data-feedback="resolved">已解决</button>
        <button class="btn" type="button" data-feedback="open">仍有问题</button>
        <button class="link" type="button" data-feedback="copy-code">复制查询码</button>
      </div>
    </div>
    <h3 id="feedback-list-title" hidden>本机保存的查询码</h3>
    <div id="feedback-receipts"></div>
  </div>
  <p id="feedback-notice" class="note" role="status" tabindex="-1" hidden></p>
</section>"#.to_owned()
}

#[cfg(test)]
#[test]
fn no_automatic_submission_or_diagnostics() {
    let html = page();
    assert!(!html.contains(" checked") && !html.contains("type=\"file\""));
    assert!(html.contains("id=\"feedback-send\" data-feedback=\"send\" disabled"));
    assert_eq!(html.matches("type=\"checkbox\"").count(), 3);
    assert!(!html.contains("<form") && !html.contains("href="));
    assert!(html.contains("产品：Codex Studio") && !html.contains("feedback-product"));
    assert!(html.contains(r#"id="feedback-reviews" hidden"#));
    assert!(html.contains(r#"data-feedback="reviewDraft" disabled"#));
    assert!(html.contains(r#"data-feedback="reviewToggle" disabled"#));
    assert_eq!(html.matches("<textarea").count(), 1);
}
