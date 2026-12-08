//! Finds the right llama.cpp, agent and Stowaway app downloads for a target system.
//!
//! llama.cpp builds are published as pre-releases tagged `bNNNNN`; `/releases/latest` is not used
//! (it held only a nightly-tag.txt during testing). Asset names come from a pattern table.

use crate::util::{get_json, Res};
use serde::Serialize;

/// llama.cpp build that was tested with Stowaway.
pub const TESTED_LLAMA: &str = "b13071";
/// The agent version is pinned: its HTTP API is young and changes between releases.
pub const AGENT_VERSION: &str = "v2.4.6";
const AGENT_REPO: &str = "anomalyco/opencode";
const LLAMA_REPO: &str = "ggml-org/llama.cpp";
const APP_REPO: &str = "smyrna-pergamum/STOWAWAY-portable-ai";

pub const TARGETS: [&str; 6] = [
    "windows-x64",
    "windows-arm64",
    "linux-x64",
    "linux-arm64",
    "macos-arm64",
    "macos-x64",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
    /// Where it goes under `Stowaway/` on the USB.
    pub dest: String,
    pub kind: String,
    pub version: String,
}

fn llama_patterns(target: &str, accel: &str) -> Vec<(&'static str, &'static str)> {
    // (backend folder, asset suffix)
    let cpu = match target {
        "windows-x64" => "-bin-win-cpu-x64.zip",
        "windows-arm64" => "-bin-win-cpu-arm64.zip",
        "linux-x64" => "-bin-ubuntu-x64.tar.gz",
        "linux-arm64" => "-bin-ubuntu-arm64.tar.gz",
        "macos-arm64" => "-bin-macos-arm64.tar.gz",
        "macos-x64" => "-bin-macos-x64.tar.gz",
        _ => return vec![],
    };
    let vulkan = match target {
        "windows-x64" => Some("-bin-win-vulkan-x64.zip"),
        "windows-arm64" => Some("-bin-win-vulkan-arm64.zip"),
        "linux-x64" => Some("-bin-ubuntu-vulkan-x64.tar.gz"),
        "linux-arm64" => Some("-bin-ubuntu-vulkan-arm64.tar.gz"),
        _ => None,
    };
    let mut out = vec![("cpu", cpu)];
    if accel != "cpu" {
        if let Some(v) = vulkan {
            out.push(("vulkan", v));
        }
    }
    out
}

fn agent_asset(target: &str) -> Option<&'static str> {
    Some(match target {
        "windows-x64" => "opencode-windows-x64-baseline.zip",
        "windows-arm64" => "opencode-windows-arm64.zip",
        "linux-x64" => "opencode-linux-x64-baseline.tar.gz",
        "linux-arm64" => "opencode-linux-arm64.tar.gz",
        "macos-arm64" => "opencode-darwin-arm64.zip",
        "macos-x64" => "opencode-darwin-x64-baseline.zip",
        _ => return None,
    })
}

fn to_asset(a: &serde_json::Value, dest: String, kind: &str, version: &str) -> Option<Asset> {
    Some(Asset {
        name: a["name"].as_str()?.to_string(),
        url: a["browser_download_url"].as_str()?.to_string(),
        size: a["size"].as_u64().unwrap_or(0),
        sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(str::to_string),
        dest,
        kind: kind.to_string(),
        version: version.to_string(),
    })
}

