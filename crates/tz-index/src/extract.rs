//! 本地文档正文抽取（P9-1）：支持文本类文件、PDF 与 Office Open XML（docx/pptx/xlsx）。
//! 旧版 Office 二进制格式尚未支持，扫描时只索引元数据。

use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs::File;
use std::io::Read;
use std::path::Path;

fn extract_xml_text(xml: &str, text_tags: &[&str]) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut inside = false;
    let mut parts: Vec<String> = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(open)) => {
                let name = open.name();
                inside = text_tags.iter().any(|tag| *tag == name.as_ref());
            }
            Ok(Event::Text(text)) if inside => {
                let value = text.to_string();
                if !value.trim().is_empty() {
                    parts.push(value);
                }
            }
            Ok(Event::End(_)) => {
                inside = false;
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    parts.join(" ")
}

fn read_zip_text(archive: &mut zip::ZipArchive<File>, name: &str) -> Option<String> {
    let mut file = archive.by_name(name).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

fn extract_docx(path: &Path) -> String {
    let Ok(file) = File::open(path) else { return String::new() };
    let Ok(mut archive) = zip::ZipArchive::new(file) else { return String::new() };
    let Some(xml) = read_zip_text(&mut archive, "word/document.xml") else { return String::new() };
    extract_xml_text(&xml, &["w:t"])
}

fn extract_pptx(path: &Path) -> String {
    let Ok(file) = File::open(path) else { return String::new() };
    let Ok(mut archive) = zip::ZipArchive::new(file) else { return String::new() };
    let mut slide_names: Vec<String> = (0..archive.len())
        .filter_map(|index| archive.by_index(index).ok().map(|entry| entry.name().to_owned()))
        .filter(|name| name.starts_with("ppt/slides/slide") && name.ends_with(".xml"))
        .collect();
    slide_names.sort();
    let mut texts = Vec::new();
    for name in slide_names {
        if let Some(xml) = read_zip_text(&mut archive, &name) {
            let text = extract_xml_text(&xml, &["a:t"]);
            if !text.is_empty() {
                texts.push(text);
            }
        }
    }
    texts.join(" ")
}

fn extract_xlsx(path: &Path) -> String {
    let Ok(file) = File::open(path) else { return String::new() };
    let Ok(mut archive) = zip::ZipArchive::new(file) else { return String::new() };
    let mut sheet_names: Vec<String> = (0..archive.len())
        .filter_map(|index| archive.by_index(index).ok().map(|entry| entry.name().to_owned()))
        .filter(|name| name.starts_with("xl/worksheets/sheet") && name.ends_with(".xml"))
        .collect();
    sheet_names.sort();
    let mut texts = Vec::new();
    if let Some(xml) = read_zip_text(&mut archive, "xl/sharedStrings.xml") {
        let text = extract_xml_text(&xml, &["t"]);
        if !text.is_empty() {
            texts.push(text);
        }
    }
    for name in sheet_names {
        if let Some(xml) = read_zip_text(&mut archive, &name) {
            let text = extract_xml_text(&xml, &["t", "v"]);
            if !text.is_empty() {
                texts.push(text);
            }
        }
    }
    texts.join(" ")
}

fn extract_pdf(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else { return String::new() };
    pdf_extract::extract_text_from_mem(&bytes).unwrap_or_default()
}

/// 按扩展名抽取文档正文；不支持的类型返回空字符串。
pub fn extract_document_text(path: &Path, extension: &str) -> String {
    match extension {
        "docx" => extract_docx(path),
        "pptx" => extract_pptx(path),
        "xlsx" => extract_xlsx(path),
        "pdf" => extract_pdf(path),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn write_docx(path: &Path) {
        let file = File::create(path).expect("创建 docx 失败");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file::<_, ()>("word/document.xml", SimpleFileOptions::default())
            .expect("写入 zip 条目失败");
        writer
            .write_all(
                "<?xml version=\"1.0\"?><w:document xmlns:w=\"x\"><w:body><w:p><w:r><w:t>王总</w:t></w:r><w:r><w:t>季度汇报</w:t></w:r></w:p></w:body></w:document>".as_bytes(),
            )
            .expect("写入 xml 失败");
        writer.finish().expect("完成 docx 失败");
    }

    #[test]
    fn extracts_docx_text() {
        let path = std::env::temp_dir().join(format!("tz-extract-{}.docx", std::process::id()));
        write_docx(&path);
        let text = extract_document_text(&path, "docx");
        assert!(text.contains("王总"));
        assert!(text.contains("季度汇报"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn extracts_pdf_text() {
        fn write_pdf(path: &Path) {
            let content = "BT /F1 12 Tf 72 720 Td (Quarterly Report) Tj ET";
            let objects = [
                "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
                format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            ];
            let mut pdf = String::from("%PDF-1.4\n");
            let mut offsets = Vec::new();
            for (index, object) in objects.iter().enumerate() {
                offsets.push(pdf.len());
                pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
            }
            let xref_offset = pdf.len();
            pdf.push_str(&format!("xref\n0 {}\n", objects.len() + 1));
            pdf.push_str("0000000000 65535 f \n");
            for offset in offsets {
                pdf.push_str(&format!("{offset:010} 00000 n \n"));
            }
            pdf.push_str(&format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                objects.len() + 1
            ));
            std::fs::write(path, pdf).expect("写入 PDF 失败");
        }
        let path = std::env::temp_dir().join(format!("tz-extract-{}.pdf", std::process::id()));
        write_pdf(&path);
        let text = extract_document_text(&path, "pdf");
        assert!(text.contains("Quarterly Report"), "PDF 文本为空或错误: {text:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn unknown_extension_returns_empty() {
        assert_eq!(extract_document_text(Path::new("/no/such/file.bin"), "bin"), "");
    }
}
