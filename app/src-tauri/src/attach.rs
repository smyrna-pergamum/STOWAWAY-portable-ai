//! Files the user attaches to a task: PDF, Word (.docx) and plain-text files are turned into text,
//! so even a small local model without vision can use them.

use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

/// Most text taken from one file. Longer files are cut and the model is told so.
pub const MAX_CHARS: usize = 60_000;
const MAX_TEXT_FILE: u64 = 20 * 1024 * 1024;

pub fn read(path: &str) -> Result<Value, String> {
    let p = Path::new(path);
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string());
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let size = std::fs::metadata(p).map_err(|e| format!("Could not open {name}: {e}"))?.len();
    let (kind, text) = match ext.as_str() {
        "pdf" => ("PDF", pdf(p, &name)?),
        "docx" => ("Word", docx(p, &name)?),
        _ => {
            if size > MAX_TEXT_FILE {
                return Err(format!("{name} is too large to attach ({} MB).", size / 1024 / 1024));
            }
            let bytes = std::fs::read(p).map_err(|e| format!("Could not read {name}: {e}"))?;
            if looks_binary(&bytes) {
                return Err(format!("{name} is not a text file. Attach PDF, Word (.docx) or text files."));
            }
            ("Text", String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
        }
    };
    let text = tidy(&text);
    if text.trim().is_empty() {
        return Err(format!("No text was found in {name}. A scanned PDF holds only pictures of pages."));
    }
    let total = text.chars().count();
    let cut = total > MAX_CHARS;
    let text: String = if cut { text.chars().take(MAX_CHARS).collect() } else { text };
    Ok(json!({ "name": name, "path": path, "kind": kind, "size": size, "chars": total, "cut": cut, "text": text }))
}

fn pdf(p: &Path, name: &str) -> Result<String, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("Could not read {name}: {e}"))?;
    // pdf-extract can panic on unusual files; keep that from taking Stowaway down.
    std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&bytes))
        .map_err(|_| format!("{name} could not be read. The PDF may be damaged or use an unusual format."))?
        .map_err(|e| format!("{name} could not be read: {e}"))
}

fn docx(p: &Path, name: &str) -> Result<String, String> {
    let f = std::fs::File::open(p).map_err(|e| format!("Could not open {name}: {e}"))?;
    let mut z = zip::ZipArchive::new(f).map_err(|_| format!("{name} is not a valid Word file."))?;
    let mut xml = String::new();
    z.by_name("word/document.xml")
        .map_err(|_| format!("{name} is not a valid Word file."))?
        .read_to_string(&mut xml)
        .map_err(|e| e.to_string())?;
    Ok(docx_text(&xml))
}

/// Text of a Word document.xml: paragraphs become lines, tabs and breaks are kept.
fn docx_text(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 4);
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        out.push_str(&unescape(&rest[..i]));
        let Some(j) = rest[i..].find('>') else { break };
        let tag = &rest[i + 1..i + j];
        if tag == "/w:p" || tag.starts_with("w:br") || tag.starts_with("w:cr") {
            out.push('\n');
        } else if tag.starts_with("w:tab") && !tag.starts_with("w:tabs") {
            out.push('\t');
        }
        rest = &rest[i + j + 1..];
    }
    out
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn looks_binary(b: &[u8]) -> bool {
    let head = &b[..b.len().min(8192)];
    head.contains(&0) && !head.starts_with(&[0xFF, 0xFE]) && !head.starts_with(&[0xFE, 0xFF])
}

/// Trim trailing spaces and squeeze runs of blank lines (PDF text is full of them).
fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blanks = 0;
    for line in s.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blanks += 1;
            if blanks > 1 {
                continue;
            }
        } else {
            blanks = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_xml() {
        let x = r#"<w:document><w:body><w:p><w:r><w:t>Tom &amp; Jerry</w:t></w:r><w:r><w:tab/><w:t>x</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(tidy(&docx_text(x)), "Tom & Jerry\tx\nTwo");
    }

    #[test]
    fn blank_lines() {
        assert_eq!(tidy("a  \n\n\n\nb\n"), "a\n\nb");
    }

    #[test]
    fn binary() {
        assert!(looks_binary(b"MZ\0\0abc"));
        assert!(!looks_binary("çalışma".as_bytes()));
    }

    #[test]
    fn text_file() {
        let d = std::env::temp_dir().join("stowaway-attach-test.txt");
        std::fs::write(&d, "hello\r\nworld").unwrap();
        let v = read(d.to_str().unwrap()).unwrap();
        assert_eq!(v["text"], "hello\nworld");
        assert_eq!(v["kind"], "Text");
        let _ = std::fs::remove_file(d);
    }
}
