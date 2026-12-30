// 同一份协议由 Studio 侧栏及两个引擎编译。只有侧栏写人工意见；引擎持有的票据不序列化。
// 审查记录只含独立审查员的公开结论和短文件名，不保存聊天、补丁、工具输入输出或模型推理。
use super::{Checked, Choices, UNAVAILABLE, current, location, read, revision, save, token, writer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const LIMIT: u64 = 384 * 1024;
const ROWS: usize = 32;
const TARGETS: usize = 12;
const LIFETIME_MS: i64 = 15 * 60 * 1000;
const INVALID: &str = "无法核实这次审查的公开记录，未放行写入。";
const STALE: &str = "这次审查已结束或设置已变化，请刷新后重新核对。";
const FEEDBACK: &str = "请用 1–500 字说明纠正意见，不要粘贴补丁、命令、凭据或私密内容。";
const FULL: &str = "本会话已有过多未完成的审查，请先处理待确认项。";

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn nonce() -> String { Uuid::new_v4().simple().to_string() }

fn private(text: &str) -> bool {
    if text.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}'
        | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        || text.contains(['\\','<','>','\u{0060}']) || text.starts_with('/')
    {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    ["https:", "http:", ":/", "../", "/users/", "/home/", "/root/", "/mnt/", "/tmp/",
        "diff --git", "*** begin patch", "*** update file", "@@", "exec_command", "apply_patch",
        "write_stdin", "tool_call", "commandline", "get-content ", "set-content ", "powershell -",
        "git -c ", "git reset ", "authorization:", "bearer ", "sk-proj-", "ghp_", "github_pat_",
        "private key", "password=", "password:", "access_token", "api_key", "api-key:", "x-api-key",
        "token=", "密钥：", "密码：", "思维链", "推理过程", "chain of thought", "reasoning_content"]
        .iter().any(|s| lower.contains(s))
        || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|part|
            part.len() >= 24 && part.bytes().any(|b|b.is_ascii_digit()))
}

fn safe(text: &str, cap: usize) -> bool {
    text.chars().count() <= cap && !private(text)
}

pub(crate) fn feedback_text(text: &str) -> Checked<String> {
    let clean = text.trim().replace("\r\n","\n").replace(['\r','\n']," ");
    if clean.is_empty() || !safe(&clean,500) { return Err(FEEDBACK); }
    Ok(clean)
}

fn target(name: &str) -> bool {
    if name.is_empty() || name.len() > 240 || private(name) || name.contains('@') { return false; }
    let path = match name.split_once(':') {
        None => name,
        Some((path,line)) if !line.is_empty() && line.len() <= 9
            && line.bytes().all(|c| c.is_ascii_digit()) => path,
        _ => return false,
    };
    path.split('/').all(|part| {
        let lower = part.to_ascii_lowercase();
        !part.is_empty() && part != "." && part != ".." && !part.ends_with([' ','.'])
            && !lower.starts_with(".env")
            && !matches!(lower.as_str(),".git"|".ssh"|".aws"|".npmrc"|".netrc"|"id_rsa"|"id_ed25519"
                |"credentials"|"auth.json"|"secrets.json"|"edit-scope-v1"|"change-review-v1")
            && ![".pem",".pfx",".p12",".key"].iter().any(|s|lower.ends_with(s))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="lowercase")]
enum Status { Checking, Waiting, Approved, Rejected, Uncertain, Cancelled, Corrected, Confirmed }

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    kind: String,
    state: Status,
    at: i64,
    basis: String,
    reason: String,
    suggestion: String,
    feedback: String,
    targets: Vec<String>,
}

impl Item {
    fn valid(&self) -> bool {
        token(&self.id) && matches!(self.kind.as_str(),"change"|"scope") && self.at > 0
            && safe(&self.basis,240) && safe(&self.reason,240) && safe(&self.suggestion,180)
            && safe(&self.feedback,500) && self.targets.len() <= TARGETS
            && self.targets.iter().all(|p|target(p))
    }

    // 人工答复只能改变状态和意见，不能交换两条审查的公开依据、时间或目标。
    fn content(&self) -> Checked<[u8;32]> {
        let bytes = serde_json::to_vec(&(&self.id,&self.kind,self.at,&self.basis,
            &self.reason,&self.suggestion,&self.targets)).map_err(|_|INVALID)?;
        Ok(Sha256::digest(bytes).into())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    item: Item,
    version: String,
    binding: String,
    active: bool,
    claimed: bool,
    // 公开状态只描述界面，不是手工确认的凭据。收据仅由可信侧栏在等待态签发。
    receipt: Option<String>,
}

impl Entry {
    fn close(&mut self) {
        if matches!(self.item.state,Status::Checking|Status::Waiting)
            || self.item.state == Status::Confirmed && !self.claimed
        {
            self.item.state = Status::Cancelled;
            self.receipt = None;
        }
        self.active = false;
    }

