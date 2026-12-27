//! 窗口事件只经固定的本机操作表派发，不将面板数据或代理消息作为程序命令。
use super::*;
fn input(name: &str, label: &str) -> Question {
    Question {
        id: name.into(),
        text: label.into(),
        ..Default::default()
    }
}
fn options(v: &V) -> Vec<Choice> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let label = string(&e["label"]);
            if label.is_empty() {
                return None;
            }
            let details = string(&e["description"]);
            Some(Choice::new(
                label,
                if details.is_empty() {
                    label.to_owned()
                } else {
                    format!("{label} · {details}")
                },
            ))
        })
        .collect()
}
fn preview(v: &V) -> String {
    let s = v
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| serde_json::to_string_pretty(v).unwrap_or_default());
    if s.len() > 16384 {
        format!(
            "{}\n… 内容较大，未完整显示。",
            &s[..s.floor_char_boundary(16384)]
        )
    } else {
        s
    }
}
impl Host {
    pub(super) fn server_prompt(&self) -> Option<Prompt> {
        let q = self.core.approvals.front()?;
        let p = &q.msg["params"];
        let method = string(&q.msg["method"]);
        let owner = string(&p["threadId"]);
        let task = self
            .core
            .rows
            .iter()
            .find(|x| x.target.id == owner)
            .map(|x| x.title.as_str())
            .unwrap_or("当前会话");
        let mut questions = Vec::new();
        let (name,detail,ok)=match method{
            "item/tool/requestUserInput"=>{
                for field in p["questions"].as_array().into_iter().flatten(){
                    let label=string(&field["question"]);
                    let mut question=input(string(&field["id"]),label);
                    question.secret=flag(&field["isSecret"]);
                    question.options=options(&field["options"]);
                    questions.push(question);
                }
                ("需要你的选择",String::new(),"提交")
            }
            "item/commandExecution/requestApproval"=>("允许执行命令？",
                format!("{}\n{}\n{}",string(&p["cwd"]),string(&p["reason"]),preview(&p["command"])),"允许本次"),
            "item/fileChange/requestApproval"=>("允许修改文件？",format!("{}\n{}",string(&p["reason"]),preview(&p["grantRoot"])),"允许本次"),
            "item/permissions/requestApproval"=>("允许本轮增加权限？",format!("{}\n{}",string(&p["reason"]),preview(&p["permissions"])),"本轮允许"),
            "mcpServer/elicitation/request"=>match protocol::form_fields(p){
                Some(schema)=>{
                    for (key,field,required)in schema{
                        let title=first_choice(string(&field["title"]),key);
                        let label=if required{format!("{title}（必填）")}else{title};
                        let mut q=input(key,&label);
                        q.optional=!required;
                        if field["type"]=="boolean"{q.options=vec![Choice::new("true","是"),Choice::new("false","否")];}
                        else if let Some(vals)=field["enum"].as_array(){
                            q.options=vals.iter().filter_map(|x|x.as_str().map(|s|Choice::new(s,s))).collect();
                        }
                        questions.push(q);
                    }
                    ("工具请求信息",preview(&p["message"]),"发送")
                }
                None=>("工具请求","此请求需要使用官方窗口进行网页授权或复杂表单操作。当前请求将拒绝，可在官方窗口重试。".to_string(),"知道了")
            },
            _=>("待处理请求",preview(&p["reason"]),"关闭")
        };
        Some(Prompt {
            id: identity(&q.msg),
            title: name.to_string(),
            detail: format!("{task}\n{detail}"),
            questions,
            accept: ok.into(),
            decline: "拒绝".into(),
        })
    }
    pub(super) fn answer_ui(
        &mut self,
        id: &str,
        accepted: bool,
        answers: Vec<(String, String)>,
        d: &mut Data,
    ) {
        let values: HashMap<_, _> = answers.into_iter().collect();
        let get = |k: &str| values.get(k).map(String::as_str).unwrap_or("").trim();
        if let Some(request) = self.core.approvals.front_mut() {
            if identity(&request.msg) != id {
                return;
            }
            if accepted
                && request.msg["method"] == "mcpServer/elicitation/request"
                && protocol::form_fields(&request.msg["params"]).is_some()
                && protocol::form_answer(&request.msg["params"], &values).is_none()
            {
                self.core.toast("表单缺少必填内容或格式有误。");
                return;
            }
            request.answers = values;
            self.core.answer(accepted);
            return;
        }
        if !self.confirm.as_ref().is_some_and(|q| q.id == id) {
            return;
        }
        let Some(q) = self.confirm.take() else { return };
        if !accepted {
            return;
        }
        match q.dialog {
            Dialog::Close => {
                self.core.quitting = true;
                d.quit = true;
            }
            Dialog::FullAccess => {
                self.core.options.access = "danger-full-access".into();
                self.core.toast("已为当前会话选择完全访问权限。")
            }
            Dialog::Rename(id) => {
                let title = get("name");
                if title.is_empty() || title.chars().count() > 200 || title.contains(['\n', '\r']) {
                    self.core.toast("标题需为 1 到 200 个字符。");
                    return;
                }
                self.core.rpc(
                    "thread/name/set",
                    json!({"threadId":id,"name":title}),
                    Job::Rename(id, title.to_owned()),
                )
            }
            Dialog::Archive(id, to_archive) => {
                if self.core.active.contains_key(&id) || self.core.submitted.contains(&id) {
                    self.core.toast("任务仍在执行，稍后再归档。");
                    return;
                }
                self.core.rpc(
                    if to_archive {
                        "thread/archive"
                    } else {
                        "thread/unarchive"
                    },
                    json!({"threadId":id}),
                    Job::Archive(id, to_archive),
                );
                self.go("");
            }
            Dialog::Switch(name, value) => self.set_value(&name, value, true),
            Dialog::Number(name) => {
                if let Ok(n) = get("value").parse::<i64>() {
                    self.set_value(&name, json!(n), true)
                } else {
                    self.core.toast("请输入范围内的整数。")
                }
            }
            Dialog::Workspace => self.workspace_search(get("query")),
            Dialog::SwarmOptions => {
                let raw = get("count");
                let count = if raw.is_empty() {
                    10
                } else if let Ok(n) = raw.parse::<usize>()
                    && n > 0
                    && n < usize::MAX
                {
                    n
                } else {
                    self.core.toast("请输入正整数。");
                    return;
                };
                let nested = if get("nested") == "yes" {
                    "允许"
                } else {
                    "禁止"
                };
                let clean = self
                    .core
                    .draft
                    .text
                    .strip_prefix("[蜂群 ")
                    .and_then(|s| s.split_once("]\n"))
                    .map(|x| x.1)
                    .unwrap_or(&self.core.draft.text);
                self.core.draft.text = format!("[蜂群 并发={count} 嵌套={nested}]\n{clean}");
                self.go("");
                self.core
                    .toast("已插入可见授权行。发送后才生效，删除此行即可撤销。");
            }
            Dialog::Operation(name, params) => self.operate(name, params),
            Dialog::ConfirmVersion(mode) => self.core.update_gui(mode),
            Dialog::Configured => {
                self.core.options.access.clear();
                self.core.toast("已选择项目配置中的权限。");
            }
        }
    }
    pub(super) fn access(&mut self, value: String) {
        if value == "danger-full-access" || value.is_empty() && self.core.custom_full {
            if value.is_empty() {
                self.question(
                    Dialog::Configured,
                    "使用配置中的完全访问权限？",
                    "当前项目配置允许访问网络和任意本机文件。只在信任项目和请求时使用。",
                    "使用配置",
                    vec![],
                );
            } else {
                self.question(
                    Dialog::FullAccess,
                    "启用完全访问权限？",
                    "允许此会话使用网络并访问电脑上的任意文件。仅在信任当前工作区时使用。",
                    "完全访问",
                    vec![],
                );
            }
        } else if matches!(
            value.as_str(),
            "read-only" | "workspace-write" | "auto-review" | ""
        ) {
            self.core.options.access = value
        }
    }
    pub(super) fn pin(&mut self, id: &str) {
        if !self.core.rows.iter().any(|r| r.target.id == id) {
            return;
        }
        let pins = &mut self.core.preferences.pinned;
        if pins.iter().any(|v| v == id) {
            pins.retain(|v| v != id)
        } else {
            pins.insert(0, id.to_owned());
            pins.truncate(250);
        }
        self.core.save()
    }
    pub(super) fn open_project(&mut self, id: &str) {
        if let Some(row) = self.core.projects.iter().find(|p| p.id == id) {
            if row.roots.len() > 1 {
                self.go(&format!("folders:{id}"));
                return;
            }
            if let Some(path) = row.roots.first() {
                let t = Target {
                    cwd: path.clone(),
                    project: id.to_owned(),
                    ..Default::default()
                };
                self.core.select(t, true);
                self.go("");
                return;
            }
        }
        self.pick(true)
    }
    pub(super) fn confirm_archive(&mut self, id: String, value: bool) {
        let Some(row) = self
            .core
            .rows
            .iter()
            .chain(&self.core.hits)
            .find(|r| r.target.id == id)
        else {
            return;
        };
        let title = row.title.clone();
        self.question(
            Dialog::Archive(id, value),
            if value {
                "归档会话？"
            } else {
                "取消归档？"
            },
            &title,
            if value { "归档" } else { "恢复" },
            vec![],
        );
    }
    pub(super) fn request_close(&mut self, d: &mut Data) {
        if self.core.approvals.front().is_some() {
            self.core.toast("请先处理正在等待的请求。");
            return;
        }
        if self.core.inflight.is_some()
            || !self.core.active.is_empty()
            || !self.core.submitted.is_empty()
            || self.core.voice.active()
        {
            self.question(
                Dialog::Close,
                "仍有任务运行",
                "退出窗口将中断此窗口内尚未完成的任务和录音。",
                "退出",
                vec![],
            );
        } else if !self.core.draft.text.trim().is_empty()
            || !self.core.draft.files.is_empty()
            || !self.core.drafts.is_empty()
        {
            self.question(
                Dialog::Close,
                "有未发送的草稿",
                "草稿不会写入聊天记录，退出将丢失这些草稿。",
                "放弃并退出",
                vec![],
            );
        } else {
            self.core.quitting = true;
            d.quit = true
        }
    }
    fn set_value(&mut self, key: &str, value: V, confirmed: bool) {
        let schema = &settings::PREFS["schema"]["properties"][key];
        if !settings::matches(schema, &value) {
            self.core.toast("选项不存在或超过设置范围。");
            return;
        }
        if self.pending_setting {
            self.core.toast("正在保存上一个设置。");
            return;
        }
        if !confirmed
            && ((key == "autoProbe" || key == "idleTrim") && value == true
                || key == "quietComputer" && value == false)
        {
            let detail = match key {
                "autoProbe" => "会定期发送小型合成题，消耗订阅额度。不会上传聊天、项目或设置。",
                "quietComputer" => {
                    "关闭后，已授权的前台电脑操作工具可能使用真实鼠标、键盘和前台窗口。"
                }
                _ => "保留归档原文，压缩后续请求中的旧结果。",
            };
            self.question(
                Dialog::Switch(key.into(), value),
                "确认更改设置？",
                detail,
                "确定",
                vec![],
            );
            return;
        }
        self.pending_setting = true;
        let args = json!({"set":{(key):value}});
        let app = self.install.clone();
        self.background(move || {
            ResultEvent::Preferences(
                operations::call(&app, "studio_settings_update", &args)
                    .map(|mut r| r["values"].take()),
            )
        })
    }
    fn operate(&self, tool: &'static str, args: V) {
        let ctx = self.install.clone();
        self.background(move || match operations::call(&ctx, tool, &args) {
            Ok(v) => ResultEvent::Done(first_choice(
                string(&v["notice"]),
                "已完成，重新进入以刷新。",
            )),
            Err(e) => ResultEvent::Error(e),
        })
    }
    fn fetch(&mut self, page: &str, tool: &'static str, args: V) {
        self.go(page);
        let generation = self.generation;
        let ctx = self.install.clone();
        let name = page.to_string();
        self.background(move || {
            let result = if tool == "computer" {
                codex_studio_runtime::background_status(&ctx, &args["choose"]).map(|mut v| {
                    v["chosen"] = args["choose"].clone();
                    v
                })
            } else {
                operations::call(&ctx, tool, &args)
            };
            ResultEvent::Page {
                generation,
                name,
                result,
            }
        });
    }
    fn report(&mut self) {
        self.fetch(
            "usage",
            "studio_query",
            json!({"view":"usage","period":self.stats_filter,"detail":self.stats_view}),
        );
    }
    pub(super) fn command(&mut self, k: &str, d: &mut Data) {
        match k {
            "diff" => {
                self.go("git");
                self.core.git()
            }
            "recents" => {
                self.go("");
                self.core.refresh()
            }
            "terminal" | "open-folder" => self.open_folder(k == "terminal"),
            "workspace-search" => self.question(
                Dialog::Workspace,
                "搜索工作区文件",
                "仅查找当前目录中的文件名。跳过链接、构建目录和版本库。",
                "搜索",
                vec![input("query", "文件名或路径片段")],
            ),
            "archived" => {
                self.go("archived");
                self.core.query.clear();
                self.core.modal = Modal::Search(true);
                self.search = Some((Instant::now(), true));
            }
            "settings" => self.go("settings"),
            "resources" => self.go("performance"),
            "chart-memory" | "chart-cpu" => self.cpu_chart = k == "chart-cpu",
            "team" => self.go("swarm"),
            "voice" => self.go("voice"),
            "official" => self.core.launch("--official"),
            "dot" => self.core.launch("--dot"),
            "skydive" => self.core.launch("--skydive"),
            "check" => self.core.launch("--studio-maintenance"),
            "refresh" => {
                self.core.refresh();
                self.core.reload_profile();
                self.core.models()
            }
            "restore" => self.question(
                Dialog::ConfirmVersion("rollback"),
                "回退官方界面组件？",
                "只回退保留的上一版官方组件，不修改此窗口的聊天或 Rust 版本。",
                "确认回退",
                vec![],
            ),
            "official-check" => self.core.update_gui("manual"),
            "quota" => {
                self.go("quota");
                self.core.limits(true);
            }
            "swarm-set" => {
                let mut q = input("nested", "允许本次任务中的子代理继续派生？");
                q.options = vec![
                    Choice::new("no", "禁止（默认）"),
                    Choice::new("yes", "允许"),
                ];
                self.question(
                    Dialog::SwarmOptions,
                    "设置本次任务的蜂群",
                    "只添加一行可编辑的用户指令，不会启动任务或自动发送。",
                    "加入草稿",
                    vec![
                        Question {
                            optional: true,
                            ..input("count", "最多并行子代理数，默认 10")
                        },
                        q,
                    ],
                )
            }
            "trim" => {
                if !flag(&self.config["reduceIdleMemory"]) {
                    self.core.toast("请先开启后台空闲内存回收。");
                    return;
                }
                if let Some(m) = &self.core.timeline.recorder {
                    m.release_when_hidden();
                }
                codex_studio_runtime::monitor::release_view();
                self.core
                    .toast("已释放查询缓存。5 分钟内最小化窗口，空闲后会整理内存。");
            }
            "usage" => {
                self.stats_view = "overview".into();
                self.report()
            }
            "cache" => {
                self.stats_view = "issues".into();
                self.report()
            }
            "routes" => self.fetch(
                "routes",
                "studio_route_read",
                json!({"range":"24h","role":"all"}),
            ),
            "scan" => self.fetch(
                "routes",
                "studio_route_scan",
                json!({"range":"24h","role":"all"}),
            ),
            "snapshots" => self.fetch("snapshots", "studio_query", json!({"view":"snapshots"})),
            "tasks" => self.fetch("tasks", "studio_query", json!({"view":"tasks"})),
            "updates" => self.fetch("updates", "studio_query", json!({"view":"status"})),
            "computer" => self.fetch("computer", "computer", json!({})),
            "refresh-settings" => {
                if let Ok(cfg) = self.install.config() {
                    self.core.timeline.configure(&cfg);
                    self.config = cfg;
                    self.go("settings");
                }
            }
            "clear-index" => self.question(
                Dialog::Operation("studio_clear_index", json!({"accept":true})),
                "清除统计加速索引？",
                "不会清除聊天、归档或原始用量记录。",
                "清除",
                vec![],
            ),
            "close" => self.request_close(d),
            _ => self.subcommand(k),
        }
    }
    fn subcommand(&mut self, k: &str) {
        let Some((op, tail)) = k.split_once(':') else {
            return;
        };
        match op {
            "group"
                if tail.parse::<usize>().is_ok_and(|n| {
                    n < settings::PREFS["layout"].as_array().map_or(0, Vec::len)
                }) =>
            {
                self.go(k)
            }
            "rename" if self.core.rows.iter().any(|x| x.target.id == tail) => self.question(
                Dialog::Rename(tail.into()),
                "重命名会话",
                "请填写新的会话名称。",
                "保存",
                vec![input("name", "名称")],
            ),
            "unarchive" => self.confirm_archive(tail.into(), false),
            "folder" => {
                if let Some((id, idx)) = tail.rsplit_once(':')
                    && let Ok(pos) = idx.parse::<usize>()
                    && let Some(dir) = self
                        .core
                        .projects
                        .iter()
                        .find(|x| x.id == id)
                        .and_then(|p| p.roots.get(pos))
                {
                    self.core.select(
                        Target {
                            id: String::new(),
                            project: id.into(),
                            cwd: dir.clone(),
                        },
                        true,
                    );
                    self.go("");
                }
            }
            "toggle" if self.config[tail].is_boolean() => {
                self.set_value(tail, json!(!flag(&self.config[tail])), false)
            }
            "set" => {
                if let Some((field, value)) = tail.split_once(':') {
                    self.set_value(field, json!(value), false)
                }
            }
            "number" => {
                let spec = &settings::PREFS["schema"]["properties"][tail];
                if spec["type"] == "integer" {
                    self.question(
                        Dialog::Number(tail.to_owned()),
                        string(&spec["title"]),
                        &format!(
                            "当前 {}，可选 {} 到 {}。",
                            self.config[tail], spec["minimum"], spec["maximum"]
                        ),
                        "保存",
                        vec![input("value", "新数值")],
                    )
                }
            }
            "theme" if matches!(tail, "dark" | "light" | "system") => {
                self.core.preferences.theme = tail.to_string();
                self.theme_changed = true;
                self.core.save()
            }
            "dictation" if matches!(tail, "stream" | "once" | "local") => {
                self.core.preferences.voice = tail.to_string();
                self.core.save()
            }
            "period" if matches!(tail, "today" | "yesterday" | "week" | "month") => {
                self.stats_filter = tail.into();
                self.report()
            }
            "grouping" => {
                self.stats_view = tail.into();
                self.report()
            }
            "control" if matches!(tail, "pause" | "resume" | "revoke") => self.question(
                Dialog::Operation("studio_halt", json!({"mode":tail,"accept":true})),
                "更改后台操作状态？",
                "只影响当前用户的后台操作授权。",
                "继续",
                vec![],
            ),
            "choose-window" => self.fetch("computer", "computer", json!({"choose":tail})),
            "bind" => self.ask_binding(tail),
            "verify" => self.fetch(
                "verify",
                "studio_query",
                json!({"view":"verify","backup":tail}),
            ),
            "export" => self.question(
                Dialog::Operation("studio_export", json!({"backup":tail,"accept":true})),
                "导出备份？",
                "导出的本地备份可能包含私人对话和配置，请妥善保存。",
                "导出",
                vec![],
            ),
            "open-task" => {
                if self.page == "tasks" || self.page == "preview" {
                    self.operate("studio_open", json!({"thread":tail}))
                }
            }
            "preview" => self.fetch(
                "preview",
                "studio_query",
                json!({"view":"preview","thread":tail,"confirmed":false}),
            ),
            "continue" if self.page == "preview" && self.dynamic["digest"].is_string() => {
                let args = json!({"thread":self.dynamic["thread"],"digest":self.dynamic["digest"],"confirmed":false,"accept":true});
                self.question(
                    Dialog::Operation("studio_continue", args),
                    "以当前预览继续？",
                    "仅使用刚核对过的内容创建新会话，保留原对话。",
                    "创建",
                    vec![],
                )
            }
            "skill" if self.page == "skills" => {
                if let Some(entry) = tail
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| self.core.extensions.get(n))
                    .filter(|e| e.enabled)
                {
                    self.core.draft.text.push_str(&format!(" ${} ", entry.name));
                    self.go("")
                }
            }
            "restore-build" => self.question(
                Dialog::Operation("studio_rollback", json!({"version":tail,"accept":true})),
                "回退 Studio 程序？",
                "保存工作并退出后，还会核对上版程序和显示确认，不会回滚聊天数据库。",
                "准备回退",
                vec![],
            ),
            "cancel-job" => self.operate("studio_cancel", json!({"id":tail})),
            "attach-found" => self.attach_found(tail),
            _ => self.core.toast("当前操作不可用，请刷新后重试。"),
        }
    }
}
