//! 草稿和查询码只用本机加密状态保存。反馈和日常对话目录、归档、快照分离。
use super::{Letter, valid_code};
use crate::{
    App, Res, V, atomic, digest, file_lock, guard, json, mkdir, normalized, now, plain, small,
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use studio_archive::crypto::VaultKey;

const READ: &str = "无法读取本机加密反馈资料，原有文件已保留。";
const WRITE: &str = "无法安全保存本机反馈资料。";
const AAD: &str = "private-feedback/1";
const CAP: u64 = 768 * 1024;
const TTL: i64 = 90 * 86400000;

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    pub draft: Option<Letter>,
    pub receipts: Vec<Receipt>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    pub id: String,
    pub code: String,
    pub digest: String,
    pub at: i64,
    pub status: String,
}
impl State {
    pub fn visible(&self) -> V {
        let values: Vec<_> = self
            .receipts
            .iter()
            .rev()
            .map(|r| json!({"id":r.id,"at":r.at,"status":r.status}))
            .collect();
        V::Array(values)
    }
}
pub(super) fn directory(ctx: &App) -> PathBuf {
    ctx.store
        .join("feedback-v1")
        .join(&digest(normalized(&ctx.root))[..24])
}
pub(super) fn read(ctx: &App) -> Res<State> {
    let folder = directory(ctx);
    guard(&folder)?;
    let file = folder.join("private.bin");
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Ok(_) if plain(&file) => {}
        _ => return Err(READ.into()),
    }
    let bytes = small(&file, CAP).map_err(|_| READ)?;
    let key = VaultKey::open_backup(&folder, false).map_err(|_| READ)?;
    let content = key
        .unseal_backup(&bytes, AAD, CAP as usize)
        .map_err(|_| READ)?;
    let mut state: State = serde_json::from_slice(&content).map_err(|_| READ)?;
    if state.receipts.len() > 512
        || state
            .receipts
            .iter()
            .any(|r| !valid_code(&r.code) || !crate::hex_id(&r.digest, 64, 64))
    {
        return Err(READ.into());
    }
    let at = now();
    state.receipts.retain(|r| r.at > at.saturating_sub(TTL));
    Ok(state)
}
pub(super) fn edit<T>(ctx: &App, change: impl FnOnce(&mut State) -> Res<T>) -> Res<T> {
    let folder = directory(ctx);
    mkdir(&folder)?;
    let _lock = file_lock(&folder.join("write.lock"))?;
    let mut state = read(ctx)?;
    let result = change(&mut state)?;
    let raw = serde_json::to_vec(&state).map_err(|_| WRITE)?;
    if raw.len() > CAP as usize - 65536 || state.receipts.len() > 512 {
        return Err("本机查询码过多。请先备份并移除不再需要的旧记录。".into());
    }
    let file = folder.join("private.bin");
    let key = VaultKey::open_backup(&folder, !file.exists()).map_err(|_| WRITE)?;
    let sealed = key.seal_backup(&raw, AAD).map_err(|_| WRITE)?;
    atomic(&file, &sealed, None).map_err(|_| WRITE)?;
    Ok(result)
}
