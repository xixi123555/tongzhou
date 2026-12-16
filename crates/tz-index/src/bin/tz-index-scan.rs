//! tz-index-scan：本地文件扫描/向量索引 CLI。
//!
//! 用法：`tz-index-scan <目录> [--device-id ID] [--max-files N] [--out records.json] [--query "问题"]`
//! 正文只在本机参与向量计算；导出的 records 仅含设备、元数据与向量，不包含正文。

use std::path::PathBuf;
use tz_index::{scan_directory, FileSearchFilter, LocalFileIndex, SyncedFileIndex};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(root) = args.first().filter(|arg| !arg.starts_with("--")) else {
        eprintln!("用法：tz-index-scan <目录> [--device-id ID] [--max-files N] [--out records.json] [--query \"问题\"]");
        std::process::exit(2);
    };
    let mut device_id = std::env::var("TZ_DEVICE_ID").unwrap_or_else(|_| "local".into());
    let mut max_files = 5_000usize;
    let mut out: Option<PathBuf> = None;
    let mut query: Option<String> = None;
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--device-id" => {
                device_id = args.get(index + 1).cloned().unwrap_or_default();
                index += 1;
            }
            "--max-files" => {
                max_files = args.get(index + 1).and_then(|value| value.parse().ok()).unwrap_or(5_000);
                index += 1;
            }
            "--out" => {
                out = args.get(index + 1).map(PathBuf::from);
                index += 1;
            }
            "--query" => {
                query = args.get(index + 1).cloned();
                index += 1;
            }
            other => {
                eprintln!("未知参数：{other}");
                std::process::exit(2);
            }
        }
        index += 1;
    }

    let documents = match scan_directory(&PathBuf::from(root), max_files) {
        Ok(documents) => documents,
        Err(error) => {
            eprintln!("扫描失败：{error}");
            std::process::exit(1);
        }
    };
    let total = documents.len();
    let mut local = LocalFileIndex::new(device_id.clone());
    let mut text_documents = 0usize;
    for document in &documents {
        if !document.body_text.is_empty() {
            text_documents += 1;
        }
        if let Err(error) = local.index_file(document.metadata.clone(), &document.body_text) {
            eprintln!("索引失败：{error}");
            std::process::exit(1);
        }
    }
    let records = local.export_records();
    let record_count = records.len();
    if let Some(out) = out {
        let json = match serde_json::to_string_pretty(&records) {
            Ok(json) => json,
            Err(error) => {
                eprintln!("序列化失败：{error}");
                std::process::exit(1);
            }
        };
        if let Err(error) = std::fs::write(&out, json) {
            eprintln!("写入 {} 失败：{error}", out.display());
            std::process::exit(1);
        }
        eprintln!("已写入同步记录：{}（仅元数据与向量，不含正文）", out.display());
    }
    let results = if let Some(query) = query.as_deref() {
        let synced = SyncedFileIndex::from_records(records.clone());
        let hits = synced.search(query, &FileSearchFilter::default(), 3);
        serde_json::to_value(&hits).unwrap_or_else(|_| serde_json::json!([]))
    } else {
        serde_json::json!([])
    };
    println!(
        "{{\"deviceId\":\"{device_id}\",\"scanned\":{total},\"textDocuments\":{text_documents},\"records\":{record_count},\"hits\":{results}}}"
    );
}
