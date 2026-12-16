//! 云端审计账本 gRPC 服务：只追加存储、记录哈希链校验与账本二次签名。
//!
//! P2 先提供进程内追加式账本与 Postgres 迁移脚本（`deploy/postgres/001_audit_ledger.sql`，
//! 触发器禁止 UPDATE/DELETE/TRUNCATE）；持久化适配在后续阶段接入。

use ed25519_dalek::{Signer, SigningKey};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tonic::{Request, Response, Status};
use tz_audit::sha256_hex;
use tz_types::tz::audit::v1::audit_ledger_service_server::AuditLedgerService as AuditLedgerApi;
use tz_types::tz::audit::v1::{
    AppendRequest, AppendResponse, AuditRecord, ListSessionRequest, ListSessionResponse,
    VerifySessionRequest, VerifySessionResponse,
};

/// 服务名，用于日志、指标与 trace。
pub const SERVICE_NAME: &str = "audit-ledger";

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0)
}

#[derive(Default)]
struct LedgerState {
    records: Vec<AuditRecord>,
    by_session: HashMap<String, Vec<usize>>,
    ledger_head_hash: String,
}

/// 账本核心状态与二次签名密钥。
pub struct AuditLedgerService {
    state: Arc<Mutex<LedgerState>>,
    ledger_key: SigningKey,
}

impl AuditLedgerService {
    pub fn new(ledger_key: SigningKey) -> Self {
        Self { state: Arc::new(Mutex::new(LedgerState::default())), ledger_key }
    }

    pub fn with_random_key() -> Self {
        Self::new(SigningKey::generate(&mut rand::rngs::OsRng))
    }

    pub fn record_count(&self) -> usize {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).records.len()
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, LedgerState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[tonic::async_trait]
impl AuditLedgerApi for AuditLedgerService {
    async fn append(&self, request: Request<AppendRequest>) -> Result<Response<AppendResponse>, Status> {
        let record = request.into_inner().record.ok_or_else(|| Status::invalid_argument("缺少审计记录"))?;
        if record.session_id.is_empty() || record.record_id.is_empty() {
            return Err(Status::invalid_argument("session_id 与 record_id 不能为空"));
        }
        if record.signature.len() != 64 {
            return Err(Status::invalid_argument("记录缺少 Ed25519 签名"));
        }
        let computed = tz_audit::record_hash(&record);
        if computed != record.record_hash {
            return Err(Status::invalid_argument("记录哈希与内容不一致"));
        }

        let mut state = self.lock_state();
        let session_indices = state.by_session.get(&record.session_id);
        let (expected_seq, expected_prev) = match session_indices.and_then(|indices| indices.last()) {
            Some(index) => {
                let last = &state.records[*index];
                (last.seq + 1, last.record_hash.clone())
            }
            None => (1, String::new()),
        };
        if record.seq != expected_seq {
            return Err(Status::failed_precondition(format!("序号应为 {expected_seq}")));
        }
        if record.prev_record_hash != expected_prev {
            return Err(Status::failed_precondition("前序哈希不匹配"));
        }
        let anchored_ts_ms = now_ms();
        let ledger_head_hash = sha256_hex(
            format!("{}|{}|{}", state.ledger_head_hash, record.record_hash, anchored_ts_ms).as_bytes(),
        );
        let ledger_signature = self
            .ledger_key
            .sign(format!("{}|{}|{anchored_ts_ms}", record.record_hash, ledger_head_hash).as_bytes())
            .to_bytes()
            .to_vec();

        let index = state.records.len();
        state.records.push(record.clone());
        state.by_session.entry(record.session_id.clone()).or_default().push(index);
        state.ledger_head_hash = ledger_head_hash.clone();
        let ledger_record_count = state.records.len() as u64;
        drop(state);

        Ok(Response::new(AppendResponse {
            record: Some(record),
            ledger_record_count,
            ledger_head_hash,
            ledger_signature,
            anchored_ts_ms,
        }))
    }

