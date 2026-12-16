//! Playbook gRPC 服务（P7-1）：内存或 Postgres+pgvector 后端统一暴露 CRUD、发布/停用与检索。

use crate::{
    ActionTemplate, ExpectTemplate, Playbook, PlaybookDraft, PlaybookError, PlaybookStatus, PlaybookStep,
    PlaybookStore, PostgresPlaybookStore, SearchContext, Visibility,
};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tonic::{Request, Response, Status};
use tz_types::tz::playbook::v1 as pb;
use tz_types::tz::playbook::v1::playbook_service_server::{PlaybookService, PlaybookServiceServer};

/// 可替换的后端：内存（测试/无数据库）或 Postgres+pgvector。
pub enum PlaybookBackend {
    Memory(PlaybookStore),
    Postgres(Box<PostgresPlaybookStore>),
}

impl Default for PlaybookBackend {
    fn default() -> Self {
        Self::Memory(PlaybookStore::new())
    }
}

impl PlaybookBackend {
    pub fn memory() -> Self {
        Self::Memory(PlaybookStore::new())
    }

    pub fn postgres(store: PostgresPlaybookStore) -> Self {
        Self::Postgres(Box::new(store))
    }

    fn create(&mut self, id: &str, draft: PlaybookDraft, now_ms: i64) -> Result<Playbook, PlaybookError> {
        match self {
            Self::Memory(store) => store.create_playbook(id, draft, now_ms),
            Self::Postgres(store) => store.create_playbook(id, draft, now_ms),
        }
    }

    fn get(&mut self, id: &str) -> Result<Option<Playbook>, PlaybookError> {
        match self {
            Self::Memory(store) => Ok(store.get_playbook(id).cloned()),
            Self::Postgres(store) => store.get_playbook(id),
        }
    }

    fn list(&mut self) -> Result<Vec<Playbook>, PlaybookError> {
        match self {
            Self::Memory(store) => Ok(store.list_playbooks().into_iter().cloned().collect()),
            Self::Postgres(store) => store.list_playbooks(),
        }
    }

    fn update(&mut self, id: &str, draft: PlaybookDraft, now_ms: i64) -> Result<Playbook, PlaybookError> {
        match self {
            Self::Memory(store) => store.update_playbook(id, draft, now_ms),
            Self::Postgres(store) => store.update_playbook(id, draft, now_ms),
        }
    }

    fn delete(&mut self, id: &str) -> Result<Playbook, PlaybookError> {
        match self {
            Self::Memory(store) => store.delete_playbook(id),
            Self::Postgres(store) => store.delete_playbook(id),
        }
    }

    fn publish(&mut self, id: &str, now_ms: i64) -> Result<Playbook, PlaybookError> {
        match self {
            Self::Memory(store) => store.publish(id, now_ms),
            Self::Postgres(store) => store.publish(id, now_ms),
        }
    }

    fn disable(&mut self, id: &str, now_ms: i64) -> Result<Playbook, PlaybookError> {
        match self {
            Self::Memory(store) => store.disable(id, now_ms),
            Self::Postgres(store) => store.disable(id, now_ms),
        }
    }