    fn valid(&self) -> bool {
        self.item.valid() && revision(&self.version)
            && self.binding.len()==64 && self.binding.bytes().all(|c|c.is_ascii_hexdigit())
            && (!self.claimed || self.item.state == Status::Confirmed)
            && match &self.receipt {
                Some(value) => self.item.state==Status::Confirmed && token(value),
                None => self.item.state!=Status::Confirmed,
            }
            && match self.item.state {
                Status::Checking => self.active && self.item.reason.is_empty()
                    && self.item.basis.is_empty() && self.item.suggestion.is_empty(),
                Status::Waiting => self.active && self.item.kind=="change",
                Status::Confirmed => self.item.kind=="change" && (self.active || self.claimed),
                Status::Cancelled => !self.active,
                Status::Corrected => !self.active && !self.item.feedback.is_empty(),
                _ => true,
            }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    v: u8,
    key: String,
    series: String,
    correction: String,
    feedback: String,
    items: Vec<Entry>,
}

fn path(home: &Path, choices: &Choices) -> PathBuf {
    home.join(super::DIRECTORY).join(format!("{}.rail.json",choices.key))
}

impl Book {
    fn empty(choices: &Choices) -> Self {
        Self { v:1, key:choices.key.clone(), series:choices.series().to_owned(),
            correction:nonce(), feedback:String::new(), items:Vec::new() }
    }

    fn valid(&self, key: &str) -> bool {
        let mut ids = HashSet::new();
        self.v == 1 && self.key == key && revision(&self.series) && token(&self.correction)
            && safe(&self.feedback,500) && self.items.len()<=ROWS
            && self.items.iter().all(|e|e.valid() && ids.insert(&e.item.id))
    }

    fn load(home: &Path, choices: &Choices) -> Checked<Self> {
        if choices.review.is_none() { return Err(STALE); }
        let Some(bytes) = read(&path(home,choices),LIMIT)? else {return Ok(Self::empty(choices))};
        let mut book: Self = serde_json::from_slice(&bytes).map_err(|_|INVALID)?;
        if !book.valid(&choices.key) { return Err(INVALID); }
        if book.series != choices.series() {return Ok(Self::empty(choices));}
        let time = now();
        for entry in &mut book.items {
            if entry.active && (entry.version != choices.version("review")
                || !(0..LIFETIME_MS).contains(&time.saturating_sub(entry.item.at)))
            {
                entry.close();
            }
        }
        Ok(book)
    }

    fn save(&self, home: &Path, thread: &str, choices: &Choices) -> Checked<()> {
        if !self.valid(&choices.key) || self.series != choices.series() {return Err(INVALID);}
        if current(home,thread)? != *choices {return Err(STALE);}
        save(&path(home,choices),self,LIMIT)?;
        if current(home,thread)? != *choices {return Err(STALE);}
        Ok(())
    }

    fn public(&self) -> Checked<serde_json::Value> {
        serde_json::to_value(self.items.iter().map(|e|&e.item).collect::<Vec<_>>()).map_err(|_|INVALID)
    }

