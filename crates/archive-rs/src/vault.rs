//! 沿用原有 history.sqlite 表和 archive.key，不做破坏性迁移。
mod feedback;
use crate::config::Settings;
use crate::crypto::VaultKey;
use crate::util::{Error, Result, hash, head, home_check, now, regular, tokens};
use crate::write_gate::{Gate, Lease};
use chrono::{Days, Local};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, Transaction, TransactionBehavior, params,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};

const BUSY_TIMEOUT: Duration = Duration::from_millis(800);
const MAX_STATE_BYTES: usize = 64 * 1024;

pub struct Vault {
    pub db: Connection,
    pub key: VaultKey,
    gate: Gate,
}

// 出错返回时先回滚事务再归还写入位置。成功提交也保持该顺序。
pub struct CoordinatedWrite<'a> {
    tx: Transaction<'a>,
    _lease: Lease<'a>,
}
impl std::ops::Deref for CoordinatedWrite<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.tx
    }
}
impl CoordinatedWrite<'_> {
    pub fn commit(self) -> Result<()> {
        self.tx.commit()?;
        Ok(())
    }
}

#[derive(Default)]
pub struct State {
    pub paused: bool,
    pub force: bool,
    pub reads: usize,
    pub last: Value,
    pub usage: Value,
    pub grant: Value,
}

#[derive(Deserialize, Serialize)]
pub struct Body {
    pub raw: String,
    pub preview: String,
    // 阶段覆盖层不替换既有预览。撤销备忘、关功能或回退旧版本都可直接恢复。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<crate::checkpoint::Link>,
}

pub struct Record {
    pub name: String,
    pub id: String,
    pub tool: String,
    pub kind: String,
    pub visible: String,
    pub source: String,
    pub after: usize,
    pub payload: Vec<u8>,
}

// 先在 SQLite 内判断长度。损坏的超大 BLOB 不会先被完整复制到 Rust 堆。
// 用空 BLOB 保持“原件存在但校验失败”的语义，避免被当成新内容覆盖。
macro_rules! records {
    ($suffix:literal) => {
        concat!(
            "SELECT ref,callId,tool,kind,visibleHash,sourceHash,afterCount,",
            "CASE WHEN typeof(payload)='blob' AND length(payload) BETWEEN 28 AND 67174400 ",
            "THEN payload ELSE X'' END AS payload FROM archive ",
            $suffix
        )
    };
}
pub const BY_TARGET: &str = records!(
    "WHERE thread=?1 AND (ref=?2 OR callId=?3) ORDER BY (ref=?2) DESC, ts DESC,rowid DESC LIMIT 1"
);
pub const THREAD_RECORDS: &str = records!("WHERE thread=? ORDER BY ts DESC,rowid DESC");

pub struct Write<'a> {
    pub name: &'a str,
    pub id: &'a str,
    pub tool: &'a str,
    pub kind: &'a str,
    pub visible: &'a str,
    pub raw: &'a str,
    pub preview: &'a str,
    pub before: usize,
}

impl Record {
    pub fn row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            name: row.get("ref")?,
            id: row.get("callId")?,
            tool: row.get("tool")?,
            kind: row.get("kind")?,
            visible: row.get("visibleHash")?,
            source: row.get("sourceHash")?,
            after: row.get::<_, u32>("afterCount")? as usize,
            payload: row.get("payload")?,
        })
    }

    pub fn decode(&self, key: &VaultKey, thread: &str) -> Result<Body> {
        let original: Body = key.unpack(&self.payload, &format!("{thread}/{}", self.name))?;
        if hash(&original.raw) != self.source {
            return Err(Error("原文验证失败"));
        }
        Ok(original)
    }
}

fn decode(value: Option<String>) -> Result<Value> {
    match value {
        Some(text) if text.len() <= MAX_STATE_BYTES => Ok(serde_json::from_str(&text)?),
        Some(_) => Err(Error("归档状态记录异常，已保留原文")),
        None => Ok(Value::Null),
    }
}

