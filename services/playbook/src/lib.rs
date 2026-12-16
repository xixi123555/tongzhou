//! 经验沉淀 Playbook（P7-1）核心：数据模型、版本化 CRUD 与基于本地症状向量的检索。
//!
//! 当前为进程内实现（Postgres + pgvector 持久化见 B-6）；向量为确定性字符 n-gram 哈希，
//! 便于在无外部模型时完成检索基线与测试，后续可替换为真实 embedding 模型。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 服务名，用于日志、指标与 trace。
pub const SERVICE_NAME: &str = "playbook";

/// 症状向量维度。
pub const EMBEDDING_DIM: usize = 256;

/// Playbook 可见范围。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Visibility {
    Private { owner_id: String },
    Organization { org_id: String },
}

/// Playbook 发布状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybookStatus {
    Draft,
    Published,
    Disabled,
}

/// 参数化动作模板：动作类型 + 参数（例如 target 占位符、文本模板）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionTemplate {
    pub action_kind: String,
    #[serde(default)]
    pub params: HashMap<String, String>,
    #[serde(default)]
    pub target: String,
}

/// 每步期望（与 `tz.action.v1.Expectation` 语义对应，使用可序列化描述）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectTemplate {
    pub condition: String,
    #[serde(default)]
    pub timeout_ms: u32,
}

/// Playbook 步骤。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybookStep {
    pub description: String,
    pub action: ActionTemplate,
    #[serde(default)]
    pub expect: Option<ExpectTemplate>,
}

/// Playbook 创建/更新草稿。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybookDraft {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub applicable_os: Vec<String>,
    #[serde(default)]
    pub applicable_apps: Vec<String>,
    #[serde(default)]
    pub symptoms: Vec<String>,
    pub visibility: Visibility,
    pub steps: Vec<PlaybookStep>,
    #[serde(default)]
    pub rollback_steps: Vec<PlaybookStep>,
    #[serde(default)]
    pub success_checks: Vec<String>,
}

/// Playbook 实体。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playbook {
    pub playbook_id: String,
    pub name: String,
    pub description: String,
    pub applicable_os: Vec<String>,
    pub applicable_apps: Vec<String>,
    pub symptoms: Vec<String>,
    pub visibility: Visibility,
    pub steps: Vec<PlaybookStep>,
    pub rollback_steps: Vec<PlaybookStep>,
    pub success_checks: Vec<String>,
    pub version: u32,
    pub status: PlaybookStatus,
    pub created_ts_ms: i64,
    pub updated_ts_ms: i64,
}

/// 检索上下文（用于私有/组织可见性过滤）。
#[derive(Debug, Clone)]
pub struct SearchContext {
    pub user_id: String,
    pub org_id: Option<String>,
}

/// 检索结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub playbook_id: String,
    pub name: String,
    pub version: u32,
    pub score: f32,
}

/// Playbook 修复运行统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybookStats {
    pub runs: u32,
    pub successes: u32,
}

impl PlaybookStats {
    pub fn success_rate(&self) -> f64 {
        if self.runs == 0 {
            0.0
        } else {
            self.successes as f64 / self.runs as f64
        }
    }
}

/// Playbook 错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PlaybookError {
    #[error("Playbook ID 已存在: {0}")]
    DuplicateId(String),
    #[error("Playbook 不存在: {0}")]
    NotFound(String),
    #[error("Playbook 草稿无效: {0}")]
    InvalidDraft(&'static str),
    #[error("Playbook 当前状态 {0:?} 不允许该操作")]
    InvalidState(PlaybookStatus),
    #[error("Playbook 存储失败: {0}")]
    Storage(String),
}

#[derive(Debug, Clone)]
struct Record {
    playbook: Playbook,
    vector: Vec<f32>,
    history: Vec<Playbook>,
}

/// Playbook 存储（内存实现）。
#[derive(Debug, Default)]
pub struct PlaybookStore {
    records: HashMap<String, Record>,
    stats: HashMap<String, PlaybookStats>,
}

