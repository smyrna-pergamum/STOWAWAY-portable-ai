//! `stowaway-doc`: turns Markdown into PDF, Word (.docx) or HTML, offline.
//! The agent writes Markdown and calls `stowaway-doc in.md out.pdf` from its shell tool.
//! PDF text uses the computer's own fonts (or fonts in Stowaway/fonts on the USB), so every
//! language the font covers works, Turkish included.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Run>),
    Para(Vec<Run>),
    /// marker is "•" or "3." etc.; depth starts at 0.
    Item { marker: String, depth: usize, runs: Vec<Run> },
    Quote(Vec<Run>),
    Code(String),
    Rule,
    Table(Vec<Vec<Vec<Run>>>),
}

/// Command line: `make-doc <input.md> <output.pdf|.docx|.html>`. Returns the exit code.
pub fn cli(args: &[String]) -> i32 {
    let usage = "Usage: stowaway-doc <input.md> <output.pdf | output.docx | output.html>\nWrite the document in Markdown first; the output type follows the output file's extension.";
    if args.len() != 2 {
        eprintln!("{usage}");
        return 2;
    }
    match convert(Path::new(&args[0]), Path::new(&args[1])) {
        Ok(()) => {
            println!("Wrote {}", args[1]);
            0
        }
        Err(e) => {
            eprintln!("stowaway-doc: {e}");
            1
        }
    }
}

pub fn convert(input: &Path, output: &Path) -> Result<(), String> {
    let md = std::fs::read_to_string(input).map_err(|e| format!("could not read {}: {e}", input.display()))?;
    let ext = output.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let blocks = parse(&md);
    let title = blocks
        .iter()
        .find_map(|b| match b {
            Block::Heading(1, r) => Some(plain(r)),
            _ => None,
        })
        .unwrap_or_else(|| input.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    match ext.as_str() {
        "html" | "htm" => std::fs::write(output, html(&md, &title)).map_err(|e| e.to_string()),
        "docx" => docx(&blocks, &title, output),
        "pdf" => pdf(&blocks, &title, output),
        _ => Err("the output file must end in .pdf, .docx or .html".into()),
    }
}

fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

// ---------- Markdown → blocks ----------

pub fn parse(md: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut runs: Vec<Run> = Vec::new();
    let (mut bold, mut italic, mut link) = (0, 0, 0);
    let mut lists: Vec<Option<u64>> = Vec::new(); // None = bullets, Some(n) = next number
    let mut item: Option<(String, usize)> = None;
    let mut quote = 0;
    let mut code: Option<String> = None;
    let mut table: Option<Vec<Vec<Vec<Run>>>> = None;
    let mut heading: Option<u8> = None;

    let push = |runs: &mut Vec<Run>, text: &str, bold: bool, italic: bool, code: bool, link: bool| {
        if let Some(last) = runs.last_mut() {
            if (last.bold, last.italic, last.code, last.link) == (bold, italic, code, link) {
                last.text.push_str(text);
                return;
            }
        }
        runs.push(Run { text: text.to_string(), bold, italic, code, link });
    };
    // Close the current list item's text (if any) as one block.
    fn flush_item(out: &mut Vec<Block>, item: &mut Option<(String, usize)>, runs: &mut Vec<Run>) {
        if let Some((marker, depth)) = item.as_mut() {
            if !runs.is_empty() {
                out.push(Block::Item { marker: std::mem::take(marker), depth: *depth, runs: std::mem::take(runs) });
            }
        }
    }

    for ev in Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                });
                runs.clear();
            }
            Event::End(TagEnd::Heading(_)) => out.push(Block::Heading(heading.take().unwrap_or(1), std::mem::take(&mut runs))),
            Event::Start(Tag::Paragraph) => {
                if item.is_none() && table.is_none() {
                    runs.clear();
                } else if !runs.is_empty() {
                    push(&mut runs, " ", false, false, false, false);
                }
            }
            Event::End(TagEnd::Paragraph) => {
                if item.is_none() && table.is_none() {
                    let r = std::mem::take(&mut runs);
                    out.push(if quote > 0 { Block::Quote(r) } else { Block::Para(r) });
                }
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote -= 1,
            Event::Start(Tag::List(start)) => {
                flush_item(&mut out, &mut item, &mut runs);
                lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush_item(&mut out, &mut item, &mut runs);
                runs.clear();
                let depth = lists.len().saturating_sub(1);
                let marker = match lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".to_string(),
                };
                item = Some((marker, depth));
            }
            Event::End(TagEnd::Item) => {
                flush_item(&mut out, &mut item, &mut runs);
                item = if lists.len() > 1 { Some((String::new(), lists.len() - 2)) } else { None };
                // An empty marker continues the parent item after a nested list.
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
                code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                let c = code.take().unwrap_or_default();
                out.push(Block::Code(c.trim_end_matches('\n').to_string()));
            }
            Event::Start(Tag::Table(_)) => table = Some(Vec::new()),
            Event::End(TagEnd::Table) => out.push(Block::Table(table.take().unwrap_or_default())),
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                if let Some(t) = table.as_mut() {
                    t.push(Vec::new());
                }
            }
            Event::Start(Tag::TableCell) => runs.clear(),
            Event::End(TagEnd::TableCell) => {
                if let Some(row) = table.as_mut().and_then(|t| t.last_mut()) {
                    row.push(std::mem::take(&mut runs));
                }
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold -= 1,
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic -= 1,
            Event::Start(Tag::Link { .. }) => link += 1,
            Event::End(TagEnd::Link) => link -= 1,
            Event::Rule => out.push(Block::Rule),
            Event::Text(t) => {
                if let Some(c) = code.as_mut() {
                    c.push_str(&t);
                } else {
                    push(&mut runs, &t, bold > 0, italic > 0, false, link > 0);
                }
            }
            Event::Code(t) => push(&mut runs, &t, bold > 0, italic > 0, true, link > 0),
            Event::SoftBreak => push(&mut runs, " ", bold > 0, italic > 0, false, link > 0),
            Event::HardBreak => push(&mut runs, "\n", bold > 0, italic > 0, false, link > 0),
            Event::Html(h) | Event::InlineHtml(h) => {
                let t = h.trim();
                if t.eq_ignore_ascii_case("<br>") || t.eq_ignore_ascii_case("<br/>") || t.eq_ignore_ascii_case("<br />") {
                    push(&mut runs, "\n", false, false, false, false);
                }
            }
            _ => {}
        }
    }
    out
}