    async fn list_session(
        &self,
        request: Request<ListSessionRequest>,
    ) -> Result<Response<ListSessionResponse>, Status> {
        let session_id = request.into_inner().session_id;
        if session_id.is_empty() {
            return Err(Status::invalid_argument("session_id 不能为空"));
        }
        let state = self.lock_state();
        let records: Vec<AuditRecord> = state
            .by_session
            .get(&session_id)
            .map(|indices| indices.iter().map(|index| state.records[*index].clone()).collect())
            .unwrap_or_default();
        Ok(Response::new(ListSessionResponse { records }))
    }

    async fn verify_session(
        &self,
        request: Request<VerifySessionRequest>,
    ) -> Result<Response<VerifySessionResponse>, Status> {
        let session_id = request.into_inner().session_id;
        if session_id.is_empty() {
            return Err(Status::invalid_argument("session_id 不能为空"));
        }
        let records = {
            let state = self.lock_state();
            state
                .by_session
                .get(&session_id)
                .map(|indices| {
                    indices.iter().map(|index| state.records[*index].clone()).collect::<Vec<AuditRecord>>()
                })
                .unwrap_or_default()
        };
        let result = tz_audit::verify_chain(&records, None);
        Ok(Response::new(VerifySessionResponse {
            valid: result.is_ok(),
            record_count: records.len() as u64,
            errors: result.err().map(|error| vec![error.to_string()]).unwrap_or_default(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tz_types::tz::audit::v1::AuditRecord;
    use tz_types::tz::session::v1::{ActorType, Participant};

    fn draft(index: u64) -> AuditRecord {
        AuditRecord {
            record_id: format!("r-{index}"),
            seq: 0,
            ts_ms: 1_700_000_000_000 + index as i64,
            session_id: "s-1".into(),
            task_id: "t-1".into(),
            actor: Some(Participant {
                participant_id: "p-1".into(),
                actor_type: ActorType::Ai as i32,
                display_name: "AI".into(),
                model_id: "test/model".into(),
            }),
            kind: "ACT".into(),
            payload: vec![index as u8],
            intent: "测试".into(),
            instruction_ref: "i-1".into(),
            policy_decision: "ALLOW".into(),
            before_frame_sha256: String::new(),
            after_frame_sha256: String::new(),
            prev_record_hash: String::new(),
            record_hash: String::new(),
            signature: Vec::new(),
        }
    }

    #[tokio::test]
    async fn append_rejects_out_of_order_and_tampered_records() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let mut chain = tz_audit::AuditChain::new(key);
        let service = AuditLedgerService::with_random_key();
        let first = chain.append(draft(0));
        let second = chain.append(draft(1));

        // 跳过第一条直接追加第二条 -> 序号不匹配。
        let response = service.append(Request::new(AppendRequest { record: Some(second.clone()) })).await;
        assert!(response.is_err());

        let response = service
            .append(Request::new(AppendRequest { record: Some(first.clone()) }))
            .await
            .expect("追加失败");
        assert_eq!(response.into_inner().ledger_record_count, 1);

        // 篡改 payload 后追加 -> 哈希不匹配。
        let mut tampered = second.clone();
        tampered.payload.push(9);
        let response = service.append(Request::new(AppendRequest { record: Some(tampered) })).await;
        assert!(response.is_err());

        let response =
            service.append(Request::new(AppendRequest { record: Some(second) })).await.expect("追加失败");
        let body = response.into_inner();
        assert_eq!(body.ledger_record_count, 2);
        assert_eq!(body.ledger_signature.len(), 64);
        assert_eq!(body.record.expect("缺少回执记录").seq, 2);

        let listed = service
            .list_session(Request::new(ListSessionRequest { session_id: "s-1".into() }))
            .await
            .expect("查询失败")
            .into_inner();
        assert_eq!(listed.records.len(), 2);
        let verified = service
            .verify_session(Request::new(VerifySessionRequest { session_id: "s-1".into() }))
            .await
            .expect("校验失败")
            .into_inner();
        assert!(verified.valid);
        assert_eq!(verified.record_count, 2);
        assert!(service
            .verify_session(Request::new(VerifySessionRequest { session_id: "missing".into() }))
            .await
            .is_ok());
        assert_eq!(service.record_count(), 2);
    }
}
