//! Playbook 的 Postgres + pgvector 持久化（P7-1 / B-6 部分）：完整 Playbook 以 JSONB 保存，
//! 症状向量写入 `vector(256)` 列，检索使用 pgvector 余弦距离。
//!
//! 当前为同步 postgres 客户端；服务入口可在后续用 `spawn_blocking` 或异步驱动替换。

use crate::{
    validate, Playbook, PlaybookDraft, PlaybookError, PlaybookStatus, SearchContext, SearchHit, Visibility,
};
use postgres::{Client, NoTls, Row};

/// Postgres Playbook 存储。
pub struct PostgresPlaybookStore {
    client: Client,
}

fn storage(error: impl ToString) -> PlaybookError {
    PlaybookError::Storage(error.to_string())
}

fn vector_literal(vector: &[f32]) -> String {
    let values: Vec<String> = vector.iter().map(|value| format!("{value:.7}")).collect();
    format!("[{}]", values.join(","))
}

fn payload(playbook: &Playbook) -> Result<String, PlaybookError> {
    serde_json::to_string(playbook).map_err(storage)
}

fn row_to_playbook(row: &Row) -> Result<Playbook, PlaybookError> {
    let text: String = row.try_get("payload").map_err(storage)?;
    serde_json::from_str(&text).map_err(storage)
}

impl PostgresPlaybookStore {
    /// 连接 Postgres；url 例如 `postgres://tz:tz_dev_password@127.0.0.1:5432/tz_dev`。
    pub fn connect(url: &str) -> Result<Self, PlaybookError> {
        let client = Client::connect(url, NoTls).map_err(storage)?;
        Ok(Self { client })
    }

    /// 应用 `deploy/postgres/002_playbook.sql`（幂等）。
    pub fn migrate(&mut self) -> Result<(), PlaybookError> {
        self.client.batch_execute(include_str!("../../../deploy/postgres/002_playbook.sql")).map_err(storage)
    }

    fn insert(&mut self, playbook: &Playbook) -> Result<(), PlaybookError> {
        let payload = payload(playbook)?;
        let vector = crate::symptom_vector(&crate::playbook_text(playbook));
        let (scope, org_id, owner_id) = match &playbook.visibility {
            Visibility::Private { owner_id } => ("private", None::<&str>, Some(owner_id.as_str())),
            Visibility::Organization { org_id } => ("organization", Some(org_id.as_str()), None::<&str>),
        };
        self.client
            .execute(
                "INSERT INTO playbooks (playbook_id, payload, vector, status, visibility_scope, org_id, owner_id, updated_ts_ms)
                 VALUES ($1, ($2::text)::jsonb, ($3::text)::vector, $4, $5, $6, $7, $8)",
                &[
                    &playbook.playbook_id,
                    &payload,
                    &vector_literal(&vector),
                    &status_text(playbook.status),
                    &scope,
                    &org_id,
                    &owner_id,
                    &playbook.updated_ts_ms,
                ],
            )
            .map_err(storage)?;
        Ok(())
    }

    fn save(&mut self, playbook: &Playbook) -> Result<(), PlaybookError> {
        let payload = payload(playbook)?;
        let vector = crate::symptom_vector(&crate::playbook_text(playbook));
        let (scope, org_id, owner_id) = match &playbook.visibility {
            Visibility::Private { owner_id } => ("private", None::<&str>, Some(owner_id.as_str())),
            Visibility::Organization { org_id } => ("organization", Some(org_id.as_str()), None::<&str>),
        };
        let updated = self
            .client
            .execute(
                "UPDATE playbooks SET payload=($2::text)::jsonb, vector=($3::text)::vector, status=$4, visibility_scope=$5,
                 org_id=$6, owner_id=$7, updated_ts_ms=$8 WHERE playbook_id=$1",
                &[
                    &playbook.playbook_id,
                    &payload,
                    &vector_literal(&vector),
                    &status_text(playbook.status),
                    &scope,
                    &org_id,
                    &owner_id,
                    &playbook.updated_ts_ms,
                ],
            )
            .map_err(storage)?;
        if updated == 0 {
            return Err(PlaybookError::NotFound(playbook.playbook_id.clone()));
        }
        Ok(())
    }

