//! Model sources: Hugging Face search and file lists, and GGUF header reading for local files.

use crate::util::{err, get_json, Res};
use serde::Serialize;
use std::io::{BufReader, Read, Seek, SeekFrom};

const HF: &str = "https://huggingface.co";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoHit {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
    pub license: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFile {
    pub name: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub quant: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub repo: Option<String>,
    pub revision: Option<String>,
    pub architecture: Option<String>,
    pub name: Option<String>,
    pub context_length: Option<u64>,
    pub license: Option<String>,
    /// Chat template knows tool calls (needed for Agent mode).
    pub tools: bool,
    /// No chat template at all: a base model that only continues text.
    pub base: bool,
    pub gated: bool,
    pub files: Vec<ModelFile>,
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn license_from_tags(tags: &serde_json::Value) -> Option<String> {
    tags.as_array()?
        .iter()
        .filter_map(|t| t.as_str())
        .find_map(|t| t.strip_prefix("license:").map(str::to_string))
}

pub fn search(query: &str) -> Res<Vec<RepoHit>> {
    let url = format!(
        "{HF}/api/models?search={}&filter=gguf&sort=downloads&direction=-1&limit=30",
        enc(query.trim())
    );
    let v = get_json(&url)?;
    Ok(v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    Some(RepoHit {
                        id: m["id"].as_str()?.to_string(),
                        downloads: m["downloads"].as_u64().unwrap_or(0),
                        likes: m["likes"].as_u64().unwrap_or(0),
                        license: license_from_tags(&m["tags"]),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Quant label from a file name such as `Qwen3.5-9B-Q4_K_M.gguf`.
pub fn quant_of(name: &str) -> String {
    let stem = name.trim_end_matches(".gguf");
    let re = regex::Regex::new(r"(?i)(I?Q\d(_[A-Z0-9]+)*|BF16|F16|F32|MXFP4(_MOE)?)$").unwrap();
    let tail = stem.rsplit(['-', '.']).next().unwrap_or(stem);
    re.find(tail)
        .map(|m| m.as_str().to_uppercase())
        .unwrap_or_else(|| tail.to_string())
}

fn template_flags(template: Option<&str>) -> (bool, bool) {
    match template {
        None => (false, true),
        Some(t) => (t.contains("tools") || t.contains("tool_call"), false),
    }
}

pub fn repo_files(repo: &str) -> Res<ModelInfo> {
    let path: String = repo.split('/').map(enc).collect::<Vec<_>>().join("/");
    let meta = get_json(&format!(
        "{HF}/api/models/{path}?expand%5B%5D=gguf&expand%5B%5D=sha&expand%5B%5D=gated&expand%5B%5D=cardData&expand%5B%5D=tags"
    ))?;
    let sha = meta["sha"].as_str().unwrap_or("main").to_string();
    let gguf = &meta["gguf"];
    let template = gguf["chat_template"].as_str();
    let (tools, base) = template_flags(template);
    let tree = get_json(&format!("{HF}/api/models/{path}/tree/{sha}?recursive=true"))?;
    let split = regex::Regex::new(r"-\d{5}-of-\d{5}\.gguf$").unwrap();
    let mut files: Vec<ModelFile> = tree
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|f| f["type"] == "file")
                .filter_map(|f| {
                    let name = f["path"].as_str()?;
                    let lower = name.to_lowercase();
                    if !lower.ends_with(".gguf") || lower.contains("mmproj") || split.is_match(&lower) {
                        return None;
                    }
                    Some(ModelFile {
                        name: name.to_string(),
                        size: f["lfs"]["size"].as_u64().or(f["size"].as_u64()).unwrap_or(0),
                        sha256: f["lfs"]["oid"].as_str().map(str::to_string),
                        quant: quant_of(name.rsplit('/').next().unwrap_or(name)),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort_by_key(|f| f.size);
    Ok(ModelInfo {
        repo: Some(repo.to_string()),
        revision: Some(sha),
        architecture: gguf["architecture"].as_str().map(str::to_string),
        name: Some(repo.rsplit('/').next().unwrap_or(repo).trim_end_matches("-GGUF").to_string()),
        context_length: gguf["context_length"].as_u64(),
        license: meta["cardData"]["license"]
            .as_str()
            .map(str::to_string)
            .or_else(|| license_from_tags(&meta["tags"])),
        tools,
        base,
        gated: meta["gated"].as_bool().unwrap_or(false) || meta["gated"].is_string(),
        files,
    })
}

// ---------- local GGUF header ----------

fn rd<R: Read, const N: usize>(r: &mut R) -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn u32le<R: Read>(r: &mut R) -> std::io::Result<u32> {
    Ok(u32::from_le_bytes(rd::<R, 4>(r)?))
}
fn u64le<R: Read>(r: &mut R) -> std::io::Result<u64> {
    Ok(u64::from_le_bytes(rd::<R, 8>(r)?))
}
fn gstr<R: Read>(r: &mut R) -> std::io::Result<String> {
    let n = u64le(r)? as usize;
    if n > 64 * 1024 * 1024 {
        return Err(std::io::Error::other("string too long"));
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

enum Val {
    Str(String),
    Num(u64),
    Other,
}

fn fixed_size(t: u32) -> Option<i64> {
    Some(match t {
        0 | 1 | 7 => 1,
        2 | 3 => 2,
        4 | 5 | 6 => 4,
        10 | 11 | 12 => 8,
        _ => return None,
    })
}

fn value<R: Read + Seek>(r: &mut R, t: u32) -> std::io::Result<Val> {
    Ok(match t {
        8 => Val::Str(gstr(r)?),
        0 | 1 | 7 => Val::Num(rd::<R, 1>(r)?[0] as u64),
        2 | 3 => Val::Num(u16::from_le_bytes(rd::<R, 2>(r)?) as u64),
        4 | 5 => Val::Num(u32le(r)? as u64),
        6 => {
            u32le(r)?;
            Val::Other
        }
        10 | 11 => Val::Num(u64le(r)?),
        12 => {
            u64le(r)?;
            Val::Other
        }
        9 => {
            let et = u32le(r)?;
            let n = u64le(r)?;
            if let Some(sz) = fixed_size(et) {
                r.seek(SeekFrom::Current(sz * n as i64))?;
            } else {
                for _ in 0..n {
                    value(r, et)?;
                }
            }
            Val::Other
        }
        _ => return Err(std::io::Error::other("unknown GGUF value type")),
    })
}

pub fn local_info(path: &str) -> Res<ModelInfo> {
    let f = std::fs::File::open(path).map_err(err("Could not open the file"))?;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut r = BufReader::with_capacity(1 << 20, f);
    let bad = |e: std::io::Error| format!("This is not a readable GGUF model file ({e}).");
    if &rd::<_, 4>(&mut r).map_err(bad)? != b"GGUF" {
        return Err("This is not a GGUF model file.".into());
    }
    let _version = u32le(&mut r).map_err(bad)?;
    let _tensors = u64le(&mut r).map_err(bad)?;
    let kvs = u64le(&mut r).map_err(bad)?;
    let mut info = ModelInfo::default();
    let mut template: Option<String> = None;
    let mut ctx_by_arch: Vec<(String, u64)> = vec![];
    for _ in 0..kvs {
        let key = gstr(&mut r).map_err(bad)?;
        let t = u32le(&mut r).map_err(bad)?;
        let v = value(&mut r, t).map_err(bad)?;
        match (key.as_str(), v) {
            ("general.architecture", Val::Str(s)) => info.architecture = Some(s),
            ("general.name", Val::Str(s)) => info.name = Some(s),
            ("general.license", Val::Str(s)) => info.license = Some(s),
            ("tokenizer.chat_template", Val::Str(s)) => template = Some(s),
            (k, Val::Num(n)) if k.ends_with(".context_length") => {
                ctx_by_arch.push((k.trim_end_matches(".context_length").to_string(), n))
            }
            _ => {}
        }
    }
    if let Some(arch) = &info.architecture {
        info.context_length = ctx_by_arch.iter().find(|(a, _)| a == arch).map(|(_, n)| *n);
    }
    let (tools, base) = template_flags(template.as_deref());
    info.tools = tools;
    info.base = base;
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let generic = matches!(info.name.as_deref().map(str::to_lowercase).as_deref(), None | Some("") | Some("source") | Some("model") | Some("models"));
    if generic {
        info.name = Some(name.trim_end_matches(".gguf").to_string());
    }
    info.files = vec![ModelFile { quant: quant_of(&name), name, size, sha256: None }];
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quant_names() {
        assert_eq!(quant_of("Qwen3.5-9B-Q4_K_M.gguf"), "Q4_K_M");
        assert_eq!(quant_of("model.IQ4_XS.gguf"), "IQ4_XS");
        assert_eq!(quant_of("x-BF16.gguf"), "BF16");
    }
    #[test]
    fn template() {
        assert_eq!(template_flags(None), (false, true));
        assert_eq!(template_flags(Some("{% if tools %}")), (true, false));
        assert_eq!(template_flags(Some("{{ messages }}")), (false, false));
    }
}
