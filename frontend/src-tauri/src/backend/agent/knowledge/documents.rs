use anyhow::{Context, Result, ensure};
use markitdown_core::{Options, StreamInfo, convert_with};
use serde::{Deserialize, Serialize};
use std::{fs, os::windows::fs::MetadataExt, path::Path};

#[derive(Serialize, Deserialize)]
pub(super) struct Document {
    pub name: String,
    pub chunks: Vec<String>,
}

const MAX_TEXT: usize = 32 * 1024 * 1024;

fn converter(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "pdf" => "PdfConverter",
        "docx" => "DocxConverter",
        "pptx" => "PptxConverter",
        "xlsx" => "XlsxConverter",
        "xls" => "XlsConverter",
        "csv" => "CsvConverter",
        "html" | "htm" => "HtmlConverter",
        "epub" => "EpubConverter",
        _ => return None,
    })
}

fn read(path: &Path, format: Option<&str>) -> Result<String> {
    ensure!(
        fs::metadata(path)?.len() <= MAX_TEXT as u64,
        "文件超过 32 MiB"
    );
    let text = match format {
        Some(name) => {
            convert_with(
                name,
                &fs::read(path)?,
                &StreamInfo::from_path(&path.to_string_lossy()),
                &Options {
                    exiftool_path: Some(String::new()),
                    max_unzipped_bytes: Some(MAX_TEXT as u64),
                    ..Options::default()
                },
            )
            .context("MarkItDown 转换失败")?
            .markdown
        }
        None => fs::read_to_string(path).context("请使用 UTF-8 编码")?,
    };
    ensure!(!text.trim().is_empty(), "没有可提取的正文，扫描件需先 OCR");
    Ok(text)
}

pub(super) fn split(text: &str) -> Vec<String> {
    let mut chunks = vec![];
    let mut chars = text.chars().peekable();
    while chars.peek().is_some() {
        let mut part = String::new();
        for i in 0..400 {
            let Some(ch) = chars.next() else { break };
            part.push(ch);
            if i >= 300 && matches!(ch, '\n' | '。' | '！' | '？' | '.') {
                break;
            }
        }
        if !part.trim().is_empty() {
            chunks.push(part);
        }
    }
    chunks
}

pub(super) fn scan(root: &Path) -> Result<(Vec<Document>, Vec<String>)> {
    let mut todo = vec![root.to_owned()];
    let mut documents = vec![];
    let mut warnings = vec![];
    let mut size = 0;
    while let Some(dir) = todo.pop() {
        for item in fs::read_dir(&dir).with_context(|| format!("无法读取 {}", dir.display()))? {
            let item = item?;
            let path = item.path();
            let meta = item.metadata()?;
            // Don't follow junctions outside the user's selected tree.
            if meta.file_attributes() & (0x400 | 0x2 | 0x4) != 0
                || item.file_name().to_string_lossy().starts_with(['.', '~'])
            {
                continue;
            }
            if meta.is_dir() {
                todo.push(path);
                continue;
            }
            let ext = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            let format = converter(&ext);
            if format.is_none() && !matches!(ext.as_str(), "txt" | "md" | "markdown") {
                continue;
            }
            let name = path.strip_prefix(root)?.to_string_lossy().into_owned();
            match read(&path, format) {
                Ok(text) => {
                    size += text.len();
                    ensure!(size <= MAX_TEXT, "单库提取的正文超过 32 MiB，请拆分文件夹");
                    documents.push(Document {
                        name,
                        chunks: split(&text),
                    });
                }
                Err(error) => warnings.push(format!("{name}：{error:#}")),
            }
        }
    }
    documents.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((documents, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn package(path: &Path, parts: &[(&str, &str)]) -> Result<()> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(fs::File::create(path)?);
        for &(name, xml) in parts {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(xml.as_bytes())?;
        }
        zip.finish()?;
        Ok(())
    }
    #[test]
    fn slides_and_spreadsheets_keep_chinese_content() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let ppt = dir.path().join("01.pptx");
        package(
            &ppt,
            &[
                (
                    "_rels/.rels",
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#,
                ),
                (
                    "ppt/presentation.xml",
                    r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#,
                ),
                (
                    "ppt/_rels/presentation.xml.rels",
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#,
                ),
                (
                    "ppt/slides/slide1.xml",
                    r#"<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>青柠灯塔</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
                ),
            ],
        )?;
        let excel = dir.path().join("02.xlsx");
        package(
            &excel,
            &[
                (
                    "xl/workbook.xml",
                    r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="规格" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
                ),
                (
                    "xl/_rels/workbook.xml.rels",
                    r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
                ),
                (
                    "xl/worksheets/sheet1.xml",
                    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>续航</t></is></c></row><row r="2"><c r="A2"><v>17</v></c></row></sheetData></worksheet>"#,
                ),
            ],
        )?;
        let (docs, errors) = scan(dir.path())?;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(docs.len(), 2);
        assert!(docs[0].chunks.concat().contains("青柠灯塔"));
        let table = docs[1].chunks.concat();
        assert!(
            table.contains("续航") && table.contains("17") && table.contains('|'),
            "{table}"
        );
        Ok(())
    }
    #[test]
    fn reads_word_runs_without_formatting_or_xml_entities() -> Result<()> {
        use std::io::Write;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.docx");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>A &amp; B</w:t><w:t>!</w:t></w:r></w:p></w:body></w:document>"#)?;
        zip.finish()?;
        assert_eq!(read(&path, converter("docx"))?.trim(), "A & B!");
        Ok(())
    }
    #[test]
    fn converts_pdf_html_and_csv_to_searchable_chunks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let content = "BT /F1 12 Tf 50 720 Td (AIGC LIME-73) Tj ET";
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = String::new();
        for (i, object) in [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            &format!("<< /Length {} >>\nstream\n{content}\nendstream",content.len()),
        ].iter().enumerate() {
            offsets.push_str(&format!("{:010} 00000 n \n",pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n",i+1));
        }
        pdf.push_str(&format!("xref\n0 6\n0000000000 65535 f \n{offsets}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",pdf.len()));
        fs::write(dir.path().join("01.PDF"), pdf)?;
        fs::write(
            dir.path().join("02.html"),
            "<html><body><h1>产品规格</h1><p>续航</p></body></html>",
        )?;
        fs::write(dir.path().join("03.csv"), "编号,小时\nLIME-73,17\n")?;
        let (docs, errors) = scan(dir.path())?;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(docs.len(), 3);
        assert!(docs[0].chunks.concat().contains("AIGC LIME-73"));
        assert!(docs[1].chunks.concat().contains("# 产品规格"));
        let table = docs[2].chunks.concat();
        assert!(
            table.contains('|') && table.contains("小时") && table.contains("17"),
            "{table}"
        );
        Ok(())
    }
    #[test]
    fn scans_nested_unicode_and_reports_bad_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let sub = dir.path().join("技术");
        fs::create_dir(&sub)?;
        let text = "模型。".repeat(300);
        fs::write(sub.join("测试.MD"), &text)?;
        fs::write(sub.join("损坏.docx"), "bad")?;
        fs::write(sub.join("忽略.exe"), "ignored")?;
        let (docs, errors) = scan(dir.path())?;
        assert_eq!(errors.len(), 1);
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].chunks.concat(), text);
        assert_eq!(docs[0].chunks.len(), 3);
        Ok(())
    }
}
