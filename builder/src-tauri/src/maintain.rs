//! An existing Stowaway USB: recognize it, check every file, repair what is damaged and update
//! llama.cpp, the agent and the Stowaway program. Never formats; the model, sessions and
//! settings (Stowaway/data, Stowaway/models) stay as they are.

use crate::drives::{self, Drive};
use crate::fetch;
use crate::package::{self, Emit, Job, Manifest, ModelChoice, Step};
use crate::releases::{self, Asset};
use crate::util::{err, Res};
use crate::webui;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub name: String,
    pub file: String,
    pub size: u64,
    pub source: String,
}

/// What is on the drive, and what could be newer.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Existing {
    /// A Stowaway folder is on the drive.
    pub found: bool,
    /// package.json is there: the last preparation finished.
    pub complete: bool,
    pub target: String,
    pub mode: String,
    pub accel: String,
    pub llamacpp: String,
    pub agent: Option<String>,
    pub app: bool,
    pub created: String,
    pub updated: Option<String>,
    pub builder: String,
    pub models: Vec<ModelEntry>,
    pub file_count: usize,
    /// Newest llama.cpp build (None when offline).
    pub latest_llama: Option<String>,
    pub latest_agent: Option<String>,
    /// This builder carries a different Stowaway program than the one on the drive.
    pub app_differs: bool,
}

pub fn package_json(letter: &str) -> PathBuf {
    PathBuf::from(format!("{letter}:\\"))
        .join("Stowaway")
        .join("config")
        .join("package.json")
}

fn read_pkg(letter: &str) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(package_json(letter)).ok()?).ok()
}

fn app_file(usb: &Path) -> Option<PathBuf> {
    ["Stowaway.exe", "Stowaway.AppImage", "Stowaway.app"]
        .iter()
        .map(|n| usb.join(n))
        .find(|p| p.exists())
}