impl Vault {
    pub fn open(home: &Path) -> Result<Self> {
        home_check(home)?;
        for file in [
            "history.sqlite",
            "history.sqlite-wal",
            "history.sqlite-shm",
            "history.sqlite-journal",
        ] {
            regular(&home.join(file))?;
        }
        let key = VaultKey::open(home)?;
        let file = home.join("history.sqlite");
        // 多窗口从空库并发进入时，SQLite 切换 WAL 的读锁升级可直接返回 BUSY，
        // 不一定进入 busy_timeout。先释放失败的连接，再有限等待，避免相互持锁。
        let start = Instant::now();
        let mut delay = Duration::from_millis(8);
        loop {
            match Self::open_database(&file) {
                Ok(db) => {
                    return Ok(Self {
                        db,
                        key,
                        gate: Gate::open(home),
                    });
                }
                Err(e)
                    if matches!(
                        e.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    ) && start.elapsed() < BUSY_TIMEOUT =>
                {
                    std::thread::sleep(delay);
                    delay = (delay * 2).min(Duration::from_millis(96));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn open_database(file: &Path) -> rusqlite::Result<Connection> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let db = Connection::open_with_flags(file, flags)?;
        db.busy_timeout(Duration::from_millis(80))?;
        db.set_prepared_statement_cache_capacity(28);
        db.execute_batch(
            "PRAGMA trusted_schema=OFF;
             PRAGMA journal_mode=WAL;
             PRAGMA synchronous=FULL;
             PRAGMA foreign_keys=ON;
             PRAGMA temp_store=MEMORY;
             CREATE TABLE IF NOT EXISTS local_usage_v1 (
                day TEXT PRIMARY KEY, projections INTEGER NOT NULL, bytes INTEGER NOT NULL,
                reused INTEGER NOT NULL, blocked INTEGER NOT NULL, diagnostics INTEGER NOT NULL, reloaded INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS config (id INTEGER PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS state (
                thread TEXT PRIMARY KEY, paused INTEGER NOT NULL DEFAULT 0, forceCut INTEGER NOT NULL DEFAULT 0,
                last TEXT, usage TEXT, reads INTEGER NOT NULL DEFAULT 0, grantData TEXT, modified INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS recall_feedback_v1 (
                thread TEXT PRIMARY KEY, body BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS archive (
                thread TEXT NOT NULL, ref TEXT NOT NULL, callId TEXT NOT NULL, tool TEXT NOT NULL,
                kind TEXT NOT NULL, kindOrigin TEXT NOT NULL, visibleHash TEXT NOT NULL, sourceHash TEXT NOT NULL,
                bytes INTEGER NOT NULL, beforeCount INTEGER NOT NULL, afterCount INTEGER NOT NULL, payload BLOB NOT NULL,
                foldId TEXT, ts INTEGER NOT NULL, PRIMARY KEY(thread,ref), UNIQUE(thread,callId,visibleHash));
             CREATE INDEX IF NOT EXISTS archive_time ON archive(thread,ts DESC);
             CREATE TABLE IF NOT EXISTS task_cards (
           thread TEXT NOT NULL, id TEXT NOT NULL, body BLOB NOT NULL, stamp TEXT NOT NULL,
           ts INTEGER NOT NULL, PRIMARY KEY(thread,id), UNIQUE(thread,stamp));
         CREATE INDEX IF NOT EXISTS task_cards_time ON task_cards(thread,ts DESC);
         CREATE TABLE IF NOT EXISTS folds (
                thread TEXT NOT NULL, ref TEXT NOT NULL, members TEXT NOT NULL, summary BLOB NOT NULL,
                ts INTEGER NOT NULL, PRIMARY KEY(thread,ref));"
        )?;
        db.busy_timeout(BUSY_TIMEOUT)?;
        Ok(db)
    }

    pub fn transaction(&self) -> Result<CoordinatedWrite<'_>> {
        let lease = self.gate.enter()?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        Ok(CoordinatedWrite { tx, _lease: lease })
    }
    pub fn mark_read(&self, thread: &str) -> Result<()> {
        let _lease = self.gate.enter()?;
        self.db
            .execute("UPDATE state SET reads=reads+1 WHERE thread=?", [thread])?;
        Ok(())
    }

    pub fn settings(&self) -> Result<Settings> {
        let s = self
            .db
            .prepare_cached("SELECT data FROM config WHERE id=1")?
            .query_row([], |row| row.get::<_, String>(0))
            .optional()?;
        Ok(Settings::default().patch(&decode(s)?))
    }

    pub fn configure(&self, cfg: &Settings) -> Result<()> {
        // 新窗口第一次读取相同配置时不申请写锁。确有更改则进入事务，再检查一次。
        if self.settings()? == *cfg {
            return Ok(());
        }
        let tx = self.transaction()?;
        if self.settings()? != *cfg {
            tx.execute(
                "INSERT OR REPLACE INTO config(id,data) VALUES(1,?)",
                [serde_json::to_string(cfg)?],
            )?;
            tx.execute(
                "UPDATE state SET grantData=NULL WHERE grantData IS NOT NULL",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn ensure(&self, thread: &str) -> Result<()> {
        self.db
            .prepare_cached("INSERT OR IGNORE INTO state(thread) VALUES(?)")?
            .execute([thread])?;
        Ok(())
    }

    pub fn paused(&self, thread: &str) -> Result<bool> {
        Ok(self
            .db
            .prepare_cached("SELECT paused FROM state WHERE thread=?")?
            .query_row([thread], |r| r.get(0))
            .optional()?
            .unwrap_or(false))
    }

    pub fn state(&self, thread: &str) -> Result<State> {
        let mut stmt = self.db.prepare_cached(
            "SELECT paused, forceCut, reads, last, usage, grantData FROM state WHERE thread=?",
        )?;
        let mut iter = stmt.query([thread])?;
        let Some(r) = iter.next()? else {
            return Ok(State::default());
        };
        Ok(State {
            paused: r.get(0)?,
            force: r.get(1)?,
            reads: r.get::<_, u32>(2)? as usize,
            last: decode(r.get(3)?)?,
            usage: decode(r.get(4)?)?,
            grant: decode(r.get(5)?)?,
        })
    }

    pub fn control(&self, thread: &str, action: &str) -> Result<()> {
        let tx = self.transaction()?;
        self.ensure(thread)?;
        match action {
            "pause" | "resume" | "compact" => {
                tx.execute(
                    "UPDATE state SET paused=?,forceCut=?,grantData=NULL WHERE thread=?",
                    params![action == "pause", action == "compact", thread],
                )?;
            }
            _ => return Err(Error("未知上下文操作")),
        }
        tx.commit()?;
        Ok(())
    }

    pub fn usage(&self, thread: &str, sample: &Value) -> Result<()> {
        if !sample["last"].is_object() {
            return Ok(());
        }
        let _lease = if self.db.is_autocommit() {
            Some(self.gate.enter()?)
        } else {
            None
        };
        let mut value = json!({});
        for k in [
            "inputTokens",
            "cachedInputTokens",
            "cacheWriteInputTokens",
            "outputTokens",
            "totalTokens",
        ] {
            value[k] = json!(sample["last"][k].as_u64().unwrap_or(0).min(1_000_000_000));
        }
        value["window"] = json!(
            sample["modelContextWindow"]
                .as_u64()
                .unwrap_or(0)
                .min(100_000_000)
        );
        self.db
            .prepare_cached(
                "INSERT INTO state(thread,usage,modified) VALUES (?,?,?)
             ON CONFLICT(thread) DO UPDATE SET usage=excluded.usage,modified=excluded.modified",
            )?
            .execute(params![thread, value.to_string(), now() as i64])?;
        Ok(())
    }

    pub fn store_stats(&self, thread: &str, stats: &Value, grant: Option<&Value>) -> Result<()> {
        self.db
            .prepare_cached(
                "UPDATE state SET last=?,modified=?,forceCut=0,grantData=? WHERE thread=?",
            )?
            .execute(params![
                stats.to_string(),
                now() as i64,
                grant.map(Value::to_string),
                thread
            ])?;
        Ok(())
    }

    pub fn failed(&self, thread: &str) {
        // 锁冲突已经等待过一次，不允许次级错误记录再阻塞引擎。
        // 此服务按单行串行执行，本连接在下次处理之前恢复正常等待预算。
        let Some(_lease) = self.gate.try_enter() else {
            return;
        };
        if self.db.busy_timeout(Duration::ZERO).is_err() {
            return;
        }
        let info =
            json!({"at":now(),"reason":"归档或策略异常，本次保留完整原文","fault":true,"saved":0});
        let _ = self.db.execute(
            "INSERT INTO state(thread,last,modified) VALUES(?,?,?) ON CONFLICT(thread) DO UPDATE SET
                last=excluded.last,grantData=NULL,modified=excluded.modified",
            params![thread,info.to_string(),now() as i64],
        );
        let _ = self.db.busy_timeout(BUSY_TIMEOUT);
    }

    pub fn measure(&self, stats: &Value, days: usize, last_date: &mut String) -> Result<()> {
        let today = Local::now().date_naive();
        let date = today.to_string();
        self.db.prepare_cached(
            "INSERT INTO local_usage_v1 VALUES(?,1,?,?,?,?,?) ON CONFLICT(day) DO UPDATE SET
             projections=projections+1,bytes=bytes+excluded.bytes,reused=reused+excluded.reused,
             blocked=blocked+excluded.blocked,diagnostics=diagnostics+excluded.diagnostics,reloaded=reloaded+excluded.reloaded")?
            .execute(params![date, stats["wire"]["total"].as_i64().unwrap_or(0),
                stats["wire"]["reused"].as_i64().unwrap_or(0),stats["protectedPrefix"]==true,
                stats["diagnostics"].as_i64().unwrap_or(0),stats["refill"]==true])?;
        if *last_date != date {
            let first = today
                .checked_sub_days(Days::new(days.saturating_sub(1) as u64))
                .unwrap_or(today);
            self.db.execute(
                "DELETE FROM local_usage_v1 WHERE day<?",
                [first.to_string()],
            )?;
            *last_date = date;
        }
        Ok(())
    }

    pub fn total_bytes(&self) -> Result<usize> {
        Ok((self
            .db
            .prepare_cached("SELECT (SELECT COALESCE(SUM(bytes),0) FROM archive) + (SELECT COALESCE(SUM(length(body)),0) FROM task_cards)")?
            .query_row([], |r| r.get::<_, i64>(0))?
            .max(0) as usize)
            .saturating_add(self.evidence_bytes()?))
    }

    pub fn by_id(&self, thread: &str, id: &str, digest: &str) -> Result<Option<Record>> {
        Ok(self
            .db
            .prepare_cached(records!("WHERE thread=? AND callId=? AND visibleHash=?"))?
            .query_row(params![thread, id, digest], Record::row)
            .optional()?)
    }

    pub fn by_ref(&self, thread: &str, name: &str) -> Result<Record> {
        self.db
            .prepare_cached(records!("WHERE thread=? AND ref=?"))?
            .query_row(params![thread, name], Record::row)
            .optional()?
            .ok_or(Error("此会话未找到对应原文"))
    }

    pub fn write(&self, thread: &str, item: Write<'_>) -> Result<()> {
        self.write_linked(thread, item, None)
    }

    pub fn write_linked(
        &self,
        thread: &str,
        item: Write<'_>,
        phase: Option<&crate::checkpoint::Link>,
    ) -> Result<()> {
        #[derive(Serialize)]
        struct Pair<'a> {
            raw: &'a str,
            preview: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            phase: Option<&'a crate::checkpoint::Link>,
        }
        let data = Pair {
            raw: item.raw,
            preview: item.preview,
            phase,
        };
        let aad = format!("{thread}/{}", item.name);
        let encrypted = self.key.pack(&data, &aad)?;
        let source = hash(item.raw);
        self.db.prepare_cached(
            "INSERT INTO archive(thread,ref,callId,tool,kind,kindOrigin,visibleHash,sourceHash,bytes,beforeCount,afterCount,payload,ts)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)")?
            .execute(params![thread,item.name,item.id,head(item.tool,110),item.kind,item.kind,item.visible,source,
                item.raw.len() as i64,item.before as i64,tokens(item.preview) as i64,encrypted,now() as i64])?;
        // 所有写入均在同一事务内。先解密数据库中真正写入的字节，再将预览交回引擎。
        let record = self
            .by_id(thread, item.id, item.visible)?
            .ok_or(Error("写后复核缺少归档"))?;
        let verified = record.decode(&self.key, thread)?;
        if verified.raw != item.raw
            || verified.preview != item.preview
            || record.name != item.name
            || verified.phase.as_ref() != phase
        {
            return Err(Error("归档写后复核失败"));
        }
        Ok(())
    }

    pub fn status(&self, thread: &str, cfg: &Settings) -> Result<Value> {
        let info = self.state(thread)?;
        let mut stats = self.db.query_row(
            "SELECT count(*),COALESCE(sum(bytes),0),COALESCE(sum(beforeCount-afterCount),0),
                COALESCE(sum(kindOrigin='ingress'),0),COALESCE(sum(kindOrigin='cut'),0),
                COALESCE(sum(kindOrigin='repeat'),0),COALESCE(sum(kindOrigin='overlap'),0),COALESCE(sum(kindOrigin='delta'),0)
             FROM archive WHERE ?1='' OR thread=?1", [thread],
            |r| Ok(json!({
                "count":r.get::<_,i64>(0)?, "bytes":r.get::<_,i64>(1)?, "saved":r.get::<_,i64>(2)?,
                "ingress":r.get::<_,i64>(3)?, "cut":r.get::<_,i64>(4)?, "repeats":r.get::<_,i64>(5)?,
                "overlaps":r.get::<_,i64>(6)?, "deltas":r.get::<_,i64>(7)?
            })))?;
        let folds: i64 = self.db.query_row(
            "SELECT count(*) FROM folds WHERE ?1='' OR thread=?1",
            [thread],
            |r| r.get(0),
        )?;
        stats["allBytes"] = json!(self.total_bytes()?);
        stats["folds"] = json!(folds);
        let feedback = self.recall_status(thread, cfg.studioRevisions.B15);
        Ok(json!({
            "economicReads":feedback["unique"],"economicWeight":feedback["weight"],"recallFeedback":feedback,
            "options":cfg, "paused":info.paused, "forced":info.force, "last":info.last,
            "usage":info.usage, "reads":info.reads, "stats":stats, "enabled":true,
            "server":true, "error":"", "updating":false,
            "version":{"active":crate::config::STRATEGY_VERSION, "bundled":crate::config::STRATEGY_VERSION,
                "upstreamReviewed":crate::config::UPSTREAM_REVIEWED, "status":"内置 Rust 策略，按功能移植上游改动，随 Studio 版本更新"}
        }))
    }
}