    fn search(
        &mut self,
        query: &str,
        context: &SearchContext,
        top_k: usize,
    ) -> Result<Vec<crate::SearchHit>, PlaybookError> {
        match self {
            Self::Memory(store) => Ok(store.search(query, context, top_k)),
            Self::Postgres(store) => store.search(query, context, top_k),
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

fn map_error(error: PlaybookError) -> Status {
    match error {
        PlaybookError::DuplicateId(_) => Status::already_exists(error.to_string()),
        PlaybookError::NotFound(_) => Status::not_found(error.to_string()),
        PlaybookError::InvalidDraft(_) => Status::invalid_argument(error.to_string()),
        PlaybookError::InvalidState(_) => Status::failed_precondition(error.to_string()),
        PlaybookError::Storage(_) => Status::internal(error.to_string()),
    }
}

fn step_from_proto(step: pb::PlaybookStep) -> Result<PlaybookStep, Status> {
    let action = step.action.ok_or_else(|| Status::invalid_argument("步骤缺少 action"))?;
    let expect = step
        .expect
        .map(|expect| ExpectTemplate { condition: expect.condition, timeout_ms: expect.timeout_ms });
    Ok(PlaybookStep {
        description: step.description,
        action: ActionTemplate {
            action_kind: action.action_kind,
            params: action.params.into_iter().collect(),
            target: action.target,
        },
        expect,
    })
}

fn visibility_from_proto(visibility: Option<pb::Visibility>) -> Result<Visibility, Status> {
    let scope = visibility
        .and_then(|value| value.scope)
        .ok_or_else(|| Status::invalid_argument("缺少 visibility"))?;
    match scope {
        pb::visibility::Scope::Private(private) => Ok(Visibility::Private { owner_id: private.owner_id }),
        pb::visibility::Scope::Organization(organization) => {
            Ok(Visibility::Organization { org_id: organization.org_id })
        }
    }
}

fn draft_from_proto(draft: pb::PlaybookDraft) -> Result<PlaybookDraft, Status> {
    Ok(PlaybookDraft {
        name: draft.name,
        description: draft.description,
        applicable_os: draft.applicable_os,
        applicable_apps: draft.applicable_apps,
        symptoms: draft.symptoms,
        visibility: visibility_from_proto(draft.visibility)?,
        steps: draft.steps.into_iter().map(step_from_proto).collect::<Result<_, _>>()?,
        rollback_steps: draft.rollback_steps.into_iter().map(step_from_proto).collect::<Result<_, _>>()?,
        success_checks: draft.success_checks,
    })
}

fn visibility_to_proto(visibility: &Visibility) -> pb::Visibility {
    let scope = match visibility {
        Visibility::Private { owner_id } => {
            pb::visibility::Scope::Private(pb::PrivateVisibility { owner_id: owner_id.clone() })
        }
        Visibility::Organization { org_id } => {
            pb::visibility::Scope::Organization(pb::OrganizationVisibility { org_id: org_id.clone() })
        }
    };
    pb::Visibility { scope: Some(scope) }
}

fn step_to_proto(step: &PlaybookStep) -> pb::PlaybookStep {
    pb::PlaybookStep {
        description: step.description.clone(),
        action: Some(pb::ActionTemplate {
            action_kind: step.action.action_kind.clone(),
            params: step.action.params.clone().into_iter().collect(),
            target: step.action.target.clone(),
        }),
        expect: step.expect.as_ref().map(|expect| pb::ExpectTemplate {
            condition: expect.condition.clone(),
            timeout_ms: expect.timeout_ms,
        }),
    }
}

fn status_to_proto(status: PlaybookStatus) -> pb::PlaybookStatus {
    match status {
        PlaybookStatus::Draft => pb::PlaybookStatus::Draft,
        PlaybookStatus::Published => pb::PlaybookStatus::Published,
        PlaybookStatus::Disabled => pb::PlaybookStatus::Disabled,
    }
}

fn playbook_to_proto(playbook: &Playbook) -> pb::Playbook {
    pb::Playbook {
        playbook_id: playbook.playbook_id.clone(),
        name: playbook.name.clone(),
        description: playbook.description.clone(),
        applicable_os: playbook.applicable_os.clone(),
        applicable_apps: playbook.applicable_apps.clone(),
        symptoms: playbook.symptoms.clone(),
        visibility: Some(visibility_to_proto(&playbook.visibility)),
        steps: playbook.steps.iter().map(step_to_proto).collect(),
        rollback_steps: playbook.rollback_steps.iter().map(step_to_proto).collect(),
        success_checks: playbook.success_checks.clone(),
        version: playbook.version,
        status: status_to_proto(playbook.status) as i32,
        created_ts_ms: playbook.created_ts_ms,
        updated_ts_ms: playbook.updated_ts_ms,
    }
}

/// gRPC Playbook 服务实现。
pub struct PlaybookGrpc {
    backend: Arc<Mutex<PlaybookBackend>>,
}

impl PlaybookGrpc {
    pub fn new(backend: PlaybookBackend) -> Self {
        Self { backend: Arc::new(Mutex::new(backend)) }
    }
}

/// 构造 tonic 服务。
pub fn grpc_service(backend: PlaybookBackend) -> PlaybookServiceServer<PlaybookGrpc> {
    PlaybookServiceServer::new(PlaybookGrpc::new(backend))
}

#[tonic::async_trait]
impl PlaybookService for PlaybookGrpc {
    async fn create_playbook(
        &self,
        request: Request<pb::CreatePlaybookRequest>,
    ) -> Result<Response<pb::CreatePlaybookResponse>, Status> {
        let request = request.into_inner();
        let draft = request.draft.ok_or_else(|| Status::invalid_argument("缺少 draft"))?;
        let draft = draft_from_proto(draft)?;
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbook = backend.create(&request.playbook_id, draft, now_ms()).map_err(map_error)?;
        Ok(Response::new(pb::CreatePlaybookResponse { playbook: Some(playbook_to_proto(&playbook)) }))
    }

    async fn get_playbook(
        &self,
        request: Request<pb::GetPlaybookRequest>,
    ) -> Result<Response<pb::GetPlaybookResponse>, Status> {
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbook = backend.get(&request.into_inner().playbook_id).map_err(map_error)?;
        let playbook = playbook.ok_or_else(|| Status::not_found("Playbook 不存在"))?;
        Ok(Response::new(pb::GetPlaybookResponse { playbook: Some(playbook_to_proto(&playbook)) }))
    }

    async fn list_playbooks(
        &self,
        _request: Request<pb::ListPlaybooksRequest>,
    ) -> Result<Response<pb::ListPlaybooksResponse>, Status> {
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbooks = backend.list().map_err(map_error)?;
        Ok(Response::new(pb::ListPlaybooksResponse {
            playbooks: playbooks.iter().map(playbook_to_proto).collect(),
        }))
    }

    async fn update_playbook(
        &self,
        request: Request<pb::UpdatePlaybookRequest>,
    ) -> Result<Response<pb::UpdatePlaybookResponse>, Status> {
        let request = request.into_inner();
        let draft = request.draft.ok_or_else(|| Status::invalid_argument("缺少 draft"))?;
        let draft = draft_from_proto(draft)?;
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbook = backend.update(&request.playbook_id, draft, now_ms()).map_err(map_error)?;
        Ok(Response::new(pb::UpdatePlaybookResponse { playbook: Some(playbook_to_proto(&playbook)) }))
    }

    async fn delete_playbook(
        &self,
        request: Request<pb::DeletePlaybookRequest>,
    ) -> Result<Response<pb::DeletePlaybookResponse>, Status> {
        let playbook_id = request.into_inner().playbook_id;
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let deleted = backend.delete(&playbook_id).map_err(map_error)?;
        Ok(Response::new(pb::DeletePlaybookResponse { deleted: true, playbook_id: deleted.playbook_id }))
    }

    async fn publish_playbook(
        &self,
        request: Request<pb::PublishPlaybookRequest>,
    ) -> Result<Response<pb::PublishPlaybookResponse>, Status> {
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbook = backend.publish(&request.into_inner().playbook_id, now_ms()).map_err(map_error)?;
        Ok(Response::new(pb::PublishPlaybookResponse { playbook: Some(playbook_to_proto(&playbook)) }))
    }

    async fn disable_playbook(
        &self,
        request: Request<pb::DisablePlaybookRequest>,
    ) -> Result<Response<pb::DisablePlaybookResponse>, Status> {
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let playbook = backend.disable(&request.into_inner().playbook_id, now_ms()).map_err(map_error)?;
        Ok(Response::new(pb::DisablePlaybookResponse { playbook: Some(playbook_to_proto(&playbook)) }))
    }

    async fn search_playbooks(
        &self,
        request: Request<pb::SearchPlaybooksRequest>,
    ) -> Result<Response<pb::SearchPlaybooksResponse>, Status> {
        let request = request.into_inner();
        let top_k = if request.top_k == 0 { 5 } else { request.top_k as usize };
        let context = SearchContext {
            user_id: request.user_id,
            org_id: if request.org_id.is_empty() { None } else { Some(request.org_id) },
        };
        let mut backend = self.backend.lock().unwrap_or_else(|error| error.into_inner());
        let hits = backend.search(&request.query, &context, top_k).map_err(map_error)?;
        Ok(Response::new(pb::SearchPlaybooksResponse {
            hits: hits
                .into_iter()
                .map(|hit| pb::SearchHit {
                    playbook_id: hit.playbook_id,
                    name: hit.name,
                    version: hit.version,
                    score: hit.score,
                })
                .collect(),
        }))
    }
}