/// `build` is "tested" (default), "latest", or an exact build such as "b13075" (used to repair).
pub fn llama(target: &str, accel: &str, build: &str) -> Res<Vec<Asset>> {
    let rel = if build == "latest" {
        let list = get_json(&format!("https://api.github.com/repos/{LLAMA_REPO}/releases?per_page=10"))?;
        let tag = regex::Regex::new(r"^b\d+$").unwrap();
        list.as_array()
            .and_then(|a| {
                a.iter().find(|r| {
                    tag.is_match(r["tag_name"].as_str().unwrap_or(""))
                        && r["assets"].as_array().map(|x| x.len() > 5).unwrap_or(false)
                })
            })
            .cloned()
            .ok_or("No llama.cpp build found on GitHub.")?
    } else {
        let exact = regex::Regex::new(r"^b\d+$").unwrap().is_match(build);
        let tag = if exact { build } else { TESTED_LLAMA };
        get_json(&format!("https://api.github.com/repos/{LLAMA_REPO}/releases/tags/{tag}"))?
    };
    let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
    let assets = rel["assets"].as_array().cloned().unwrap_or_default();
    let mut out = vec![];
    for (backend, suffix) in llama_patterns(target, accel) {
        let name = format!("llama-{tag}{suffix}");
        match assets.iter().find(|a| a["name"] == name.as_str()) {
            Some(a) => out.extend(to_asset(a, format!("runtime/{target}/{backend}"), "llama", &tag)),
            None if backend == "cpu" => {
                return Err(format!("llama.cpp {tag} has no package for {target} ({name})."))
            }
            None => {}
        }
    }
    Ok(out)
}

/// Stowaway Agent (our build of OpenCode with its own folders and port), from this project's releases.
/// `STOWAWAY_AGENT_ZIP` may point at a local build archive (for development).
/// Falls back to the pinned upstream OpenCode release when no Stowaway Agent build is published yet.
pub fn agent(target: &str) -> Res<Asset> {
    if let Some(local) = std::env::var_os("STOWAWAY_AGENT_ZIP") {
        let p = std::path::PathBuf::from(local);
        if p.is_file() {
            return Ok(Asset {
                name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                url: format!("file:{}", p.display()),
                size: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
                sha256: None,
                dest: format!("agent/{target}"),
                kind: "agent".into(),
                version: "local-build".into(),
            });
        }
    }
    if let Ok(rel) = get_json(&format!("https://api.github.com/repos/{APP_REPO}/releases?per_page=10")) {
        let want = format!("stowaway-agent-{target}.");
        let found = rel.as_array().and_then(|list| {
            list.iter().find_map(|r| {
                let version = r["tag_name"].as_str().unwrap_or("").to_string();
                r["assets"].as_array()?.iter().find_map(|a| {
                    let name = a["name"].as_str()?;
                    (name.starts_with(&want) && (name.ends_with(".zip") || name.ends_with(".tar.gz")))
                        .then(|| to_asset(a, format!("agent/{target}"), "agent", &version))
                        .flatten()
                })
            })
        });
        if let Some(a) = found {
            return Ok(a);
        }
    }
    let want = agent_asset(target).ok_or("Unknown target system.")?;
    let rel = get_json(&format!(
        "https://api.github.com/repos/{AGENT_REPO}/releases/tags/{AGENT_VERSION}"
    ))?;
    rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == want))
        .and_then(|a| to_asset(a, format!("agent/{target}"), "agent", AGENT_VERSION))
        .ok_or_else(|| format!("Agent package {want} not found."))
}

/// The Stowaway program for a target other than this builder's own (built by CI, attached to releases).
pub fn app(target: &str) -> Option<Asset> {
    let rel = get_json(&format!("https://api.github.com/repos/{APP_REPO}/releases?per_page=10")).ok()?;
    let want = format!("stowaway-app-{target}");
    rel.as_array()?.iter().find_map(|r| {
        let version = r["tag_name"].as_str().unwrap_or("").to_string();
        r["assets"].as_array()?.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            if name.starts_with(&want) {
                to_asset(a, String::new(), "app", &version)
            } else {
                None
            }
        })
    })
}

/// The system this builder runs on. Its own copy of the Stowaway program is for this target.
pub fn own_target() -> &'static str {
    if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-arm64"
    } else if cfg!(windows) {
        "windows-x64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "macos-arm64"
    } else if cfg!(target_os = "macos") {
        "macos-x64"
    } else if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-x64"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_target_has_cpu_and_agent() {
        for t in TARGETS {
            assert!(!llama_patterns(t, "cpu").is_empty(), "{t}");
            assert_eq!(llama_patterns(t, "cpu").len(), 1);
            assert!(agent_asset(t).is_some(), "{t}");
        }
        assert_eq!(llama_patterns("windows-x64", "auto").len(), 2);
        assert_eq!(llama_patterns("macos-arm64", "auto").len(), 1);
    }
}
