//! `tz` 命令行工具：目前提供 `tz audit verify`。
//!
//! 用法：`tz audit verify <session_id|日志文件> [--dir 审计目录] [--pubkey HEX] [--evidence 证据目录]`

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use tz_audit::{read_log, verify_chain_with_anchor, verifying_key_from_hex, ChainAnchor, EvidenceStore};

fn main() {
    if let Err(error) = run() {
        eprintln!("错误：{error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("audit") => {
            let rest = &args[1..];
            match rest.first().map(String::as_str) {
                Some("verify") => verify_command(&rest[1..]),
                _ => {
                    print_audit_help();
                    bail!("未知子命令");
                }
            }
        }
        Some("--help" | "-h") | None => {
            print_audit_help();
            Ok(())
        }
        Some(other) => bail!("未知命令: {other}"),
    }
}

fn print_audit_help() {
    println!(
        "tz audit verify <session_id|日志文件> [--dir 审计目录] [--pubkey HEX] [--evidence 证据目录]\n\
         [--head-hash HEX --expected-count N]\n\
         \n\
         不传 --dir 时按当前目录解析 `<session_id>.tzlog`；文件包含多条记录时校验整条哈希链。\n\
         --pubkey 为设备 Ed25519 公钥（64 位十六进制）；提供时同时校验每条记录签名。\n\
         --evidence 提供时校验每条记录引用的动作前后证据帧（按 SHA-256 寻址）。\n\
         --head-hash/--expected-count 为可信锚点，可检出删除末尾记录。"
    );
}

fn verify_command(args: &[String]) -> Result<()> {
    let mut target: Option<String> = None;
    let mut dir: Option<PathBuf> = None;
    let mut pubkey: Option<String> = None;
    let mut evidence: Option<PathBuf> = None;
    let mut head_hash: Option<String> = None;
    let mut expected_count: Option<usize> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--dir" => {
                index += 1;
                dir = Some(PathBuf::from(args.get(index).context("--dir 缺少参数")?));
            }
            "--pubkey" => {
                index += 1;
                pubkey = Some(args.get(index).context("--pubkey 缺少参数")?.clone());
            }
            "--evidence" => {
                index += 1;
                evidence = Some(PathBuf::from(args.get(index).context("--evidence 缺少参数")?));
            }
            "--head-hash" => {
                index += 1;
                head_hash = Some(args.get(index).context("--head-hash 缺少参数")?.clone());
            }
            "--expected-count" => {
                index += 1;
                expected_count = Some(
                    args.get(index)
                        .context("--expected-count 缺少参数")?
                        .parse()
                        .context("--expected-count 必须是整数")?,
                );
            }
            "--help" | "-h" => {
                print_audit_help();
                return Ok(());
            }
            other if other.starts_with("--") => bail!("未知参数: {other}"),
            value => {
                if target.is_some() {
                    bail!("多余的参数: {value}");
                }
                target = Some(value.to_owned());
            }
        }
        index += 1;
    }
    let target = target.context("缺少 session_id 或日志文件")?;
    let path = resolve_log_path(&target, dir.as_deref());
    let records = read_log(&path).with_context(|| format!("读取审计日志失败: {}", path.display()))?;
    let verifying_key = match pubkey {
        Some(raw) => Some(verifying_key_from_hex(&raw).context("解析 --pubkey 失败")?),
        None => None,
    };
    let anchor = head_hash.as_ref().map(|head_hash| ChainAnchor {
        head_hash: head_hash.clone(),
        record_count: expected_count.unwrap_or(records.len()),
    });
    let report = verify_chain_with_anchor(&records, verifying_key.as_ref(), anchor.as_ref())
        .context("审计链校验失败")?;
    if let Some(dir) = evidence {
        let store =
            EvidenceStore::open(&dir).with_context(|| format!("打开证据目录失败: {}", dir.display()))?;
        store.verify_records(&records).context("证据帧校验失败")?;
    }
    println!(
        "审计链校验通过：{} 条记录，哈希链{}，头部哈希 {}",
        report.record_count,
        if report.signatures_verified {
            "与 Ed25519 签名均已校验"
        } else {
            "已校验（未提供 --pubkey，未校验签名）"
        },
        report.head_hash
    );
    Ok(())
}

fn resolve_log_path(target: &str, dir: Option<&Path>) -> PathBuf {
    let direct = Path::new(target);
    if direct.is_file() {
        return direct.to_path_buf();
    }
    let base = dir.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    if target.ends_with(".tzlog") {
        base.join(target)
    } else {
        base.join(format!("{target}.tzlog"))
    }
}
