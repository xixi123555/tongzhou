//! 审计记录：规范化序列化、SHA-256 哈希链、Ed25519 签名与校验、证据帧按哈希寻址存储。
//!
//! 被控端生成并签名每条 `AuditRecord`；云端审计账本只追加存储并二次签名。
//! `record_hash` 覆盖除自身与签名之外的全部字段，`signature` 是对 `record_hash`
//! 的 Ed25519 签名；证据帧（动作前后截图）以 SHA-256 作为文件名存储。

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use prost::Message;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tz_types::tz::audit::v1::AuditRecord;

/// `record_hash` 与 SHA-256 十六进制摘要的长度。
pub const HASH_HEX_LEN: usize = 64;
/// Ed25519 签名长度。
pub const SIGNATURE_LEN: usize = 64;

/// 审计校验失败原因。
#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("记录编码失败: {0}")]
    Encode(#[from] prost::EncodeError),
    #[error("记录解码失败: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("文件读写失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("记录 {index} 的哈希与内容不匹配")]
    HashMismatch { index: usize },
    #[error("记录 {index} 的 Ed25519 签名无效")]
    SignatureInvalid { index: usize },
    #[error("记录 {index} 的序号不连续")]
    SequenceMismatch { index: usize },
    #[error("记录 {index} 的前序哈希不匹配")]
    PrevHashMismatch { index: usize },
    #[error("设备公钥格式无效")]
    InvalidKey,
    #[error("审计日志格式无效或被截断")]
    InvalidLogFormat,
    #[error("审计链与可信锚点（头部哈希/记录数）不一致")]
    AnchorMismatch,
    #[error("证据帧 {sha} 缺失或内容与哈希不一致")]
    EvidenceMismatch { sha: String },
}

/// 计算 SHA-256 并返回小写十六进制。
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// 规范化序列化：先清空 `record_hash` 与 `signature`，再按 proto 字段顺序编码。
///
/// 审计记录不含 map 字段、prost 按字段号稳定编码，因此同一内容总是得到同一字节串。
pub fn canonical_bytes(record: &AuditRecord) -> Vec<u8> {
    let mut normalized = record.clone();
    normalized.record_hash.clear();
    normalized.signature.clear();
    normalized.encode_to_vec()
}

/// 计算记录哈希（不修改记录）。
pub fn record_hash(record: &AuditRecord) -> String {
    sha256_hex(&canonical_bytes(record))
}

/// 重新计算 `record_hash` 并用设备私钥签名，覆盖记录上的旧值。
pub fn sign_record(signing_key: &SigningKey, record: &mut AuditRecord) {
    record.record_hash = record_hash(record);
    let signature = signing_key.sign(record.record_hash.as_bytes());
    record.signature = signature.to_bytes().to_vec();
}

/// 用公钥校验一条记录的签名（要求 `record_hash` 已被填入）。
pub fn verify_record_signature(verifying_key: &VerifyingKey, record: &AuditRecord) -> bool {
    if record.signature.len() != SIGNATURE_LEN {
        return false;
    }
    let Ok(signature) = Signature::from_slice(&record.signature) else {
        return false;
    };
    verifying_key.verify(record.record_hash.as_bytes(), &signature).is_ok()
}

/// 审计链写入器：维护会话内单调序号、前序哈希并生成签名。
pub struct AuditChain {
    signing_key: SigningKey,
    records: Vec<AuditRecord>,
    next_seq: u64,
    last_hash: String,
}

impl AuditChain {
    /// 为一条新会话创建审计链（序号从 1 开始，前序哈希为空）。
    pub fn new(signing_key: SigningKey) -> Self {
        Self { signing_key, records: Vec::new(), next_seq: 1, last_hash: String::new() }
    }

    /// 追加一条记录：写入 seq、prev_record_hash、record_hash 与 signature。
    pub fn append(&mut self, mut draft: AuditRecord) -> AuditRecord {
        draft.seq = self.next_seq;
        draft.prev_record_hash = self.last_hash.clone();
        sign_record(&self.signing_key, &mut draft);
        self.next_seq += 1;
        self.last_hash = draft.record_hash.clone();
        self.records.push(draft.clone());
        draft
    }