/// 计算文本的确定性症状向量（字符 unigram/bigram 哈希 + L2 归一化）。
pub fn symptom_vector(text: &str) -> Vec<f32> {
    let mut vector = vec![0.0f32; EMBEDDING_DIM];
    let lower = text.to_lowercase();
    let chars: Vec<char> =
        lower.chars().filter(|ch| !ch.is_whitespace() && !ch.is_ascii_punctuation()).collect();
    for win in chars.windows(2) {
        let hash = hash_chars(win);
        vector[hash % EMBEDDING_DIM] += 1.0;
    }
    for ch in &chars {
        let hash = hash_chars(&[*ch]);
        vector[hash % EMBEDDING_DIM] += 0.25;
    }
    // 英文/数字单词也参与（避免被拆成单字符后区分度下降）。
    for token in lower.split(|ch: char| !ch.is_alphanumeric()) {
        if token.chars().count() >= 2 && token.is_ascii() {
            let hash = hash_chars(&token.chars().collect::<Vec<_>>());
            vector[hash % EMBEDDING_DIM] += 0.5;
        }
    }
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in &mut vector {
            *value /= norm;
        }
    }
    vector
}

fn hash_chars(chars: &[char]) -> usize {
    let mut hash: u32 = 2_166_136_261;
    for ch in chars {
        for byte in ch.to_string().as_bytes() {
            hash ^= u32::from(*byte);
            hash = hash.wrapping_mul(16_777_619);
        }
    }
    hash as usize
}

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    left.iter().zip(right.iter()).map(|(a, b)| a * b).sum::<f32>()
}

pub(crate) fn playbook_text(playbook: &Playbook) -> String {
    format!(
        "{} {} {} {}",
        playbook.name,
        playbook.description,
        playbook.symptoms.join(" "),
        playbook.applicable_apps.join(" ")
    )
}

pub(crate) fn validate(draft: &PlaybookDraft) -> Result<(), PlaybookError> {
    if draft.name.trim().is_empty() {
        return Err(PlaybookError::InvalidDraft("name 不能为空"));
    }
    if draft.steps.is_empty() {
        return Err(PlaybookError::InvalidDraft("至少需要一个步骤"));
    }
    if draft.success_checks.is_empty() {
        return Err(PlaybookError::InvalidDraft("至少需要一个成功校验"));
    }
    if draft.steps.iter().any(|step| step.action.action_kind.trim().is_empty()) {
        return Err(PlaybookError::InvalidDraft("步骤的 action_kind 不能为空"));
    }
    if let Visibility::Private { owner_id } = &draft.visibility {
        if owner_id.trim().is_empty() {
            return Err(PlaybookError::InvalidDraft("私有 Playbook 必须指定 owner_id"));
        }
    }
    if let Visibility::Organization { org_id } = &draft.visibility {
        if org_id.trim().is_empty() {
            return Err(PlaybookError::InvalidDraft("组织 Playbook 必须指定 org_id"));
        }
    }
    Ok(())
}

