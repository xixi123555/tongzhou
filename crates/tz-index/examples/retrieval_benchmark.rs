//! 跨设备文件索引基准（P9-1）：在 1000 个文件、100 条标注查询上评估 Top-3 命中率与检索延迟。
//! 用法：`cargo run --release -p tz-index --example retrieval_benchmark`

use std::collections::HashMap;
use std::time::Instant;
use tz_index::{FileMetadata, FileSearchFilter, LocalFileIndex, SyncedFileIndex};

fn main() {
    let dataset: serde_json::Value =
        serde_json::from_str(include_str!("../../../bench/index/dataset.json")).expect("数据集格式错误");
    let files = dataset["files"].as_array().expect("缺少 files");
    let queries = dataset["queries"].as_array().expect("缺少 queries");
    let mut locals: HashMap<String, LocalFileIndex> = HashMap::new();
    for file in files {
        let device_id = file["device_id"].as_str().unwrap_or("device-1").to_owned();
        let metadata = FileMetadata {
            file_id: file["id"].as_str().expect("缺少 id").to_owned(),
            name: file["name"].as_str().expect("缺少 name").to_owned(),
            extension: file["extension"].as_str().unwrap_or("").to_owned(),
            modified_ts_ms: file["modified_ts_ms"].as_i64().unwrap_or(0),
            size_bytes: file["size_bytes"].as_u64().unwrap_or(0),
            tags: file["tags"]
                .as_array()
                .map(|tags| tags.iter().filter_map(|tag| tag.as_str().map(str::to_owned)).collect())
                .unwrap_or_default(),
        };
        locals
            .entry(device_id.clone())
            .or_insert_with(|| LocalFileIndex::new(device_id))
            .index_file(metadata, file["body"].as_str().unwrap_or(""))
            .expect("建立索引失败");
    }
    let records = locals.values().flat_map(LocalFileIndex::export_records).collect();
    let index = SyncedFileIndex::from_records(records);
    let mut top3_hits = 0usize;
    let mut top1_hits = 0usize;
    let mut latencies_ms = Vec::with_capacity(queries.len());
    for query in queries {
        let text = query["query"].as_str().expect("查询缺失");
        let expected = query["expected_id"].as_str().expect("期望文件缺失");
        let started = Instant::now();
        let results = index.search(text, &FileSearchFilter::default(), 3);
        latencies_ms.push(started.elapsed().as_secs_f64() * 1000.0);
        if results.iter().any(|hit| hit.file_id == expected) {
            top3_hits += 1;
        }
        if results.first().is_some_and(|hit| hit.file_id == expected) {
            top1_hits += 1;
        }
    }
    latencies_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let samples = queries.len();
    let top3 = top3_hits as f64 / samples.max(1) as f64;
    let top1 = top1_hits as f64 / samples.max(1) as f64;
    let p95 = latencies_ms[(samples * 95 / 100).min(samples.saturating_sub(1))];
    let retrieval_ok = samples >= 100 && top3 >= 0.85;
    let latency_ok = p95 <= 1000.0;
    println!(
        "{{\"metric_id\":\"P9-1\",\"name\":\"跨设备文件语义检索 Top-3 命中率\",\"unit\":\"ratio\",\"target\":\">=0.85\",\"value\":{top3:.4},\"top1\":{top1:.4},\"samples\":{samples},\"pass\":{retrieval_ok}}}"
    );
    println!(
        "{{\"metric_id\":\"P9-1-latency\",\"name\":\"跨设备文件检索 p95\",\"unit\":\"ms\",\"target\":\"<=1000\",\"value\":{p95:.4},\"samples\":{samples},\"pass\":{latency_ok}}}"
    );
    if !(retrieval_ok && latency_ok) {
        std::process::exit(1);
    }
}
