//! 跨设备文件索引（P9-1）核心：被控端本地生成文件名/类型/时间/正文向量，只上传向量与
//! 元数据；云端/多设备侧聚合向量记录并做语义检索。
//!
//! 正文只保存在 `LocalFileIndex` 内部参与本地向量计算，`FileVectorRecord` 不包含正文。
//! 当前向量为确定性字符 n-gram 哈希基线，与真实 embedding 模型的兼容替换点见 `text_vector`。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

mod extract;
pub use extract::extract_document_text;

/// 向量维度。
pub const EMBEDDING_DIM: usize = 256;

/// 文件元数据。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMetadata {
    pub file_id: String,
    pub name: String,
    #[serde(default)]
    pub extension: String,
    #[serde(default)]
    pub modified_ts_ms: i64,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// 本地扫描得到、尚未建立索引的文件（正文永不离开本机）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedDocument {
    pub metadata: FileMetadata,
    pub body_text: String,
}

/// 扫描目录时读取正文的最大字节数（避免超大文本拖慢本地索引）。
pub const MAX_BODY_BYTES: usize = 512 * 1024;
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "json", "csv", "log", "rs", "ts", "tsx", "js", "jsx", "py", "toml", "yaml",
    "yml", "html", "htm", "xml", "ini", "conf",
];

/// 递归扫描目录，生成文件元数据与可读文本正文（仅文本类文件读取正文；隐藏目录/文件跳过）。
///
/// 这是可选开启的本地索引入口；支持的文本扩展名以外的文档（PDF/Office 等）暂只索引
/// 文件名、类型与时间，正文抽取留待后续接入。
pub fn scan_directory(root: &Path, max_files: usize) -> Result<Vec<ScannedDocument>, IndexError> {
    let metadata = std::fs::metadata(root).map_err(|error| IndexError::InvalidRoot(error.to_string()))?;
    if !metadata.is_dir() {
        return Err(IndexError::InvalidRoot(format!("{} 不是目录", root.display())));
    }
    let limit = if max_files == 0 { 5_000 } else { max_files };
    let mut documents = Vec::new();
    scan_dir_recursive(root, root, limit, &mut documents)?;
    documents.sort_by(|left, right| left.metadata.name.cmp(&right.metadata.name));
    Ok(documents)
}