    pub fn records(&self) -> &[AuditRecord] {
        &self.records
    }

    pub fn into_records(self) -> Vec<AuditRecord> {
        self.records
    }

    /// 当前链的可信锚点（记录数 + 头部哈希）。
    pub fn anchor(&self) -> ChainAnchor {
        ChainAnchor { head_hash: self.last_hash.clone(), record_count: self.records.len() }
    }
}

/// 审计链校验结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub record_count: usize,
    pub signatures_verified: bool,
    /// 最后一条记录的哈希，可作为下次校验的可信头部锚点。
    pub head_hash: String,
}

/// 可信锚点：记录数 + 头部哈希。没有锚点时，删除末尾记录无法仅靠链自身发现。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainAnchor {
    pub head_hash: String,
    pub record_count: usize,
}

/// 校验整条链：序号连续、前序哈希一致、记录哈希一致，以及可选的 Ed25519 签名。
pub fn verify_chain(
    records: &[AuditRecord],
    verifying_key: Option<&VerifyingKey>,
) -> Result<VerifyReport, AuditError> {
    verify_chain_with_anchor(records, verifying_key, None)
}

/// 带可信锚点的校验：额外确认记录数与最后一条哈希未被截断或替换。
pub fn verify_chain_with_anchor(
    records: &[AuditRecord],
    verifying_key: Option<&VerifyingKey>,
    anchor: Option<&ChainAnchor>,
) -> Result<VerifyReport, AuditError> {
    let mut prev_hash = String::new();
    for (index, record) in records.iter().enumerate() {
        if record.seq != index as u64 + 1 {
            return Err(AuditError::SequenceMismatch { index });
        }
        if record.prev_record_hash != prev_hash {
            return Err(AuditError::PrevHashMismatch { index });
        }
        let computed = record_hash(record);
        if computed != record.record_hash {
            return Err(AuditError::HashMismatch { index });
        }
        if let Some(key) = verifying_key {
            if !verify_record_signature(key, record) {
                return Err(AuditError::SignatureInvalid { index });
            }
        }
        prev_hash = record.record_hash.clone();
    }
    if let Some(anchor) = anchor {
        if records.len() != anchor.record_count || prev_hash != anchor.head_hash {
            return Err(AuditError::AnchorMismatch);
        }
    }
    Ok(VerifyReport {
        record_count: records.len(),
        signatures_verified: verifying_key.is_some(),
        head_hash: prev_hash,
    })
}

/// 从十六进制字符串解析 Ed25519 公钥。
pub fn verifying_key_from_hex(hex_key: &str) -> Result<VerifyingKey, AuditError> {
    let bytes = hex::decode(hex_key.trim()).map_err(|_| AuditError::InvalidKey)?;
    let array: [u8; 32] = bytes.try_into().map_err(|_| AuditError::InvalidKey)?;
    VerifyingKey::from_bytes(&array).map_err(|_| AuditError::InvalidKey)
}

/// 公钥十六进制表示。
pub fn verifying_key_hex(key: &VerifyingKey) -> String {
    hex::encode(key.to_bytes())
}

/// 私钥十六进制表示（仅用于测试与密钥备份，禁止写入日志）。
pub fn signing_key_hex(key: &SigningKey) -> String {
    hex::encode(key.to_bytes())
}

/// 按 SHA-256 寻址的证据帧存储（截图等）。
pub struct EvidenceStore {
    root: PathBuf,
}

impl EvidenceStore {
    pub fn open(root: impl Into<PathBuf>) -> std::io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// 写入证据帧并返回 SHA-256；同一内容重复写入不覆盖已有文件。
    pub fn put(&self, frame: &[u8]) -> std::io::Result<String> {
        let sha = sha256_hex(frame);
        let path = self.root.join(&sha);
        if path.exists() {
            if let Ok(existing) = fs::read(&path) {
                if sha256_hex(&existing) == sha {
                    return Ok(sha);
                }
            }
        }
        let tmp = self.root.join(format!(".{sha}.tmp"));
        fs::write(&tmp, frame)?;
        fs::rename(&tmp, &path)?;
        Ok(sha)
    }

