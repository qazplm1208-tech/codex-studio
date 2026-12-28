//! 安装目录设置是默认来源。缺少新增字段的旧版本文件沿用兼容默认值。
use crate::util::{Error, Result, regular};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Classic,
    Hybrid,
    Penro,
    Off,
}

#[allow(non_snake_case)]
#[derive(Clone, Serialize, PartialEq, Eq)]
pub struct Revisions {
    pub B11: bool,
    pub B12: bool,
}

macro_rules! settings {
    ($($flag:ident=$bool:literal,)* ; $($key:ident=$value:literal[$min:literal,$max:literal],)*) => {
        #[allow(non_snake_case)]
        #[derive(Clone, Serialize, PartialEq, Eq)]
        pub struct Settings {
            pub mode: Mode,
            pub studioRevisions: Revisions,
            $(pub $flag: bool,)*
            $(pub $key: usize,)*
        }

        impl Default for Settings {
            fn default() -> Self {
                Settings {
                    mode: Mode::Hybrid,
                    studioRevisions: Revisions { B11: true, B12: true },
                    $($flag: $bool,)*
                    $($key: $value,)*
                }
            }
        }

        impl Settings {
            pub fn patch(mut self, v: &Value) -> Self {
                self.mode = match v["mode"].as_str() {
                    Some("hybrid") => Mode::Hybrid,
                    Some("classic") => Mode::Classic,
                    Some("penro") => Mode::Penro,
                    Some("off") => Mode::Off,
                    _ => self.mode,
                };
                if let Some(revisions) = v.get("studioRevisions") {
                    let enabled = |name, previous| revisions.is_object() &&
                        revisions.get(name).map_or(previous, |v| v == true);
                    self.studioRevisions.B11 = enabled("B11", self.studioRevisions.B11);
                    self.studioRevisions.B12 = enabled("B12", self.studioRevisions.B12);
                }
                $(if let Some(b) = v[stringify!($flag)].as_bool() {
                    self.$flag = b;
                })*
                $(if let Some(n) = v[stringify!($key)].as_f64() {
                    self.$key = (n as usize).clamp($min, $max);
                })*
                self.chunkMax = self.chunkMax.max(self.chunkMin);
                self.midTokens = self.midTokens.max(self.minTokens);
                self
            }
        }
    };
}

settings! {
    midTurn=true, autoUpdate=true, usageStats=false, dynamicBudget=true, idleTrim=true,
    deduplicate=true, protectPrefix=true, lazyInputs=true, diagnosticPreview=true,
    incrementalDiff=true, cacheDiagnostics=true, checkStudioUpdates=true, autoBackup=true,
    checkpointResume=true, cacheFirst=true, subagentTools=true, workspaceRead=true,
    taskMemory=true, earlyPreview=true,
    ;
    resumeIdleMinutes=180[1,43200], resumeMinTokens=160000[1000,10000000],
    minTokens=20000[1000,1000000], midTokens=48000[1000,1000000], keepRounds=3[1,50],
    keepRoundTokens=32000[1000,200000], chunkMin=1000[256,16000], chunkMax=32000[1000,128000],
    ingressMinTokens=0[0,64000], bigGate=650000[20000,1500000], maxMB=256[16,4096],
    usageRetentionDays=60[1,365], repeatMinBytes=1024[1024,65536], minCutBenefit=2000[500,100000],
}

impl Settings {
    pub fn checkpoints(&self, agent: bool) -> bool {
        self.ingress()
            && self.midTurn
            && self.taskMemory
            && if agent {
                self.subagentTools && self.studioRevisions.B12
            } else {
                self.studioRevisions.B11
            }
    }

    pub fn ingress(&self) -> bool {
        matches!(self.mode, Mode::Hybrid | Mode::Penro)
    }

    pub fn cut(&self) -> bool {
        matches!(self.mode, Mode::Hybrid | Mode::Classic)
    }

    pub fn use_preview(&self, kind: &str) -> bool {
        match kind {
            "ingress" | "fold" => self.ingress(),
            "repeat" | "overlap" => self.ingress() && self.deduplicate,
            "delta" => self.ingress() && self.deduplicate && self.incrementalDiff,
            "cut" => self.cut(),
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct Configuration {
    path: Option<PathBuf>,
    stamp: Option<(SystemTime, u64)>,
}

impl Configuration {
    pub fn installed(exe: &Path) -> Self {
        let path = exe
            .parent()
            .filter(|p| p.ends_with("desktop/resources/app"))
            .and_then(|p| p.ancestors().nth(3))
            .map(|p| p.join("live-compact.json"));
        Self { path, stamp: None }
    }

    pub fn changed(&mut self) -> Result<Option<Settings>> {
        let Some(path) = &self.path else {
            return Ok(None);
        };
        let Some(st) = regular(path)? else {
            if self.stamp.is_some() {
                return Err(Error("当前设置不可用，已保留完整内容"));
            }
            return Ok(None);
        };
        let stamp = (st.modified()?, st.len());
        if self.stamp == Some(stamp) {
            return Ok(None);
        }
        if st.len() > 32768 {
            return Err(Error("配置过大，已保留完整内容"));
        }
        let bytes = fs::read(path)?;
        let data: Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
        if !matches!(
            data["mode"].as_str(),
            Some("hybrid" | "classic" | "penro" | "off")
        ) {
            return Err(Error("配置缺少可识别的压缩模式"));
        }
        self.stamp = Some(stamp);
        Ok(Some(Settings::default().patch(&data)))
    }

    pub fn retry(&mut self) {
        self.stamp = None;
    }
}
