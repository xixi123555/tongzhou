//! CLI 集成测试：用真实 `tz` 二进制校验审计日志、签名与可信锚点。

use ed25519_dalek::SigningKey;
use std::process::Command;
use tz_audit::{signing_key_hex, verifying_key_hex, write_log, AuditChain};
use tz_types::tz::audit::v1::AuditRecord;

fn record(index: u64) -> AuditRecord {
    AuditRecord {
        record_id: format!("r-{index}"),
        seq: 0,
        ts_ms: 1_700_000_000_000 + index as i64,
        session_id: "s-cli".into(),
        task_id: "t-1".into(),
        actor: None,
        kind: "ACT".into(),
        payload: vec![1, 2, 3],
        intent: "test".into(),
        instruction_ref: "i-1".into(),
        policy_decision: "ALLOW".into(),
        before_frame_sha256: String::new(),
        after_frame_sha256: String::new(),
        prev_record_hash: String::new(),
        record_hash: String::new(),
        signature: Vec::new(),
    }
}

#[test]
fn cli_verifies_log_and_detects_tail_deletion_with_anchor() {
    let dir = std::env::temp_dir().join(format!("tz-audit-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("创建临时目录失败");
    let key = SigningKey::generate(&mut rand::rngs::OsRng);
    let mut chain = AuditChain::new(key.clone());
    for index in 0..3 {
        chain.append(record(index));
    }
    let anchor = chain.anchor();
    let log_path = dir.join("s-cli.tzlog");
    write_log(&log_path, chain.records()).expect("写日志失败");
    let bin = env!("CARGO_BIN_EXE_tz");

    let success = Command::new(bin)
        .args([
            "audit",
            "verify",
            "s-cli",
            "--dir",
            dir.to_str().expect("路径"),
            "--pubkey",
            &verifying_key_hex(&key.verifying_key()),
            "--head-hash",
            &anchor.head_hash,
            "--expected-count",
            &anchor.record_count.to_string(),
        ])
        .output()
        .expect("运行 CLI 失败");
    assert!(success.status.success(), "stderr: {}", String::from_utf8_lossy(&success.stderr));
    assert!(String::from_utf8_lossy(&success.stdout).contains("审计链校验通过：3 条记录"));

    // 删除末尾记录（截断）不带锚点时链自身仍自洽，带锚点必须检出。
    write_log(&log_path, &chain.records()[..2]).expect("写截断日志失败");
    let truncated = Command::new(bin)
        .args([
            "audit",
            "verify",
            "s-cli",
            "--dir",
            dir.to_str().expect("路径"),
            "--head-hash",
            &anchor.head_hash,
            "--expected-count",
            &anchor.record_count.to_string(),
        ])
        .output()
        .expect("运行 CLI 失败");
    assert!(!truncated.status.success());
    assert!(String::from_utf8_lossy(&truncated.stderr).contains("可信锚点"));

    // 篡改 payload 后不带锚点也必须失败。
    let mut tampered = chain.records().to_vec();
    tampered[1].payload.push(9);
    write_log(&log_path, &tampered).expect("写篡改日志失败");
    let failed = Command::new(bin)
        .args(["audit", "verify", "s-cli", "--dir", dir.to_str().expect("路径")])
        .output()
        .expect("运行 CLI 失败");
    assert!(!failed.status.success());

    // 私钥十六进制只用于验证函数可往返，不写入日志。
    assert_eq!(signing_key_hex(&key).len(), 64);
    let _ = std::fs::remove_dir_all(&dir);
}