    /// 校验证据帧存在且内容哈希一致；空哈希视为无需证据帧。
    pub fn verify(&self, sha: &str) -> Result<bool, AuditError> {
        if sha.is_empty() {
            return Ok(true);
        }
        if sha.len() != HASH_HEX_LEN || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(false);
        }
        match fs::read(self.root.join(sha)) {
            Ok(data) => Ok(sha256_hex(&data) == sha),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// 校验证据帧，缺失或不一致时返回错误。
    pub fn require(&self, sha: &str) -> Result<(), AuditError> {
        if self.verify(sha)? {
            Ok(())
        } else {
            Err(AuditError::EvidenceMismatch { sha: sha.to_owned() })
        }
    }

    /// 按时间顺序校验一组记录引用的全部证据帧。
    pub fn verify_records(&self, records: &[AuditRecord]) -> Result<(), AuditError> {
        for record in records {
            self.require(&record.before_frame_sha256)?;
            self.require(&record.after_frame_sha256)?;
        }
        Ok(())
    }
}

/// 把审计记录写入追加式二进制日志：每条为 `u32 大端长度 + protobuf 字节`。
pub fn write_log(path: &Path, records: &[AuditRecord]) -> Result<(), AuditError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(path)?;
    for record in records {
        let bytes = record.encode_to_vec();
        let len = u32::try_from(bytes.len()).map_err(|_| AuditError::InvalidLogFormat)?;
        file.write_all(&len.to_be_bytes())?;
        file.write_all(&bytes)?;
    }
    file.flush()?;
    Ok(())
}