    pub fn create_playbook(
        &mut self,
        playbook_id: &str,
        draft: PlaybookDraft,
        now_ms: i64,
    ) -> Result<Playbook, PlaybookError> {
        validate(&draft)?;
        if playbook_id.trim().is_empty() {
            return Err(PlaybookError::InvalidDraft("playbook_id 不能为空"));
        }
        let exists = self
            .client
            .query_opt("SELECT 1 FROM playbooks WHERE playbook_id = $1", &[&playbook_id])
            .map_err(storage)?
            .is_some();
        if exists {
            return Err(PlaybookError::DuplicateId(playbook_id.to_owned()));
        }
        let playbook = Playbook {
            playbook_id: playbook_id.to_owned(),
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
        self.insert(&playbook)?;
        Ok(playbook)
    }

    pub fn get_playbook(&mut self, playbook_id: &str) -> Result<Option<Playbook>, PlaybookError> {
        let row = self
            .client
            .query_opt(
                "SELECT payload::text AS payload FROM playbooks WHERE playbook_id = $1",
                &[&playbook_id],
            )
            .map_err(storage)?;
        row.as_ref().map(row_to_playbook).transpose()
    }

    pub fn list_playbooks(&mut self) -> Result<Vec<Playbook>, PlaybookError> {
        let rows = self
            .client
            .query("SELECT payload::text AS payload FROM playbooks ORDER BY playbook_id", &[])
            .map_err(storage)?;
        rows.iter().map(row_to_playbook).collect()
    }

    pub fn update_playbook(
        &mut self,
        playbook_id: &str,
        draft: PlaybookDraft,
        now_ms: i64,
    ) -> Result<Playbook, PlaybookError> {
        validate(&draft)?;
        let Some(existing) = self.get_playbook(playbook_id)? else {
            return Err(PlaybookError::NotFound(playbook_id.to_owned()));
        };
        let playbook = Playbook {
            playbook_id: existing.playbook_id,
            name: draft.name,
            description: draft.description,
            applicable_os: draft.applicable_os,
            applicable_apps: draft.applicable_apps,
            symptoms: draft.symptoms,
            visibility: draft.visibility,
            steps: draft.steps,
            rollback_steps: draft.rollback_steps,
            success_checks: draft.success_checks,
            version: existing.version + 1,
            status: PlaybookStatus::Draft,
            created_ts_ms: existing.created_ts_ms,
            updated_ts_ms: now_ms,
        };
        self.save(&playbook)?;
        Ok(playbook)
    }

    pub fn delete_playbook(&mut self, playbook_id: &str) -> Result<Playbook, PlaybookError> {
        let Some(existing) = self.get_playbook(playbook_id)? else {
            return Err(PlaybookError::NotFound(playbook_id.to_owned()));
        };
        self.client
            .execute("DELETE FROM playbooks WHERE playbook_id = $1", &[&playbook_id])
            .map_err(storage)?;
        Ok(existing)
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
        let Some(mut playbook) = self.get_playbook(playbook_id)? else {
            return Err(PlaybookError::NotFound(playbook_id.to_owned()));
        };
        playbook.status = status;
        playbook.updated_ts_ms = now_ms;
        self.save(&playbook)?;
        Ok(playbook)
    }

    /// pgvector 余弦检索：仅返回 Published 且对调用方可见的 Playbook。
    pub fn search(
        &mut self,
        query: &str,
        context: &SearchContext,
        top_k: usize,
    ) -> Result<Vec<SearchHit>, PlaybookError> {
        if top_k == 0 {
            return Ok(Vec::new());
        }
        let vector = crate::symptom_vector(query);
        let rows = self
            .client
            .query(
                "SELECT payload::text AS payload, (1.0 - (vector <=> ($1::text)::vector))::float8 AS score
                 FROM playbooks
                 WHERE status = 'published'
                   AND ((visibility_scope = 'private' AND owner_id = $2)
                     OR (visibility_scope = 'organization' AND org_id = $3))
                 ORDER BY vector <=> ($1::text)::vector, playbook_id
                 LIMIT $4",
                &[&vector_literal(&vector), &context.user_id, &context.org_id, &(top_k as i64)],
            )
            .map_err(storage)?;
        let mut hits = Vec::with_capacity(rows.len());
        for row in rows {
            let playbook = row_to_playbook(&row)?;
            let score: f64 = row.try_get("score").unwrap_or(0.0);
            hits.push(SearchHit {
                playbook_id: playbook.playbook_id,
                name: playbook.name,
                version: playbook.version,
                score: score as f32,
            });
        }
        Ok(hits)
    }
}

fn status_text(status: PlaybookStatus) -> &'static str {
    match status {
        PlaybookStatus::Draft => "draft",
        PlaybookStatus::Published => "published",
        PlaybookStatus::Disabled => "disabled",
    }
}