impl PlaybookStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建 Playbook（版本 1，状态 Draft）。
    pub fn create_playbook(
        &mut self,
        playbook_id: impl Into<String>,
        draft: PlaybookDraft,
        now_ms: i64,
    ) -> Result<Playbook, PlaybookError> {
        validate(&draft)?;
        let playbook_id = playbook_id.into();
        if playbook_id.trim().is_empty() {
            return Err(PlaybookError::InvalidDraft("playbook_id 不能为空"));
        }
        if self.records.contains_key(&playbook_id) {
            return Err(PlaybookError::DuplicateId(playbook_id));
        }
        let playbook = Playbook {
            playbook_id: playbook_id.clone(),
            name: draft.name,
            description: draft.description,
            applicable_os: draft.applicable_os,
            applicable_apps: draft.applicable_apps,
            symptoms: draft.symptoms,
            visibility: draft.visibility,
            steps: draft.steps,
            rollback_steps: draft.rollback_steps,
            success_checks: draft.success_checks,
            version: 1,
            status: PlaybookStatus::Draft,
            created_ts_ms: now_ms,
            updated_ts_ms: now_ms,
        };
        let vector = symptom_vector(&playbook_text(&playbook));
        self.records.insert(
            playbook_id,
            Record { playbook: playbook.clone(), vector, history: vec![playbook.clone()] },
        );
        Ok(playbook)
    }

    pub fn get_playbook(&self, playbook_id: &str) -> Option<&Playbook> {
        self.records.get(playbook_id).map(|record| &record.playbook)
    }

    pub fn list_playbooks(&self) -> Vec<&Playbook> {
        let mut playbooks: Vec<&Playbook> = self.records.values().map(|record| &record.playbook).collect();
        playbooks.sort_by(|left, right| left.playbook_id.cmp(&right.playbook_id));
        playbooks
    }

    pub fn history(&self, playbook_id: &str) -> &[Playbook] {
        self.records.get(playbook_id).map(|record| record.history.as_slice()).unwrap_or(&[])
    }

    pub fn stats(&self, playbook_id: &str) -> Option<PlaybookStats> {
        self.stats.get(playbook_id).copied()
    }

    /// 记录一次修复运行；运行次数达到 5 且成功率低于 70% 时自动下线待审。
    pub(crate) fn record_repair_run(&mut self, playbook_id: &str, success: bool, now_ms: i64) -> bool {
        let auto_disable = {
            let stats = self.stats.entry(playbook_id.to_owned()).or_default();
            stats.runs += 1;
            if success {
                stats.successes += 1;
            }
            stats.runs >= 5 && stats.success_rate() < 0.7
        };
        if auto_disable {
            if let Some(record) = self.records.get_mut(playbook_id) {
                record.playbook.status = PlaybookStatus::Disabled;
                record.playbook.updated_ts_ms = now_ms;
            }
        }
        auto_disable
    }

    /// 更新 Playbook：版本号 +1，状态回到 Draft（需重新发布评审）。
    pub fn update_playbook(
        &mut self,
        playbook_id: &str,
        draft: PlaybookDraft,
        now_ms: i64,
    ) -> Result<Playbook, PlaybookError> {
        validate(&draft)?;
        let Some(record) = self.records.get_mut(playbook_id) else {
            return Err(PlaybookError::NotFound(playbook_id.to_owned()));
        };
        let playbook = Playbook {
            playbook_id: record.playbook.playbook_id.clone(),
            name: draft.name,
            description: draft.description,
            applicable_os: draft.applicable_os,
            applicable_apps: draft.applicable_apps,
            symptoms: draft.symptoms,
            visibility: draft.visibility,
            steps: draft.steps,
            rollback_steps: draft.rollback_steps,
            success_checks: draft.success_checks,
            version: record.playbook.version + 1,
            status: PlaybookStatus::Draft,
            created_ts_ms: record.playbook.created_ts_ms,
            updated_ts_ms: now_ms,
        };
        record.vector = symptom_vector(&playbook_text(&playbook));
        record.playbook = playbook.clone();
        record.history.push(playbook.clone());
        self.stats.remove(playbook_id);
        Ok(playbook)
    }

    pub fn delete_playbook(&mut self, playbook_id: &str) -> Result<Playbook, PlaybookError> {
        self.stats.remove(playbook_id);
        self.records
            .remove(playbook_id)
            .map(|record| record.playbook)
            .ok_or_else(|| PlaybookError::NotFound(playbook_id.to_owned()))
    }

    pub fn publish(&mut self, playbook_id: &str, now_ms: i64) -> Result<Playbook, PlaybookError> {
        self.set_status(playbook_id, PlaybookStatus::Published, now_ms)
    }

    pub fn disable(&mut self, playbook_id: &str, now_ms: i64) -> Result<Playbook, PlaybookError> {
        self.set_status(playbook_id, PlaybookStatus::Disabled, now_ms)
    }

    fn set_status(
        &mut self,
        playbook_id: &str,
        status: PlaybookStatus,
        now_ms: i64,
    ) -> Result<Playbook, PlaybookError> {
        let Some(record) = self.records.get_mut(playbook_id) else {
            return Err(PlaybookError::NotFound(playbook_id.to_owned()));
        };
        record.playbook.status = status;
        record.playbook.updated_ts_ms = now_ms;
        Ok(record.playbook.clone())
    }

    /// 按症状描述检索 Top-K（仅 Published 且对调用方可见的 Playbook）。
    pub fn search(&self, query: &str, context: &SearchContext, top_k: usize) -> Vec<SearchHit> {
        if top_k == 0 {
            return Vec::new();
        }
        let query_vector = symptom_vector(query);
        let mut hits: Vec<SearchHit> = self
            .records
            .values()
            .filter(|record| record.playbook.status == PlaybookStatus::Published)
            .filter(|record| match &record.playbook.visibility {
                Visibility::Private { owner_id } => owner_id == &context.user_id,
                Visibility::Organization { org_id } => context.org_id.as_deref() == Some(org_id.as_str()),
            })
            .map(|record| SearchHit {
                playbook_id: record.playbook.playbook_id.clone(),
                name: record.playbook.name.clone(),
                version: record.playbook.version,
                score: cosine(&query_vector, &record.vector),
            })
            .collect();
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(left.playbook_id.cmp(&right.playbook_id))
        });
        hits.truncate(top_k);
        hits
    }
}