// ---------- HTML ----------

pub fn html(md: &str, title: &str) -> String {
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH));
    format!(
        r#"<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{}</title>
<style>
:root {{ color-scheme: light dark; --ink:#1d232b; --muted:#5b6672; --line:#d9dee4; --soft:#f3f5f7; --accent:#1f6f8b; }}
@media (prefers-color-scheme: dark) {{ :root {{ --ink:#e6e9ed; --muted:#a3adb8; --line:#39424c; --soft:#232a31; --accent:#6cc3dd; }} body {{ background:#171c21; }} }}
body {{ font: 16px/1.6 system-ui, -apple-system, "Segoe UI", Roboto, sans-serif; color: var(--ink); max-width: 780px; margin: 48px auto; padding: 0 24px; }}
h1, h2, h3 {{ line-height: 1.25; margin: 1.6em 0 .5em; }} h1 {{ font-size: 2em; margin-top: 0; }}
a {{ color: var(--accent); }} hr {{ border: 0; border-top: 1px solid var(--line); margin: 2em 0; }}
code {{ font-family: ui-monospace, Consolas, monospace; font-size: .9em; background: var(--soft); padding: .1em .35em; border-radius: 4px; }}
pre {{ background: var(--soft); padding: 12px 14px; border-radius: 8px; overflow: auto; }} pre code {{ background: none; padding: 0; }}
blockquote {{ margin: 1em 0; padding: .2em 1em; border-left: 3px solid var(--line); color: var(--muted); }}
table {{ border-collapse: collapse; margin: 1em 0; }} th, td {{ border: 1px solid var(--line); padding: 6px 10px; text-align: left; }} th {{ background: var(--soft); }}
img {{ max-width: 100%; }}
@media print {{ body {{ margin: 0; max-width: none; }} }}
</style></head>
<body>
{}</body></html>
"#,
        xml_escape(title),
        body
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ---------- Word (.docx) ----------

fn docx(blocks: &[Block], title: &str, output: &Path) -> Result<(), String> {
    let mut body = String::new();
    for b in blocks {
        match b {
            Block::Heading(l, r) => body.push_str(&para(&format!("<w:pStyle w:val=\"Heading{}\"/>", l.min(&3)), r)),
            Block::Para(r) => body.push_str(&para("", r)),
            Block::Quote(r) => body.push_str(&para("<w:pStyle w:val=\"Quote\"/>", r)),
            Block::Item { marker, depth, runs } => {
                let left = 360 * (depth + 1);
                let mut r = vec![Run { text: if marker.is_empty() { String::new() } else { format!("{marker}\t") }, ..Default::default() }];
                r.extend(runs.iter().cloned());
                let hang = if marker.is_empty() { 0 } else { 360 };
                body.push_str(&para(&format!("<w:pStyle w:val=\"ListParagraph\"/><w:ind w:left=\"{left}\" w:hanging=\"{hang}\"/>"), &r));
            }
            Block::Code(c) => {
                for line in c.split('\n') {
                    body.push_str(&para("<w:pStyle w:val=\"Code\"/>", &[Run { text: line.to_string(), ..Default::default() }]));
                }
            }
            Block::Rule => body.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"B0B8C0\"/></w:pBdr></w:pPr></w:p>"),
            Block::Table(rows) => {
                body.push_str("<w:tbl><w:tblPr><w:tblStyle w:val=\"Table\"/><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>");
                for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                    body.push_str(&format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"B0B8C0\"/>"));
                }
                body.push_str("</w:tblBorders></w:tblPr>");
                for (i, row) in rows.iter().enumerate() {
                    body.push_str("<w:tr>");
                    for cell in row {
                        let mut c = cell.clone();
                        if i == 0 {
                            c.iter_mut().for_each(|r| r.bold = true);
                        }
                        let shade = if i == 0 { "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF1F4\"/>" } else { "" };
                        body.push_str(&format!("<w:tc><w:tcPr>{shade}</w:tcPr>{}</w:tc>", para("", &c)));
                    }
                    body.push_str("</w:tr>");
                }
                body.push_str("</w:tbl>");
                body.push_str("<w:p/>");
            }
        }
    }
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1418" w:right="1418" w:bottom="1418" w:left="1418" w:header="709" w:footer="709" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let core = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>Stowaway</dc:creator></cp:coreProperties>"#,
        xml_escape(title)
    );
    let files: [(&str, &str); 6] = [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", RELS),
        ("word/_rels/document.xml.rels", DOC_RELS),
        ("word/styles.xml", STYLES),
        ("word/document.xml", &document),
        ("docProps/core.xml", &core),
    ];
    let f = std::fs::File::create(output).map_err(|e| format!("could not write {}: {e}", output.display()))?;
    let mut z = zip::ZipWriter::new(f);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        z.start_file(name, opt).map_err(|e| e.to_string())?;
        z.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn para(ppr: &str, runs: &[Run]) -> String {
    let mut s = format!("<w:p><w:pPr>{ppr}</w:pPr>");
    for r in runs {
        let mut rpr = String::new();
        if r.bold {
            rpr.push_str("<w:b/>");
        }
        if r.italic {
            rpr.push_str("<w:i/>");
        }
        if r.code {
            rpr.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F1F3F5\"/>");
        }
        if r.link {
            rpr.push_str("<w:color w:val=\"1F6F8B\"/><w:u w:val=\"single\"/>");
        }
        for (i, part) in r.text.split('\n').enumerate() {
            if i > 0 {
                s.push_str("<w:r><w:br/></w:r>");
            }
            if part.is_empty() {
                continue;
            }
            for (j, seg) in part.split('\t').enumerate() {
                if j > 0 {
                    s.push_str("<w:r><w:tab/></w:r>");
                }
                if !seg.is_empty() {
                    s.push_str(&format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", xml_escape(seg)));
                }
            }
        }
    }
    s.push_str("</w:p>");
    s
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;
const DOC_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="140" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="360" w:after="160"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:color w:val="1D232B"/><w:sz w:val="36"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="280" w:after="120"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:color w:val="1F6F8B"/><w:sz w:val="28"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="200" w:after="80"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="24"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="60"/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:ind w:left="567"/><w:pBdr><w:left w:val="single" w:sz="12" w:space="8" w:color="B0B8C0"/></w:pBdr></w:pPr><w:rPr><w:i/><w:color w:val="5B6672"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:shd w:val="clear" w:color="auto" w:fill="F1F3F5"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/><w:sz w:val="19"/></w:rPr></w:style>
<w:style w:type="table" w:styleId="Table"><w:name w:val="Stowaway Table"/><w:tblPr><w:tblCellMar><w:top w:w="60" w:type="dxa"/><w:left w:w="100" w:type="dxa"/><w:bottom w:w="60" w:type="dxa"/><w:right w:w="100" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
</w:styles>"#;

// ---------- PDF ----------

const SANS: &[[&str; 4]] = &[
    ["Sans-Regular.ttf", "Sans-Bold.ttf", "Sans-Italic.ttf", "Sans-BoldItalic.ttf"],
    ["arial.ttf", "arialbd.ttf", "ariali.ttf", "arialbi.ttf"],
    ["Arial.ttf", "Arial Bold.ttf", "Arial Italic.ttf", "Arial Bold Italic.ttf"],
    ["DejaVuSans.ttf", "DejaVuSans-Bold.ttf", "DejaVuSans-Oblique.ttf", "DejaVuSans-BoldOblique.ttf"],
    ["LiberationSans-Regular.ttf", "LiberationSans-Bold.ttf", "LiberationSans-Italic.ttf", "LiberationSans-BoldItalic.ttf"],
    ["NotoSans-Regular.ttf", "NotoSans-Bold.ttf", "NotoSans-Italic.ttf", "NotoSans-BoldItalic.ttf"],
];
const MONO: &[[&str; 4]] = &[
    ["Mono-Regular.ttf", "Mono-Bold.ttf", "Mono-Italic.ttf", "Mono-BoldItalic.ttf"],
    ["consola.ttf", "consolab.ttf", "consolai.ttf", "consolaz.ttf"],
    ["cour.ttf", "courbd.ttf", "couri.ttf", "courbi.ttf"],
    ["Courier New.ttf", "Courier New Bold.ttf", "Courier New Italic.ttf", "Courier New Bold Italic.ttf"],
    ["DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf", "DejaVuSansMono-Oblique.ttf", "DejaVuSansMono-BoldOblique.ttf"],
    ["LiberationMono-Regular.ttf", "LiberationMono-Bold.ttf", "LiberationMono-Italic.ttf", "LiberationMono-BoldItalic.ttf"],
];

fn font_dirs() -> Vec<PathBuf> {
    let mut d = Vec::new();
    if let Some(root) = crate::usb::find_root() {
        d.push(root.join("Stowaway").join("fonts"));
    }
    if let Ok(w) = std::env::var("WINDIR") {
        d.push(PathBuf::from(w).join("Fonts"));
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        d.push(PathBuf::from(l).join("Microsoft").join("Windows").join("Fonts"));
    }
    for p in [
        "/System/Library/Fonts/Supplemental",
        "/Library/Fonts",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/dejavu-sans-fonts",
        "/usr/share/fonts/dejavu-sans-mono-fonts",
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype/liberation",
        "/usr/share/fonts/liberation-sans",
        "/usr/share/fonts/liberation-mono",
        "/usr/share/fonts/truetype/noto",
        "/usr/share/fonts/noto",
    ] {
        d.push(PathBuf::from(p));
    }
    d
}

fn find_family(sets: &[[&str; 4]]) -> Option<[PathBuf; 4]> {
    let dirs = font_dirs();
    for set in sets {
        // The four styles may sit in sibling folders (Fedora splits them), so look for each one.
        let found: Vec<PathBuf> = set.iter().filter_map(|name| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())).collect();
        if found.len() == 4 {
            return Some([found[0].clone(), found[1].clone(), found[2].clone(), found[3].clone()]);
        }
    }
    None
}

fn load_family(p: &[PathBuf; 4]) -> Result<genpdf::fonts::FontFamily<genpdf::fonts::FontData>, String> {
    let load = |p: &PathBuf| {
        let bytes = std::fs::read(p).map_err(|e| format!("could not read font {}: {e}", p.display()))?;
        genpdf::fonts::FontData::new(bytes, None).map_err(|e| format!("could not use font {}: {e}", p.display()))
    };
    Ok(genpdf::fonts::FontFamily { regular: load(&p[0])?, bold: load(&p[1])?, italic: load(&p[2])?, bold_italic: load(&p[3])? })
}

fn pdf(blocks: &[Block], title: &str, output: &Path) -> Result<(), String> {
    use genpdf::{elements, style::Style, Element, Margins};

    let sans = find_family(SANS).ok_or("no usable font was found for PDF. Put Sans-Regular/Bold/Italic/BoldItalic.ttf in Stowaway/fonts on the USB.")?;
    let mut doc = genpdf::Document::new(load_family(&sans)?);
    let mut font_files: Vec<PathBuf> = sans.to_vec();
    // The mono family is only embedded when the document has code in it.
    let has_code = blocks.iter().any(|b| match b {
        Block::Code(_) => true,
        Block::Heading(_, r) | Block::Para(r) | Block::Quote(r) | Block::Item { runs: r, .. } => r.iter().any(|x| x.code),
        Block::Table(t) => t.iter().flatten().flatten().any(|x| x.code),
        Block::Rule => false,
    });
    let mono = match find_family(MONO).filter(|_| has_code) {
        Some(m) => {
            font_files.extend(m.iter().cloned());
            Some(doc.add_font_family(load_family(&m)?))
        }
        None => None,
    };
    doc.set_title(title);
    doc.set_font_size(11);
    doc.set_line_spacing(1.3);
    doc.set_minimal_conformance();
    let mut deco = genpdf::SimplePageDecorator::new();
    deco.set_margins(20);
    deco.set_header(|page| {
        let mut p = elements::Paragraph::default();
        if page > 1 {
            p.push_styled(format!("{page}"), Style::new().with_font_size(8).with_color(genpdf::style::Color::Rgb(140, 150, 160)));
        }
        p.aligned(genpdf::Alignment::Right).padded(Margins::trbl(0, 0, 4, 0))
    });
    doc.set_page_decorator(deco);

    let code_style = |s: Style| match mono {
        Some(m) => s.with_font_family(m).with_font_size(10),
        None => s.with_font_size(10),
    };
    let styled = |runs: &[Run], base: Style| -> elements::Paragraph {
        let mut p = elements::Paragraph::default();
        for r in runs {
            let mut s = base;
            if r.bold {
                s = s.bold();
            }
            if r.italic {
                s = s.italic();
            }
            if r.code {
                s = code_style(s);
            }
            if r.link {
                s = s.with_color(genpdf::style::Color::Rgb(31, 111, 139));
            }
            // genpdf has no line break inside a paragraph; a newline becomes a space.
            p.push_styled(r.text.replace('\n', " "), s);
        }
        p
    };

    for b in blocks {
        match b {
            Block::Heading(l, r) => {
                let size = match l {
                    1 => 20,
                    2 => 15,
                    3 => 12,
                    _ => 11,
                };
                let mut s = Style::new().bold().with_font_size(size);
                if *l == 2 {
                    s = s.with_color(genpdf::style::Color::Rgb(31, 111, 139));
                }
                doc.push(styled(r, s).padded(Margins::trbl(if *l == 1 { 0 } else { 5 }, 0, 2, 0)));
            }
            Block::Para(r) => doc.push(styled(r, Style::new()).padded(Margins::trbl(0, 0, 3, 0))),
            Block::Quote(r) => doc.push(
                styled(r, Style::new().italic().with_color(genpdf::style::Color::Rgb(91, 102, 114))).padded(Margins::trbl(0, 0, 3, 8)),
            ),
            Block::Item { marker, depth, runs } => {
                let indent = 6 * (*depth as i32) + 2;
                let mut layout = elements::TableLayout::new(vec![1, 24]);
                let m = elements::Paragraph::new(marker.clone());
                let row = layout.row().element(m).element(styled(runs, Style::new()));
                row.push().map_err(|e| e.to_string())?;
                doc.push(layout.padded(Margins::trbl(0, 0, 1, indent as f64)));
            }
            Block::Code(c) => {
                let mut lay = elements::LinearLayout::vertical();
                for line in c.split('\n') {
                    let lead = line.len() - line.trim_start_matches(' ').len();
                    let text = format!("{}{}", "\u{a0}".repeat(lead), line.trim_start_matches(' ').replace('\t', "\u{a0}\u{a0}\u{a0}\u{a0}"));
                    let mut p = elements::Paragraph::default();
                    p.push_styled(if text.is_empty() { "\u{a0}".to_string() } else { text }, code_style(Style::new()));
                    lay.push(p);
                }
                let mut frame = elements::TableLayout::new(vec![1]);
                frame.set_cell_decorator(elements::FrameCellDecorator::new(true, true, false));
                frame.row().element(lay.padded(Margins::trbl(2, 3, 2, 3))).push().map_err(|e| e.to_string())?;
                doc.push(frame.padded(Margins::trbl(1, 0, 4, 0)));
            }
            Block::Rule => doc.push(elements::Break::new(1)),
            Block::Table(rows) => {
                let cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
                let mut t = elements::TableLayout::new(vec![1; cols]);
                t.set_cell_decorator(elements::FrameCellDecorator::new(true, true, false));
                for (i, row) in rows.iter().enumerate() {
                    let mut r = t.row();
                    for c in 0..cols {
                        let empty = Vec::new();
                        let runs = row.get(c).unwrap_or(&empty);
                        let base = if i == 0 { Style::new().bold() } else { Style::new() };
                        r = r.element(styled(runs, base.with_font_size(10)).padded(Margins::trbl(1, 2, 1, 2)));
                    }
                    r.push().map_err(|e| e.to_string())?;
                }
                doc.push(t.padded(Margins::trbl(1, 0, 4, 0)));
            }
        }
    }
    doc.render_to_file(output).map_err(|e| format!("could not write {}: {e}", output.display()))?;
    // Every character that can appear: the text, list markers, page numbers, spaces.
    let mut chars: std::collections::BTreeSet<char> = "0123456789.• \u{a0}".chars().collect();
    for b in blocks {
        match b {
            Block::Heading(_, r) | Block::Para(r) | Block::Quote(r) => chars.extend(r.iter().flat_map(|x| x.text.chars())),
            Block::Item { marker, runs, .. } => {
                chars.extend(marker.chars());
                chars.extend(runs.iter().flat_map(|x| x.text.chars()));
            }
            Block::Code(c) => chars.extend(c.chars()),
            Block::Table(t) => chars.extend(t.iter().flatten().flatten().flat_map(|x| x.text.chars())),
            Block::Rule => {}
        }
    }
    shrink_fonts(output, &font_files, &chars)
}

/// printpdf embeds whole font files, uncompressed (5 MB for a one-page PDF). Replace each with a
/// subset holding only the glyphs used (glyph ids stay the same, so the text is unchanged) and
/// compress it. If anything goes wrong the big but valid PDF is kept.
fn shrink_fonts(pdf: &Path, fonts: &[PathBuf], chars: &std::collections::BTreeSet<char>) -> Result<(), String> {
    let mut subsets: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut all_gids = std::collections::HashSet::new();
    for f in fonts {
        let Ok(data) = std::fs::read(f) else { continue };
        let Some(font) = rusttype::Font::try_from_bytes(&data) else { continue };
        let mut gids: Vec<u16> = std::iter::once(0).chain(chars.iter().map(|c| font.glyph(*c).id().0)).collect();
        gids.sort_unstable();
        gids.dedup();
        all_gids.extend(gids.iter().copied());
        if let Ok(sub) = subsetter::subset(&data, 0, subsetter::Profile::pdf(&gids)) {
            subsets.push((data, sub));
        }
    }
    let Ok(mut doc) = lopdf::Document::load(pdf) else { return Ok(()) };
    let mut changed = false;
    for obj in doc.objects.values_mut() {
        changed |= trim_widths(obj, &all_gids);
        if let lopdf::Object::Stream(st) = obj {
            changed |= trim_to_unicode(st, &all_gids);
            if let Some((_, sub)) = subsets.iter().find(|(full, _)| full.len() == st.content.len() && *full == st.content) {
                let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
                if z.write_all(sub).is_err() {
                    continue;
                }
                let Ok(packed) = z.finish() else { continue };
                st.dict.set("Length1", sub.len() as i64);
                st.dict.set("Filter", lopdf::Object::Name(b"FlateDecode".to_vec()));
                st.set_content(packed);
                st.allows_compression = false;
                changed = true;
            }
        }
    }
    if changed {
        doc.compress();
        let tmp = pdf.with_extension("pdf.part");
        if doc.save(&tmp).is_ok() {
            std::fs::rename(&tmp, pdf).map_err(|e| e.to_string())?;
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Ok(())
}

/// The ToUnicode map (glyph → character, used for copying and searching text) also lists every
/// glyph, some with invalid 5-digit values. Keep the glyphs in use, written as proper UTF-16.
fn trim_to_unicode(st: &mut lopdf::Stream, keep: &std::collections::HashSet<u16>) -> bool {
    use std::io::Read;
    let flate = matches!(st.dict.get(b"Filter"), Ok(lopdf::Object::Name(n)) if n == b"FlateDecode");
    let raw = if flate {
        let mut out = Vec::new();
        if flate2::read::ZlibDecoder::new(&st.content[..]).read_to_end(&mut out).is_err() {
            return false;
        }
        out
    } else {
        st.content.clone()
    };
    let Ok(text) = String::from_utf8(raw) else { return false };
    if !text.contains("begincmap") || !text.contains("beginbfchar") {
        return false;
    }
    let (Some(first), Some(last)) = (text.find("beginbfchar"), text.rfind("endbfchar")) else { return false };
    let head_end = text[..first].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let tail = &text[last + "endbfchar".len()..];
    let mut pairs = Vec::new();
    for line in text[first..last].lines() {
        let parts: Vec<&str> = line.split_whitespace().map(|p| p.trim_matches(|c| c == '<' || c == '>')).collect();
        if parts.len() != 2 || line.contains("bfchar") {
            continue;
        }
        let (Ok(g), Ok(u)) = (u16::from_str_radix(parts[0], 16), u32::from_str_radix(parts[1], 16)) else { continue };
        let Some(ch) = char::from_u32(u) else { continue };
        // The hyphen glyph is often listed as a soft hyphen too; copying text should give "-".
        let ch = if ch == '\u{ad}' { '-' } else { ch };
        if keep.contains(&g) {
            let mut buf = [0u16; 2];
            let hex: String = ch.encode_utf16(&mut buf).iter().map(|x| format!("{x:04x}")).collect();
            pairs.push(format!("<{g:04x}> <{hex}>"));
        }
    }
    let mut out = text[..head_end].to_string();
    for chunk in pairs.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n{}\nendbfchar\n", chunk.len(), chunk.join("\n")));
    }
    out.push_str(tail.trim_start_matches('\n'));
    st.dict.remove(b"Filter");
    st.set_content(out.into_bytes());
    true
}

/// A CID font's width list (`/W [gid [w ...] ...]`) names every glyph of the font. Keep only the
/// glyphs in use; the others are never drawn.
fn trim_widths(obj: &mut lopdf::Object, keep: &std::collections::HashSet<u16>) -> bool {
    use lopdf::Object;
    match obj {
        Object::Array(a) => a.iter_mut().fold(false, |c, o| trim_widths(o, keep) | c),
        Object::Dictionary(d) => {
            let mut changed = false;
            let cid = matches!(d.get(b"Subtype"), Ok(Object::Name(n)) if n == b"CIDFontType2");
            if cid {
                if let Ok(Object::Array(w)) = d.get(b"W") {
                    let mut out = Vec::new();
                    let mut i = 0;
                    while i + 1 < w.len() {
                        match (&w[i], &w[i + 1]) {
                            (Object::Integer(start), Object::Array(ws)) => {
                                for (k, v) in ws.iter().enumerate() {
                                    let g = *start + k as i64;
                                    if g <= u16::MAX as i64 && keep.contains(&(g as u16)) {
                                        out.push(Object::Integer(g));
                                        out.push(Object::Array(vec![v.clone()]));
                                    }
                                }
                                i += 2;
                            }
                            // `first last width` ranges are already short; keep them.
                            (Object::Integer(_), Object::Integer(_)) if i + 2 < w.len() => {
                                out.extend(w[i..i + 3].iter().cloned());
                                i += 3;
                            }
                            _ => {
                                out = w.clone();
                                break;
                            }
                        }
                    }
                    if out.len() < w.len() || out.iter().map(|o| if let Object::Array(x) = o { x.len() } else { 1 }).sum::<usize>() < 64 {
                        d.set("W", Object::Array(out));
                        changed = true;
                    }
                }
            }
            for (_, v) in d.iter_mut() {
                changed |= trim_widths(v, keep);
            }
            changed
        }
        Object::Stream(s) => {
            let mut o = Object::Dictionary(std::mem::take(&mut s.dict));
            let c = trim_widths(&mut o, keep);
            if let Object::Dictionary(d) = o {
                s.dict = d;
            }
            c
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Rapor başlığı\n\nBir **kalın** ve *eğik* söz, `kod` ve [bağlantı](https://x.y).\n\n## Liste\n\n- bir\n- iki\n  1. alt\n  2. alt iki\n\n> alıntı\n\n```\nfn main() {\n    println!(\"hi\");\n}\n```\n\n| Ad | Değer |\n|---|---|\n| ç | ğ |\n\n---\n\nSon.\n";

    #[test]
    fn parses_blocks() {
        let b = parse(SAMPLE);
        assert!(matches!(&b[0], Block::Heading(1, r) if plain(r) == "Rapor başlığı"));
        assert!(matches!(&b[1], Block::Para(r) if r.iter().any(|x| x.bold && x.text == "kalın") && r.iter().any(|x| x.code)));
        let items: Vec<_> = b.iter().filter_map(|x| if let Block::Item { marker, depth, runs } = x { Some((marker.as_str(), *depth, plain(runs))) } else { None }).collect();
        assert_eq!(items, vec![("•", 0, "bir".into()), ("•", 0, "iki".into()), ("1.", 1, "alt".into()), ("2.", 1, "alt iki".into())]);
        assert!(b.iter().any(|x| matches!(x, Block::Quote(_))));
        assert!(b.iter().any(|x| matches!(x, Block::Code(c) if c.contains("    println"))));
        assert!(b.iter().any(|x| matches!(x, Block::Table(t) if t.len() == 2 && t[1].len() == 2)));
    }

    #[test]
    fn writes_all_formats() {
        let dir = std::env::temp_dir().join("stowaway-doc-test");
        let _ = std::fs::create_dir_all(&dir);
        let md = dir.join("in.md");
        std::fs::write(&md, SAMPLE).unwrap();
        for ext in ["html", "docx", "pdf"] {
            let out = dir.join(format!("out.{ext}"));
            convert(&md, &out).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let n = std::fs::metadata(&out).unwrap().len();
            assert!(n > 500, "{ext} too small");
            if ext == "pdf" {
                assert!(n < 400_000, "pdf is {n} bytes; fonts were not shrunk");
                // The text must still come out of the shrunk PDF.
                let t = pdf_extract::extract_text(&out).unwrap();
                assert!(t.contains("Rapor") && t.contains("kalın") && !t.contains('\u{ad}'), "{t}");
            }
        }
        let h = std::fs::read_to_string(dir.join("out.html")).unwrap();
        assert!(h.contains("<title>Rapor başlığı</title>") && h.contains("<table>"));
        assert!(convert(&md, &dir.join("out.xyz")).is_err());
    }
}