/// Reads the drive. `online` also asks GitHub what is newest.
pub fn inspect(letter: &str, resource_dir: Option<PathBuf>, online: bool) -> Existing {
    let usb = PathBuf::from(format!("{letter}:\\"));
    let mut e = Existing {
        found: usb.join("Stowaway").is_dir(),
        ..Default::default()
    };
    let Some(p) = read_pkg(letter) else { return e };
    let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
    e.complete = true;
    e.target = s("target");
    e.mode = s("mode");
    e.accel = s("acceleration");
    e.llamacpp = s("llamacpp");
    e.agent = p["agent"].as_str().map(String::from);
    e.created = s("created");
    e.updated = p["updated"].as_str().map(String::from);
    e.builder = s("builder");
    e.file_count = p["files"].as_object().map(|f| f.len()).unwrap_or(0);
    e.models = p["models"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|m| ModelEntry {
                    name: m["name"].as_str().unwrap_or("").into(),
                    file: m["file"].as_str().unwrap_or("").into(),
                    size: m["size"].as_u64().unwrap_or(0),
                    source: m["source"].as_str().unwrap_or("").into(),
                })
                .collect()
        })
        .unwrap_or_default();
    let on_usb = app_file(&usb);
    e.app = on_usb.is_some();
    if e.target == releases::own_target() {
        if let (Some(mine), Some(theirs)) = (package::bundled_app(resource_dir), on_usb.as_ref()) {
            e.app_differs = !same_file(&mine, theirs);
        } else {
            e.app_differs = !e.app && package::bundled_app(None).is_some();
        }
    }
    if online && !e.target.is_empty() {
        e.latest_llama = releases::llama(&e.target, &e.accel, "latest")
            .ok()
            .and_then(|a| a.first().map(|x| x.version.clone()));
        if e.mode == "agent" {
            e.latest_agent = releases::agent(&e.target).ok().map(|a| a.version);
        }
    }
    e
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let never = AtomicBool::new(false);
    let h = |p: &Path| fetch::sha256_file(p, &never, &|_, _| {}).ok();
    h(a).is_some() && h(a) == h(b)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintainJob {
    pub drive: Drive,
    /// Read the whole model back (slow on big models); otherwise only its size is checked.
    pub check_model: bool,
    pub update_llama: bool,
    pub update_agent: bool,
    pub update_app: bool,
    /// "latest" | "tested", for update_llama.
    pub llama_build: String,
    pub hf_token: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintainOutcome {
    pub root: String,
    pub seconds: u64,
    pub checked: usize,
    /// Files that were missing or damaged.
    pub damaged: Vec<String>,
    /// What was put back or replaced, in words.
    pub done: Vec<String>,
    pub notes: Vec<String>,
}

fn step(emit: Emit, id: &str, label: &str, done: u64, total: u64, detail: &str) {
    emit(Step {
        step: id.into(),
        label: label.into(),
        done,
        total,
        detail: detail.into(),
    });
}

/// Rebuilds the preparation settings from package.json, so start files are written the same way.
fn job_from_pkg(p: &Value, drive: &Drive, llama_build: &str) -> Job {
    let s = |v: &Value, d: &str| v.as_str().unwrap_or(d).to_string();
    let models = p["models"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|m| {
                    let file = s(&m["file"], "");
                    ModelChoice {
                        source: s(&m["source"], "local"),
                        repo: m["repo"].as_str().map(String::from),
                        revision: m["revision"].as_str().map(String::from),
                        // The file's path inside its Hugging Face repo (recorded since v0.2), else its name.
                        file: m["path"].as_str().map(String::from).unwrap_or(file),
                        size: m["size"].as_u64().unwrap_or(0),
                        sha256: m["sha256"].as_str().map(String::from),
                        name: s(&m["name"], "Model"),
                        license: m["license"].as_str().map(String::from),
                        tools: m["tools"].as_bool().unwrap_or(true),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Job {
        drive: drive.clone(),
        format: false,
        label: if drive.label.is_empty() {
            "STOWAWAY".into()
        } else {
            drive.label.clone()
        },
        target: s(&p["target"], "windows-x64"),
        accel: s(&p["acceleration"], "auto"),
        mode: s(&p["mode"], "agent"),
        start_screen: s(&p["startScreen"], "app"),
        session_logs: s(&p["sessionLogs"], "usb"),
        perm_edit: s(&p["permissions"]["edit"], "ask"),
        perm_shell: s(&p["permissions"]["shell"], "ask"),
        perm_web: s(&p["permissions"]["web"], "ask"),
        ctx: p["server"]["ctx"].as_u64().unwrap_or(16384) as u32,
        ngl: match &p["server"]["ngl"] {
            Value::Number(n) => n.to_string(),
            v => s(v, "Auto"),
        },
        port: p["server"]["port"].as_u64().unwrap_or(18080) as u16,
        only_usb_model: p["onlyUsbModel"].as_bool().unwrap_or(false),
        llama_build: llama_build.to_string(),
        hf_token: None,
        models,
        chat_ui: s(&p["chatUi"], "standard"),
    }
}

/// Unpacks into `<dest>.new`, then swaps it in, so a failed download or a pulled USB leaves the
/// working copy as it was.
fn install(a: &Asset, root: &Path, cache: &Path, cancel: &AtomicBool, emit: Emit) -> Res<()> {
    let file = cache.join(&a.version).join(&a.name);
    let label = if a.kind == "agent" {
        "Downloading the agent".to_string()
    } else {
        format!(
            "Downloading llama.cpp {} ({})",
            a.version,
            a.dest.rsplit('/').next().unwrap_or("")
        )
    };
    fetch::download(
        &a.url,
        &file,
        a.size,
        a.sha256.as_deref(),
        None,
        cancel,
        &|d, t| step(emit, "download", &label, d, t, &a.name),
    )?;
    step(
        emit,
        "unpack",
        &format!("Writing {} to the USB", a.name),
        0,
        1,
        "",
    );
    let dest = root.join(a.dest.replace('/', "\\"));
    let new = dest.with_extension("new");
    let old = dest.with_extension("old");
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    fetch::extract(&file, &new, cancel)?;
    if dest.exists() {
        fs::rename(&dest, &old).map_err(err(
            "Could not replace a folder on the USB (is Stowaway running from it?)",
        ))?;
    }
    if let Err(e) = fs::rename(&new, &dest) {
        let _ = fs::rename(&old, &dest);
        return Err(format!("Could not replace a folder on the USB: {e}"));
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

pub fn run(
    job: &MaintainJob,
    resource_dir: Option<PathBuf>,
    cancel: &AtomicBool,
    emit: Emit,
) -> Res<MaintainOutcome> {
    let t0 = Instant::now();
    let mut done = vec![];
    let mut notes = vec![];

    step(emit, "check", "Checking the USB drive", 0, 1, "");
    let drive = drives::list()?
        .into_iter()
        .find(|d| d.letter == job.drive.letter && d.serial == job.drive.serial && d.disk_size == job.drive.disk_size)
        .ok_or("The USB drive is no longer connected, or a different drive now has this letter. Nothing was changed.")?;
    drives::ensure_idle(&drive.letter)?;
    let usb = PathBuf::from(format!("{}:\\", drive.letter));
    let root = usb.join("Stowaway");
    let pkg = read_pkg(&drive.letter)
        .ok_or("No finished Stowaway package is on this drive. Prepare it instead.")?;
    let target = pkg["target"].as_str().unwrap_or("").to_string();
    if !releases::TARGETS.contains(&target.as_str()) {
        return Err("The package on this drive is for an unknown system.".into());
    }
    let agent_mode = pkg["mode"].as_str() == Some("agent");
    // (path under Stowaway/, size) of every model on the drive.
    let model_rels: Vec<(String, u64)> = pkg["models"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|m| {
                    (
                        m["file"].as_str().unwrap_or("").to_string(),
                        m["size"].as_u64().unwrap_or(0),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let model_size = |rel: &str| model_rels.iter().find(|(r, _)| r == rel).map(|(_, n)| *n);

    // 1. Check every recorded file.
    let files: Vec<(String, String)> = pkg["files"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.as_str()
                            .unwrap_or("")
                            .trim_start_matches("sha256:")
                            .to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let sizes: Vec<u64> = files
        .iter()
        .map(|(p, _)| {
            if model_size(p).is_some() && !job.check_model {
                0
            } else {
                fs::metadata(root.join(p)).map(|m| m.len()).unwrap_or(0)
            }
        })
        .collect();
    let total: u64 = sizes.iter().sum::<u64>().max(1);
    let mut read = 0u64;
    let mut damaged = vec![];
    for ((rel, want), size) in files.iter().zip(&sizes) {
        let path = root.join(rel.replace('/', "\\"));
        let ok = if !path.is_file() {
            false
        } else if let (Some(want_size), false) = (model_size(rel), job.check_model) {
            fs::metadata(&path)
                .map(|m| m.len() == want_size)
                .unwrap_or(false)
        } else {
            let base = read;
            let h = fetch::sha256_file(&path, cancel, &|d, _| {
                step(
                    emit,
                    "verify",
                    "Checking the files on the USB",
                    base + d,
                    total,
                    rel,
                )
            })?;
            read += size;
            h == *want
        };
        if !ok {
            damaged.push(rel.clone());
        }
    }
    step(
        emit,
        "verify",
        "Checking the files on the USB",
        total,
        total,
        "",
    );
    let bad = |prefix: &str| damaged.iter().any(|d| d.starts_with(prefix));

    // 2. Decide what to (re)install.
    let cache = package::cache_dir();
    let current_llama = pkg["llamacpp"].as_str().unwrap_or("").to_string();
    let accel = pkg["acceleration"].as_str().unwrap_or("auto").to_string();
    let runtime_bad = bad("runtime/") || !root.join("runtime").join(&target).is_dir();
    let mut llama_tag = current_llama.clone();
    let mut backends: Vec<String> = pkg["backends"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let llama = if job.update_llama {
        step(emit, "resolve", "Looking for a newer llama.cpp", 0, 1, "");
        let assets = releases::llama(&target, &accel, &job.llama_build)?;
        let newest = assets
            .first()
            .map(|a| a.version.clone())
            .unwrap_or_default();
        if newest == current_llama && !runtime_bad {
            notes.push(format!(
                "llama.cpp {current_llama} is already the newest build."
            ));
            None
        } else {
            Some(assets)
        }
    } else if runtime_bad {
        step(emit, "resolve", "Finding llama.cpp to repair it", 0, 1, "");
        Some(releases::llama(&target, &accel, &current_llama)?)
    } else {
        None
    };
    let current_agent = pkg["agent"].as_str().map(String::from);
    let agent_bad = agent_mode && (bad("agent/") || !root.join("agent").join(&target).is_dir());
    let agent = if agent_mode && (job.update_agent || agent_bad) {
        step(emit, "resolve", "Finding the agent package", 0, 1, "");
        let a = releases::agent(&target)?;
        if !agent_bad && Some(&a.version) == current_agent.as_ref() && a.version != "local-build" {
            notes.push(format!("The agent ({}) is already the newest.", a.version));
            None
        } else {
            Some(a)
        }
    } else {
        None
    };

    // 3. Install.
    if let Some(assets) = &llama {
        for a in assets {
            install(a, &root, &cache, cancel, emit)?;
        }
        let tag = assets
            .first()
            .map(|a| a.version.clone())
            .unwrap_or_default();
        backends = assets
            .iter()
            .map(|a| a.dest.rsplit('/').next().unwrap_or("cpu").to_string())
            .collect();
        done.push(if tag == current_llama {
            format!("Repaired llama.cpp {tag}")
        } else {
            format!("Updated llama.cpp {current_llama} → {tag}")
        });
        llama_tag = tag;
    }
    let mut agent_version = current_agent.clone();
    if let Some(a) = &agent {
        install(a, &root, &cache, cancel, emit)?;
        done.push(if agent_bad && !job.update_agent {
            "Repaired the agent".to_string()
        } else {
            format!("Updated the agent to {}", a.version)
        });
        agent_version = Some(a.version.clone());
    }

    // 4. The Stowaway program.
    let mut have_app = app_file(&usb).is_some();
    if job.update_app || !have_app {
        if target == releases::own_target() {
            if let Some(src) = package::bundled_app(resource_dir) {
                let dest = usb.join("Stowaway.exe");
                if !dest.exists() || !same_file(&src, &dest) {
                    step(emit, "app", "Writing the Stowaway program", 0, 1, "");
                    let tmp = usb.join("Stowaway.exe.new");
                    fs::copy(&src, &tmp).map_err(err("Could not write Stowaway.exe"))?;
                    fs::rename(&tmp, &dest)
                        .map_err(err("Could not replace Stowaway.exe (close Stowaway first)"))?;
                    done.push(if have_app {
                        "Updated the Stowaway program".into()
                    } else {
                        "Put the Stowaway program back".into()
                    });
                }
                have_app = true;
            }
        } else if let Some(a) = releases::app(&target) {
            let file = cache.join(&a.version).join(&a.name);
            fetch::download(
                &a.url,
                &file,
                a.size,
                a.sha256.as_deref(),
                None,
                cancel,
                &|d, t| {
                    step(
                        emit,
                        "download",
                        "Downloading the Stowaway program",
                        d,
                        t,
                        &a.name,
                    )
                },
            )?;
            let ext = if a.name.ends_with(".AppImage") {
                "AppImage"
            } else {
                "exe"
            };
            if !a.name.ends_with(".zip") && !a.name.ends_with(".tar.gz") {
                fs::copy(&file, usb.join(format!("Stowaway.{ext}")))
                    .map_err(err("Could not place the Stowaway program"))?;
                done.push(format!("Updated the Stowaway program to {}", a.version));
                have_app = true;
            }
        }
    }

    // 5. Open WebUI (chat mode): put it back when it is missing.
    let base_job = job_from_pkg(&pkg, &drive, &llama_tag);
    let mut webui_info: Option<webui::Installed> =
        serde_json::from_value(pkg["webui"].clone()).ok();
    if base_job.open_webui() && !webui::present(&root, &target) {
        step(emit, "resolve", "Finding Open WebUI to repair it", 0, 1, "");
        let parts = webui::resolve(&target)?;
        webui_info = Some(webui::install(
            &parts, &target, &root, &cache, cancel, emit,
        )?);
        done.push("Put Open WebUI back".into());
    }

    // 6. The models.
    let mut model_files = vec![];
    for (i, (rel, _)) in model_rels.iter().enumerate() {
        let fname = Path::new(rel)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut sha = pkg["models"][i]["sha256"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if damaged.contains(rel) {
            let m = &base_job.models[i];
            if let (Some(repo), "hf") = (m.repo.as_deref(), m.source.as_str()) {
                let path = root.join("models").join(&fname);
                let _ = fs::remove_file(&path);
                let rev = m.revision.as_deref().unwrap_or("main");
                let url = format!("https://huggingface.co/{repo}/resolve/{rev}/{}", m.file);
                sha = fetch::download(
                    &url,
                    &path,
                    m.size,
                    Some(&sha),
                    job.hf_token.as_deref(),
                    cancel,
                    &|d, t| {
                        step(
                            emit,
                            "model",
                            &format!("Downloading {fname} again"),
                            d,
                            t,
                            "",
                        )
                    },
                )?;
                done.push(format!("Downloaded the model {} again", m.name));
            } else {
                notes.push(format!(
                    "The model file {fname} is missing or damaged. It came from this computer, so the builder cannot fetch it: prepare the USB again with the model, or copy the file to Stowaway\\models."
                ));
            }
        }
        model_files.push((fname, sha));
    }

    // 7. Start files (always: they are small and may have been edited or deleted), then the record.
    step(emit, "files", "Writing start files and settings", 0, 1, "");
    let first = model_files.first().map(|m| m.0.clone()).unwrap_or_default();
    package::write_support(&base_job, &usb, &root, &first, have_app)?;
    if damaged
        .iter()
        .any(|d| !d.starts_with("runtime/") && !d.starts_with("agent/") && model_size(d).is_none())
    {
        done.push("Put back missing files".into());
    }
    let manifest = Manifest {
        llama_tag,
        backends,
        agent: agent_version,
        models: model_files,
        webui: webui_info,
        created: Some(pkg["created"].as_str().unwrap_or("").to_string()).filter(|c| !c.is_empty()),
    };
    step(emit, "verify", "Recording the new file list", 0, 1, "");
    package::write_manifest(&root, &base_job, &manifest, cancel)?;
    // Show the Stowaway icon and label in Explorer now, not only after the stick is plugged in again.
    drives::refresh_icon(&drive.letter);
    step(emit, "done", "Ready", 1, 1, "");
    Ok(MaintainOutcome {
        root: usb.display().to_string(),
        seconds: t0.elapsed().as_secs(),
        checked: files.len(),
        damaged,
        done,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn job_from_package() {
        let p = json!({
            "target": "linux-x64", "mode": "chat", "acceleration": "cpu", "startScreen": "terminal", "sessionLogs": "temp",
            "permissions": {"edit": "allow", "shell": "ask", "web": "deny"},
            "server": {"ctx": 8192, "ngl": "Auto", "port": 18081}, "onlyUsbModel": true,
            "models": [{"file": "models/a.gguf", "name": "A", "source": "hf", "repo": "x/y", "size": 5, "sha256": "ab", "tools": false}]
        });
        let d = Drive {
            letter: "E".into(),
            label: "".into(),
            fs: "exFAT".into(),
            size: 1,
            free: 1,
            disk_number: 2,
            disk_size: 1,
            disk_name: "".into(),
            serial: "s".into(),
            partitions: 1,
        };
        let j = job_from_pkg(&p, &d, "b1");
        assert_eq!(
            (
                j.target.as_str(),
                j.mode.as_str(),
                j.ctx,
                j.port,
                j.label.as_str()
            ),
            ("linux-x64", "chat", 8192, 18081, "STOWAWAY")
        );
        assert_eq!(
            (j.perm_edit.as_str(), j.perm_web.as_str(), j.only_usb_model),
            ("allow", "deny", true)
        );
        assert_eq!(
            (
                j.models[0].repo.as_deref(),
                j.models[0].tools,
                j.models[0].size
            ),
            (Some("x/y"), false, 5)
        );
        assert_eq!((j.models.len(), j.chat_ui.as_str()), (1, "standard"));
    }
}