mod diagnosis;
mod executor;
mod generate;
mod pg;
mod repair;
mod service;
pub use diagnosis::{
    diagnose_family_problem, playbook_available, summary_is_complete, DiagnosisSummary,
    FamilyDiagnosisResult, RepairStatusMarker,
};
pub use executor::GatewayStepExecutor;
pub use generate::{
    draft_contains_concrete_refs, generate_playbook_draft, DemoPlaybookInput, RecordedAction,
};
pub use pg::PostgresPlaybookStore;
pub use repair::{RepairOutcome, RepairStatus, StepExecutor};
pub use service::{grpc_service, PlaybookBackend, PlaybookGrpc};

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str, symptoms: &[&str]) -> PlaybookDraft {
        PlaybookDraft {
            name: name.into(),
            description: format!("{name} 修复步骤"),
            applicable_os: vec!["windows11".into()],
            applicable_apps: vec!["printui.exe".into()],
            symptoms: symptoms.iter().map(|symptom| (*symptom).to_owned()).collect(),
            visibility: Visibility::Organization { org_id: "org-1".into() },
            steps: vec![PlaybookStep {
                description: "打开打印机设置".into(),
                action: ActionTemplate {
                    action_kind: "click".into(),
                    params: HashMap::new(),
                    target: "e1".into(),
                },
                expect: Some(ExpectTemplate { condition: "window_title".into(), timeout_ms: 1000 }),
            }],
            rollback_steps: vec![],
            success_checks: vec!["打印机状态为就绪".into()],
        }
    }

    fn context() -> SearchContext {
        SearchContext { user_id: "user-1".into(), org_id: Some("org-1".into()) }
    }

    #[test]
    fn crud_versioning_and_status_work() {
        let mut store = PlaybookStore::new();
        let created = store
            .create_playbook("pb-1", draft("打印机脱机", &["打印机脱机", "无法打印"]), 100)
            .expect("创建失败");
        assert_eq!(created.version, 1);
        assert_eq!(created.status, PlaybookStatus::Draft);
        assert_eq!(store.history("pb-1").len(), 1);
        let published = store.publish("pb-1", 200).expect("发布失败");
        assert_eq!(published.status, PlaybookStatus::Published);
        let updated = store
            .update_playbook("pb-1", draft("打印机脱机修复", &["打印机离线", "打印任务卡住"]), 300)
            .expect("更新失败");
        assert_eq!(updated.version, 2);
        assert_eq!(updated.status, PlaybookStatus::Draft, "更新后必须重新评审发布");
        assert_eq!(store.history("pb-1").len(), 2);
        assert!(store.search("打印机离线", &context(), 3).is_empty(), "草稿不能出现在检索结果");
        store.publish("pb-1", 400).expect("再次发布失败");
        assert_eq!(store.search("打印机离线", &context(), 3)[0].playbook_id, "pb-1");
        store.disable("pb-1", 500).expect("下线失败");
        assert!(store.search("打印机离线", &context(), 3).is_empty());
        let deleted = store.delete_playbook("pb-1").expect("删除失败");
        assert_eq!(deleted.playbook_id, "pb-1");
        assert!(store.get_playbook("pb-1").is_none());
    }

    #[test]
    fn visibility_filters_private_and_org_scopes() {
        let mut store = PlaybookStore::new();
        let mut org = draft("组织打印机方案", &["打印机脱机"]);
        org.visibility = Visibility::Organization { org_id: "org-1".into() };
        store.create_playbook("org-1", org, 100).unwrap();
        store.publish("org-1", 200).unwrap();
        let mut private = draft("我的私有方案", &["打印机脱机"]);
        private.visibility = Visibility::Private { owner_id: "user-1".into() };
        store.create_playbook("priv-1", private, 100).unwrap();
        store.publish("priv-1", 200).unwrap();
        let mut other_private = draft("别人的私有方案", &["打印机脱机"]);
        other_private.visibility = Visibility::Private { owner_id: "user-2".into() };
        store.create_playbook("priv-2", other_private, 100).unwrap();
        store.publish("priv-2", 200).unwrap();

        let hits = store.search("打印机脱机", &context(), 10);
        let ids: Vec<&str> = hits.iter().map(|hit| hit.playbook_id.as_str()).collect();
        assert!(ids.contains(&"org-1"));
        assert!(ids.contains(&"priv-1"));
        assert!(!ids.contains(&"priv-2"));
        let other = SearchContext { user_id: "user-3".into(), org_id: Some("org-2".into()) };
        assert!(store.search("打印机脱机", &other, 10).is_empty());
    }

    #[test]
    fn invalid_drafts_are_rejected() {
        let mut store = PlaybookStore::new();
        let mut invalid = draft("", &["x"]);
        assert!(matches!(
            store.create_playbook("pb-bad", invalid.clone(), 100),
            Err(PlaybookError::InvalidDraft(_))
        ));
        invalid.name = "ok".into();
        invalid.steps.clear();
        assert!(matches!(
            store.create_playbook("pb-bad", invalid.clone(), 100),
            Err(PlaybookError::InvalidDraft(_))
        ));
        invalid = draft("ok", &["x"]);
        invalid.success_checks.clear();
        assert!(matches!(
            store.create_playbook("pb-bad", invalid.clone(), 100),
            Err(PlaybookError::InvalidDraft(_))
        ));
        assert!(matches!(
            store.update_playbook("missing", draft("ok", &["x"]), 100),
            Err(PlaybookError::NotFound(_))
        ));
    }

    #[test]
    fn symptom_retrieval_dataset_top3_meets_target() {
        let raw = include_str!("../../../bench/playbook/dataset.json");
        let dataset: serde_json::Value = serde_json::from_str(raw).expect("数据集格式错误");
        let playbooks = dataset["playbooks"].as_array().expect("缺少 playbooks");
        let queries = dataset["queries"].as_array().expect("缺少 queries");
        let mut store = PlaybookStore::new();
        for entry in playbooks {
            let id = entry["id"].as_str().expect("缺少 id");
            let symptoms: Vec<&str> = entry["symptoms"]
                .as_array()
                .expect("缺少症状")
                .iter()
                .filter_map(|item| item.as_str())
                .collect();
            let mut draft = draft(entry["name"].as_str().unwrap_or(id), &symptoms);
            draft.description = entry["description"].as_str().unwrap_or("").to_owned();
            draft.applicable_apps = entry["apps"]
                .as_array()
                .map(|apps| apps.iter().filter_map(|app| app.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            store.create_playbook(id, draft, 1_000).expect("创建夹具 Playbook 失败");
            store.publish(id, 1_100).expect("发布夹具 Playbook 失败");
        }
        let mut hits = 0usize;
        for query in queries {
            let text = query["query"].as_str().expect("查询文本缺失");
            let expected = query["expected_id"].as_str().expect("期望 Playbook 缺失");
            let results = store.search(text, &context(), 3);
            if results.iter().any(|hit| hit.playbook_id == expected) {
                hits += 1;
            }
        }
        assert!(queries.len() >= 100);
        assert!(hits as f64 / queries.len() as f64 >= 0.90, "Top-3 命中率不足: {hits}/{}", queries.len());
    }
}