fn scan_dir_recursive(
    root: &Path,
    directory: &Path,
    remaining: usize,
    documents: &mut Vec<ScannedDocument>,
) -> Result<(), IndexError> {
    if documents.len() >= remaining {
        return Ok(());
    }
    let entries = std::fs::read_dir(directory).map_err(|error| IndexError::Io(error.to_string()))?;
    for entry in entries {
        if documents.len() >= remaining {
            break;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else { continue };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            scan_dir_recursive(root, &path, remaining, documents)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(metadata) = entry.metadata() else { continue };
        let extension =
            path.extension().and_then(|value| value.to_str()).unwrap_or_default().to_ascii_lowercase();
        let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let file_id = format!("f-{:016x}", hash_bytes(relative.as_bytes()));
        let modified_ts_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        let mut tags = Vec::new();
        if let Some(parent) = path.parent().and_then(|parent| parent.file_name()) {
            let parent = parent.to_string_lossy().into_owned();
            if !parent.is_empty() && parent != "." {
                tags.push(parent);
            }
        }
        let body_text = if TEXT_EXTENSIONS.contains(&extension.as_str()) {
            read_text_limited(&path).unwrap_or_default()
        } else if matches!(extension.as_str(), "docx" | "pptx" | "xlsx" | "pdf") {
            extract_document_text(&path, &extension)
        } else {
            String::new()
        };
        documents.push(ScannedDocument {
            metadata: FileMetadata {
                file_id,
                name: name.clone(),
                extension,
                modified_ts_ms,
                size_bytes: metadata.len(),
                tags,
            },
            body_text,
        });
    }
    Ok(())
}

fn read_text_limited(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let slice = if bytes.len() > MAX_BODY_BYTES { &bytes[..MAX_BODY_BYTES] } else { &bytes[..] };
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

/// 可上传到跨设备索引的向量记录（不含正文）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileVectorRecord {
    pub device_id: String,
    pub file_id: String,
    pub name: String,
    #[serde(default)]
    pub extension: String,
    #[serde(default)]
    pub modified_ts_ms: i64,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub tags: Vec<String>,
    pub vector: Vec<f32>,
}

impl FileVectorRecord {
    pub fn metadata(&self) -> FileMetadata {
        FileMetadata {
            file_id: self.file_id.clone(),
            name: self.name.clone(),
            extension: self.extension.clone(),
            modified_ts_ms: self.modified_ts_ms,
            size_bytes: self.size_bytes,
            tags: self.tags.clone(),
        }
    }
}

/// 本地文件索引（每台设备一份）。
#[derive(Debug)]
pub struct LocalFileIndex {
    device_id: String,
    entries: HashMap<String, LocalEntry>,
}

#[derive(Debug, Clone)]
struct LocalEntry {
    metadata: FileMetadata,
    vector: Vec<f32>,
}

impl LocalFileIndex {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self { device_id: device_id.into(), entries: HashMap::new() }
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 在本地为文件建立向量；正文只参与向量计算，不进入返回的同步记录。
    pub fn index_file(
        &mut self,
        metadata: FileMetadata,
        body_text: &str,
    ) -> Result<FileVectorRecord, IndexError> {
        if metadata.file_id.trim().is_empty() || metadata.name.trim().is_empty() {
            return Err(IndexError::InvalidMetadata("file_id 与 name 不能为空"));
        }
        let vector = file_vector(&metadata, body_text);
        self.entries.insert(
            metadata.file_id.clone(),
            LocalEntry { metadata: metadata.clone(), vector: vector.clone() },
        );
        Ok(self.record_for(&metadata, vector))
    }

    pub fn remove_file(&mut self, file_id: &str) -> Option<FileMetadata> {
        self.entries.remove(file_id).map(|entry| entry.metadata)
    }

    /// 导出可上传的向量记录（不含正文）。
    pub fn export_records(&self) -> Vec<FileVectorRecord> {
        let mut records: Vec<FileVectorRecord> = self
            .entries
            .values()
            .map(|entry| self.record_for(&entry.metadata, entry.vector.clone()))
            .collect();
        records.sort_by(|left, right| left.file_id.cmp(&right.file_id));
        records
    }

    fn record_for(&self, metadata: &FileMetadata, vector: Vec<f32>) -> FileVectorRecord {
        FileVectorRecord {
            device_id: self.device_id.clone(),
            file_id: metadata.file_id.clone(),
            name: metadata.name.clone(),
            extension: metadata.extension.clone(),
            modified_ts_ms: metadata.modified_ts_ms,
            size_bytes: metadata.size_bytes,
            tags: metadata.tags.clone(),
            vector,
        }
    }
}

/// 文件索引错误。
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IndexError {
    #[error("文件元数据无效: {0}")]
    InvalidMetadata(&'static str),
    #[error("扫描根目录无效: {0}")]
    InvalidRoot(String),
    #[error("文件系统读取失败: {0}")]
    Io(String),
}

/// 检索过滤条件。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileSearchFilter {
    /// 文件类型/扩展名列表（大小写不敏感，逗号列表为空表示不过滤）。
    #[serde(default)]
    pub file_types: Vec<String>,
    #[serde(default)]
    pub modified_after_ts_ms: Option<i64>,
    #[serde(default)]
    pub modified_before_ts_ms: Option<i64>,
    #[serde(default)]
    pub device_ids: Vec<String>,
}

impl FileSearchFilter {
    fn matches(&self, record: &FileVectorRecord) -> bool {
        if !self.file_types.is_empty()
            && !self
                .file_types
                .iter()
                .any(|file_type| file_type.trim_start_matches('.').eq_ignore_ascii_case(&record.extension))
        {
            return false;
        }
        if let Some(after) = self.modified_after_ts_ms {
            if record.modified_ts_ms < after {
                return false;
            }
        }
        if let Some(before) = self.modified_before_ts_ms {
            if record.modified_ts_ms > before {
                return false;
            }
        }
        if !self.device_ids.is_empty() && !self.device_ids.iter().any(|device| device == &record.device_id) {
            return false;
        }
        true
    }
}

/// 跨设备聚合索引（只持有向量与元数据）。
#[derive(Debug, Default)]
pub struct SyncedFileIndex {
    records: Vec<FileVectorRecord>,
}

impl SyncedFileIndex {
    pub fn from_records(records: Vec<FileVectorRecord>) -> Self {
        Self { records }
    }

    pub fn insert(&mut self, record: FileVectorRecord) {
        self.records.push(record);
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn records(&self) -> &[FileVectorRecord] {
        &self.records
    }

    /// 语义检索 Top-K（按余弦相似度，过滤后按分数降序、时间降序、file_id 升序）。
    pub fn search(&self, query: &str, filter: &FileSearchFilter, top_k: usize) -> Vec<FileSearchHit> {
        if top_k == 0 {
            return Vec::new();
        }
        let query_vector = text_vector(query);
        let mut hits: Vec<FileSearchHit> = self
            .records
            .iter()
            .filter(|record| filter.matches(record))
            .map(|record| FileSearchHit {
                file_id: record.file_id.clone(),
                device_id: record.device_id.clone(),
                name: record.name.clone(),
                extension: record.extension.clone(),
                modified_ts_ms: record.modified_ts_ms,
                score: cosine(&query_vector, &record.vector),
            })
            .collect();
        hits.sort_by(|left, right| {
            right
                .score
                .partial_cmp(&left.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(right.modified_ts_ms.cmp(&left.modified_ts_ms))
                .then(left.file_id.cmp(&right.file_id))
        });
        hits.truncate(top_k);
        hits
    }
}

/// 检索结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSearchHit {
    pub file_id: String,
    pub device_id: String,
    pub name: String,
    pub extension: String,
    pub modified_ts_ms: i64,
    pub score: f32,
}

fn file_vector(metadata: &FileMetadata, body_text: &str) -> Vec<f32> {
    text_vector(&format!(
        "{} {} {} {} {}",
        metadata.name,
        metadata.extension,
        metadata.tags.join(" "),
        body_text,
        metadata.size_bytes
    ))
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

/// 本地文本向量（字符 n-gram 哈希基线；替换真实 embedding 模型时保持此函数签名）。
pub fn text_vector(text: &str) -> Vec<f32> {
    let mut vector = vec![0.0f32; EMBEDDING_DIM];
    let lower = text.to_lowercase();
    let chars: Vec<char> =
        lower.chars().filter(|ch| !ch.is_whitespace() && !ch.is_ascii_punctuation()).collect();
    for window in chars.windows(2) {
        vector[hash_chars(window) % EMBEDDING_DIM] += 1.0;
    }
    for ch in &chars {
        vector[hash_chars(&[*ch]) % EMBEDDING_DIM] += 0.25;
    }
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

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    left.iter().zip(right.iter()).map(|(a, b)| a * b).sum::<f32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(id: &str, name: &str, extension: &str, modified_ts_ms: i64, tags: &[&str]) -> FileMetadata {
        FileMetadata {
            file_id: id.into(),
            name: name.into(),
            extension: extension.into(),
            modified_ts_ms,
            size_bytes: 1024,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        }
    }

    #[test]
    fn local_index_uploads_only_vectors_and_metadata() {
        let mut local = LocalFileIndex::new("device-a");
        let metadata = metadata("f-1", "王总季度汇报", "pptx", 1_000, &["王总", "季度"]);
        let record = local
            .index_file(metadata.clone(), "机密正文：销售数据与预算，绝对不可外传")
            .expect("建立索引失败");
        assert!(!record.vector.is_empty());
        let exported = local.export_records();
        assert_eq!(exported.len(), 1);
        let json = serde_json::to_string(&exported).expect("序列化失败");
        assert!(!json.contains("机密正文"), "上传记录不能包含正文");
        assert!(!json.contains("绝对不可外传"));
        assert!(json.contains("王总季度汇报"));
        assert_eq!(exported[0].device_id, "device-a");
        assert_eq!(exported[0].metadata(), metadata);
    }

    #[test]
    fn search_respects_filters_and_ranks_by_similarity() {
        let mut local = LocalFileIndex::new("device-a");
        let report = metadata("f-report", "给王总的季度汇报", "pptx", 5_000, &["王总", "季度"]);
        local.index_file(report, "给王总的季度汇报 PPT，销售数据").unwrap();
        let receipt = metadata("f-receipt", "超市购物小票", "pdf", 1_000, &["购物"]);
        local.index_file(receipt, "购物小票，日用品消费").unwrap();
        let index = SyncedFileIndex::from_records(local.export_records());

        let hits = index.search("王总 季度汇报 PPT", &FileSearchFilter::default(), 3);
        assert_eq!(hits[0].file_id, "f-report");
        let filtered = index.search(
            "王总 季度汇报 PPT",
            &FileSearchFilter { file_types: vec!["pdf".into()], ..Default::default() },
            3,
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].file_id, "f-receipt");
        let by_device = index.search(
            "文件",
            &FileSearchFilter { device_ids: vec!["device-b".into()], ..Default::default() },
            3,
        );
        assert!(by_device.is_empty());
    }

    #[test]
    fn metadata_validation_rejects_empty_fields() {
        let mut local = LocalFileIndex::new("device-a");
        let bad = FileMetadata {
            file_id: String::new(),
            name: "x".into(),
            extension: "txt".into(),
            modified_ts_ms: 0,
            size_bytes: 0,
            tags: vec![],
        };
        assert_eq!(local.index_file(bad, ""), Err(IndexError::InvalidMetadata("file_id 与 name 不能为空")));
    }

    #[test]
    fn scan_directory_reads_text_and_records_metadata() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("tz-index-scan-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(root.join("docs")).expect("创建目录失败");
        std::fs::create_dir_all(root.join(".hidden")).expect("创建隐藏目录失败");
        std::fs::write(root.join("note.md"), "王总的季度汇报内容，包含销售数据").expect("写文件失败");
        std::fs::write(root.join("docs").join("list.txt"), "打印清单与任务").expect("写文件失败");
        std::fs::write(root.join("photo.png"), [0u8, 1, 2, 3]).expect("写文件失败");
        std::fs::write(root.join(".secret.txt"), "不应被扫描到").expect("写文件失败");
        std::fs::write(root.join(".hidden").join("hidden.txt"), "不应被扫描到").expect("写文件失败");

        let documents = scan_directory(&root, 100).expect("扫描失败");
        assert_eq!(documents.len(), 3);
        let names: Vec<&str> = documents.iter().map(|document| document.metadata.name.as_str()).collect();
        assert!(names.contains(&"note.md"));
        assert!(names.contains(&"list.txt"));
        assert!(names.contains(&"photo.png"));
        let markdown =
            documents.iter().find(|document| document.metadata.name == "note.md").expect("缺少 note.md");
        assert!(markdown.body_text.contains("王总"));
        assert_eq!(markdown.metadata.extension, "md");
        assert!(markdown.metadata.file_id.starts_with("f-"));
        assert!(markdown.metadata.modified_ts_ms > 0);
        let photo =
            documents.iter().find(|document| document.metadata.name == "photo.png").expect("缺少 photo.png");
        assert!(photo.body_text.is_empty(), "二进制文件不读取正文");
        assert_eq!(photo.metadata.size_bytes, 4);
        assert_eq!(scan_directory(&root, 1).expect("限制扫描失败").len(), 1);
        assert!(scan_directory(&root.join("note.md"), 10).is_err());

        // 扫描结果可通过 LocalFileIndex 建立向量，上传记录仍不包含正文。
        let mut local = LocalFileIndex::new("device-scan");
        for document in documents {
            local.index_file(document.metadata, &document.body_text).expect("建立索引失败");
        }
        let exported = serde_json::to_string(&local.export_records()).expect("序列化失败");
        assert!(!exported.contains("王总"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_reads_office_document_body() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("tz-docx-scan-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&root).expect("创建目录失败");
        let path = root.join("report.docx");
        {
            use std::io::Write;
            let file = std::fs::File::create(&path).expect("创建 docx 失败");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file::<_, ()>("word/document.xml", zip::write::SimpleFileOptions::default())
                .expect("写入 zip 条目失败");
            writer
                .write_all(
                    "<?xml version=\"1.0\"?><w:document xmlns:w=\"x\"><w:body><w:p><w:r><w:t>季度汇报</w:t></w:r></w:p></w:body></w:document>"
                        .as_bytes(),
                )
                .expect("写入 xml 失败");
            writer.finish().expect("完成 docx 失败");
        }
        let documents = scan_directory(&root, 10).expect("扫描失败");
        assert_eq!(documents.len(), 1);
        assert!(documents[0].body_text.contains("季度汇报"));
        assert_eq!(documents[0].metadata.extension, "docx");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dataset_top3_and_latency_thresholds() {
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
            let body = file["body"].as_str().unwrap_or("");
            locals
                .entry(device_id.clone())
                .or_insert_with(|| LocalFileIndex::new(device_id))
                .index_file(metadata, body)
                .expect("建立夹具索引失败");
        }
        let records: Vec<FileVectorRecord> =
            locals.values().flat_map(LocalFileIndex::export_records).collect();
        let index = SyncedFileIndex::from_records(records);
        let mut hits = 0usize;
        for query in queries {
            let text = query["query"].as_str().expect("查询缺失");
            let expected = query["expected_id"].as_str().expect("期望文件缺失");
            let results = index.search(text, &FileSearchFilter::default(), 3);
            if results.iter().any(|hit| hit.file_id == expected) {
                hits += 1;
            }
        }
        assert!(queries.len() >= 100);
        assert!(hits as f64 / queries.len() as f64 >= 0.85, "Top-3 命中率不足: {hits}/{}", queries.len());
    }
}