/// 读取 [`write_log`] 生成的审计日志。
pub fn read_log(path: &Path) -> Result<Vec<AuditRecord>, AuditError> {
    let mut data = Vec::new();
    File::open(path)?.read_to_end(&mut data)?;
    let mut cursor = 0usize;
    let mut records = Vec::new();
    while cursor < data.len() {
        if data.len() - cursor < 4 {
            return Err(AuditError::InvalidLogFormat);
        }
        let len_bytes: [u8; 4] =
            data[cursor..cursor + 4].try_into().map_err(|_| AuditError::InvalidLogFormat)?;
        let len = u32::from_be_bytes(len_bytes) as usize;
        cursor += 4;
        if data.len() - cursor < len {
            return Err(AuditError::InvalidLogFormat);
        }
        let record = AuditRecord::decode(&data[cursor..cursor + len])?;
        cursor += len;
        records.push(record);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    use tz_types::tz::session::v1::{ActorType, Participant};

    fn draft(index: u64) -> AuditRecord {
        AuditRecord {
            record_id: format!("rec-{index}"),
            seq: 0,
            ts_ms: 1_700_000_000_000 + index as i64,
            session_id: "session-1".into(),
            task_id: "task-1".into(),
            actor: Some(Participant {
                participant_id: "ai-1".into(),
                actor_type: ActorType::Ai as i32,
                display_name: "remoteFuture AI".into(),
                model_id: "test/model".into(),
            }),
            kind: "ACT".into(),
            payload: vec![index as u8],
            intent: "点击确定".into(),
            instruction_ref: "ins-1".into(),
            policy_decision: "ALLOW".into(),
            before_frame_sha256: String::new(),
            after_frame_sha256: String::new(),
            prev_record_hash: String::new(),
            record_hash: String::new(),
            signature: Vec::new(),
        }
    }

    fn chain_of(length: usize) -> (AuditChain, SigningKey) {
        let signing_key = SigningKey::generate(&mut rand::rngs::OsRng);
        let mut chain = AuditChain::new(signing_key.clone());
        for index in 0..length {
            let record = chain.append(draft(index as u64));
            assert_eq!(record.seq, index as u64 + 1);
            assert_eq!(record.signature.len(), SIGNATURE_LEN);
        }
        (chain, signing_key)
    }

    #[test]
    fn chain_verifies_with_and_without_signatures() {
        let (chain, signing_key) = chain_of(20);
        let records = chain.records();
        let report = verify_chain(records, None).expect("哈希链应通过");
        assert_eq!(report.record_count, 20);
        assert!(!report.signatures_verified);
        let key = signing_key.verifying_key();
        let report = verify_chain(records, Some(&key)).expect("签名链应通过");
        assert!(report.signatures_verified);
        assert_eq!(records[0].prev_record_hash, "");
        assert_eq!(records[1].prev_record_hash, records[0].record_hash);
    }

    #[test]
    fn tampering_is_detected_in_all_1000_cases_without_false_positives() {
        let (chain, signing_key) = chain_of(30);
        let anchor = chain.anchor();
        let original = chain.records().to_vec();
        let key = signing_key.verifying_key();
        let mut rng = StdRng::seed_from_u64(0x7A55_2026);
        let mut detected = 0usize;
        for _ in 0..1000 {
            let mut records = original.clone();
            let index = rng.gen_range(0..records.len());
            match rng.gen_range(0..4) {
                0 => {
                    records[index].payload.push(0xEE);
                    records[index].intent.push('!');
                }
                1 => {
                    if records.len() > 5 {
                        records.remove(index);
                    } else {
                        records[index].payload.clear();
                    }
                }
                2 => {
                    let copy = records[index].clone();
                    records.insert(index, copy);
                }
                _ => {
                    let mut other = rng.gen_range(0..records.len());
                    if other == index {
                        other = (index + 1) % records.len();
                    }
                    records.swap(index, other);
                }
            }
            let hash_only = verify_chain_with_anchor(&records, None, Some(&anchor));
            let signed = verify_chain_with_anchor(&records, Some(&key), Some(&anchor));
            assert!(hash_only.is_err() || signed.is_err(), "篡改未被检出");
            assert!(signed.is_err(), "篡改后的签名校验未失败");
            detected += 1;
        }
        assert_eq!(detected, 1000);
        for _ in 0..100 {
            assert!(verify_chain_with_anchor(&original, Some(&key), Some(&anchor)).is_ok());
        }
    }

    #[test]
    fn recomputed_hash_without_signature_is_rejected() {
        let (chain, signing_key) = chain_of(5);
        let mut records = chain.records().to_vec();
        let last = records.last_mut().expect("非空");
        last.payload.push(9);
        last.record_hash = record_hash(last);
        // 仅改哈希：哈希链本身通过，但签名不是用设备私钥生成的。
        assert!(verify_chain(&records, None).is_ok());
        assert!(matches!(
            verify_chain(&records, Some(&signing_key.verifying_key())),
            Err(AuditError::SignatureInvalid { index: 4 })
        ));
    }

    #[test]
    fn evidence_store_roundtrip_and_tamper_detection() {
        let dir = std::env::temp_dir().join(format!("tz-audit-evidence-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = EvidenceStore::open(&dir).expect("打开证据目录失败");
        let frame = b"fake-screenshot-bytes";
        let sha = store.put(frame).expect("写入失败");
        assert_eq!(sha, sha256_hex(frame));
        assert_eq!(store.put(frame).expect("重复写入失败"), sha);
        assert!(store.verify(&sha).expect("校验失败"));
        assert!(store.verify("").expect("空哈希失败"));
        fs::write(dir.join(&sha), b"tampered").expect("篡改失败");
        assert!(!store.verify(&sha).expect("校验失败"));
        assert!(matches!(store.require(&sha), Err(AuditError::EvidenceMismatch { .. })));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_roundtrip_and_truncation() {
        let (chain, _) = chain_of(3);
        let records = chain.records();
        let path = std::env::temp_dir().join(format!("tz-audit-log-{}.tzlog", std::process::id()));
        write_log(&path, records).expect("写日志失败");
        let read = read_log(&path).expect("读日志失败");
        assert_eq!(read, records);
        let bytes = fs::read(&path).expect("读取失败");
        fs::write(&path, &bytes[..bytes.len() - 2]).expect("截断失败");
        assert!(matches!(read_log(&path), Err(AuditError::InvalidLogFormat | AuditError::Decode(_))));
        let _ = fs::remove_file(&path);
    }
}