    fn reply(&mut self, id: &str, action: &str, feedback: &str) -> Checked<()> {
        let text = if action=="correct" || !feedback.trim().is_empty() {
            feedback_text(feedback)?
        } else {String::new()};
        let row = self.items.iter_mut().find(|r|r.item.id==id).ok_or(STALE)?;
        let state = row.item.state;
        match action {
            "approve" if state==Status::Waiting && row.active => {
                row.item.state=Status::Confirmed;
                row.receipt=Some(nonce());
            }
            "reject" if state==Status::Waiting && row.active => {
                row.item.state=Status::Rejected;
                row.active=false;
            }
            "correct" if !matches!(state,Status::Cancelled|Status::Corrected) => {
                row.item.state=Status::Corrected;
                row.active=false;
                row.claimed=false;
                row.receipt=None;
            }
            _ => return Err(STALE),
        }
        row.item.feedback=text.clone();
        if action=="correct" || action=="reject" && !text.is_empty() {
            self.feedback=text;
            self.correction=nonce();
            // 同一会话中，基于旧反馈的其他并行审查也必须重开，不能继续同意旧结论。
            for entry in &mut self.items {
                if entry.active {entry.close();}
            }
        }
        Ok(())
    }
}

// 只读请求不创建目录、锁或偏好。一次回应只返回同一版本的条目，不透出内部票据字段。
pub(crate) fn items(home: &Path, thread: &str, choices: &Choices) -> Checked<serde_json::Value> {
    if current(home,thread)? != *choices {return Err(STALE);}
    if choices.review.is_none() { return Ok(serde_json::Value::Array(Vec::new())); }
    let result = Book::load(home,choices)?.public()?;
    if current(home,thread)? != *choices {return Err(STALE);}
    Ok(result)
}

// 入口只接收已由本机侧栏校验的根会话。未经核对的文件名、路径和工具请求均不参与寻址。
pub(crate) fn answer(home:&Path,thread:&str,version:&str,id:&str,action:&str,feedback:&str)
    -> Checked<(Choices,serde_json::Value)>
{
    let _writer=writer(home,thread)?;
    let choices=current(home,thread)?;
    if !revision(version) || choices.version("review")!=version || !token(id) {return Err(STALE);}
    let mut book=Book::load(home,&choices)?;
    book.reply(id,action,feedback)?;
    let result=book.public()?;
    book.save(home,thread,&choices)?;
    Ok((choices,result))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State { Done, Waiting, Confirmed, Rejected, Recheck(String) }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase { Checking, Waiting, Done(Status), Closed }

struct Local {
    phase: Phase,
    content: [u8;32],
    receipt: Option<String>,
}

pub(crate) struct Ticket {
    home: PathBuf,
    thread: String,
    choices: Choices,
    id: String,
    binding: String,
    correction: String,
    local: Mutex<Local>,
}

impl Ticket {
    pub(crate) fn open(thread:&str,turn:&str,revision:&str,kind:&str,targets:Vec<String>) -> Checked<Self> {
        let home=std::env::var_os("CODEX_STUDIO_LC_HOME").map(PathBuf::from).ok_or(UNAVAILABLE)?;
        Self::open_at(&home,thread,turn,revision,kind,targets)
    }

    pub(crate) fn open_at(home:&Path,thread:&str,turn:&str,version:&str,kind:&str,targets:Vec<String>)
        -> Checked<Self>
    {
        if turn.trim().is_empty() || turn.len()>256 || turn.chars().any(char::is_control)
            || !matches!(kind,"change"|"scope") || !revision(version) || targets.len()>TARGETS
        {
            return Err(INVALID);
        }
        let _writer=writer(home,thread)?;
        let choices=current(home,thread)?;
        if choices.version("review")!=version { return Err(STALE); }
        let mut book=Book::load(home,&choices)?;
        if book.items.len()>=ROWS {
            // 从不挤掉未完成的确认，也不挤掉尚在最终写入核验中的票。
            let index=book.items.iter().position(|e|!e.active).ok_or(FULL)?;
            book.items.remove(index);
        }
        let id=nonce();
        let binding=format!("{:x}",Sha256::digest(format!("studio-review-row-1\0{thread}\0{turn}\0{version}\0{id}")));
        let targets=targets.into_iter().enumerate().map(|(i,path)| {
            if target(&path) {path} else {format!("文件 {}",i+1)}
        }).collect();
        let item=Item {id:id.clone(),kind:kind.to_owned(),state:Status::Checking,at:now(),
            basis:String::new(),reason:String::new(),suggestion:String::new(),
            feedback:String::new(),targets};
        let content=item.content()?;
        book.items.push(Entry {item,version:version.to_owned(),binding:binding.clone(),active:true,claimed:false,receipt:None});
        book.save(home,thread,&choices)?;
        Ok(Self {home:home.to_owned(),thread:thread.to_owned(),choices,id,binding,correction:book.correction,
            local:Mutex::new(Local {phase:Phase::Checking,content,receipt:None})})
    }

    fn read(&self, local:&Local) -> Checked<(Book,usize)> {
        if local.phase==Phase::Closed || current(&self.home,&self.thread)?!=self.choices {return Err(STALE);}
        let book=Book::load(&self.home,&self.choices)?;
        let index=book.items.iter().position(|entry|entry.item.id==self.id).ok_or(STALE)?;
        let row=&book.items[index];
        if row.binding!=self.binding || row.version!=self.choices.version("review")
            || row.item.content()?!=local.content || current(&self.home,&self.thread)?!=self.choices
        {
            return Err(STALE);
        }
        Ok((book,index))
    }

    pub(crate) fn feedback(&self) -> Checked<Option<String>> {
        let local=self.local.lock().map_err(|_|INVALID)?;
        let (book,i)=self.read(&local)?;
        if book.correction!=self.correction || !book.items[i].active {return Err(STALE);}
        Ok((!book.feedback.is_empty()).then_some(book.feedback))
    }

    pub(crate) fn current(&self) -> bool {
        let Ok(local)=self.local.lock() else {return false};
        let Ok((book,i))=self.read(&local) else {return false};
        let row=&book.items[i];
        if !row.active || book.correction!=self.correction {return false;}
        match local.phase {
            Phase::Checking => row.item.state==Status::Checking,
            Phase::Waiting => matches!(row.item.state,Status::Waiting|Status::Confirmed) && !row.claimed,
            Phase::Done(status) => row.item.state==status && (status!=Status::Confirmed
                || row.claimed && local.receipt.is_some() && row.receipt==local.receipt),
            Phase::Closed => false,
        }
    }

    fn recheck(local:&mut Local, book:&Book) -> Checked<State> {
        local.phase=Phase::Closed;
        if book.feedback.is_empty() {return Err(STALE);}
        Ok(State::Recheck(book.feedback.clone()))
    }

    pub(crate) fn publish(&self,decision:&str,basis:&str,reason:&str,suggestion:&str,eligible:bool)
        -> Checked<State>
    {
        let mut local=self.local.lock().map_err(|_|INVALID)?;
        if local.phase!=Phase::Checking {return Err(STALE);}
        let _writer=writer(&self.home,&self.thread)?;
        let (mut book,i)=self.read(&local)?;
        if book.correction!=self.correction {return Self::recheck(&mut local,&book);}
        local.phase=Phase::Closed;
        let entry=&mut book.items[i];
        if !entry.active || entry.item.state!=Status::Checking {return Err(STALE);}
        let state=match decision {
            "allow" if self.choices.wait && entry.item.kind=="change" => {
                if !eligible {return Err(INVALID);}
                Status::Waiting
            }
            "allow" => Status::Approved,
            "revise" => Status::Rejected,
            "uncertain" => Status::Uncertain,
            _ => return Err(INVALID),
        };
        entry.item.state=state;
        entry.item.basis=basis.to_owned();
        entry.item.reason=reason.to_owned();
        entry.item.suggestion=suggestion.to_owned();
        if !entry.item.valid() {return Err(INVALID);}
        let content=entry.item.content()?;
        // 保存、回读和版本复验成功之后才交付可用的结果。
        book.save(&self.home,&self.thread,&self.choices)?;
        local.content=content;
        if state==Status::Waiting {
            local.phase=Phase::Waiting;
            Ok(State::Waiting)
        } else {
            local.phase=Phase::Done(state);
            Ok(State::Done)
        }
    }

    pub(crate) fn poll(&self) -> Checked<State> {
        let mut local=self.local.lock().map_err(|_|INVALID)?;
        let _writer=writer(&self.home,&self.thread)?;
        let (mut book,i)=self.read(&local)?;
        let row=&book.items[i];
        if local.phase==Phase::Waiting && row.item.state==Status::Rejected {
            local.phase=Phase::Closed;
            return Ok(State::Rejected);
        }
        if book.correction!=self.correction {return Self::recheck(&mut local,&book);}
        if local.phase!=Phase::Waiting || !row.active || row.claimed {return Err(STALE);}
        match row.item.state {
            Status::Waiting => Ok(State::Waiting),
            Status::Confirmed => {
                // 一张票只能领取一次。持久化失败也不给写入许可，等待入口自行撤销。
                local.phase=Phase::Closed;
                local.receipt=Some(row.receipt.clone().ok_or(INVALID)?);
                book.items[i].claimed=true;
                book.save(&self.home,&self.thread,&self.choices)?;
                local.phase=Phase::Done(Status::Confirmed);
                Ok(State::Confirmed)
            }
            _ => Err(STALE),
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        // 异常关闭时不重建被删的文件；正常结束及时释放槽位，进程崩溃由过期校验兜底。
        let Ok(_writer)=writer(&self.home,&self.thread) else {return};
        if current(&self.home,&self.thread).ok().as_ref()!=Some(&self.choices) {return;}
        let Ok(mut book)=Book::load(&self.home,&self.choices) else {return};
        let Some(entry)=book.items.iter_mut().find(|e|e.item.id==self.id && e.binding==self.binding)
            else {return};
        if entry.active {
            entry.close();
            let _=book.save(&self.home,&self.thread,&self.choices);
        }
    }
}
