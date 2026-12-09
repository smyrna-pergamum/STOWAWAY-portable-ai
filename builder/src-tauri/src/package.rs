//! The "Prepare USB" job: format (optional), fetch, write, verify, then write `package.json` last.

use crate::drives::{self, Drive};
use crate::fetch;
use crate::releases::{self, Asset};
use crate::templates;
use crate::util::{err, gb, Res};
use crate::webui;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    /// "hf" or "local"
    pub source: String,
    pub repo: Option<String>,
    pub revision: Option<String>,
    /// File name inside the repo, or the local path.
    pub file: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub name: String,
    pub license: Option<String>,
    pub tools: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub drive: Drive,
    pub format: bool,
    pub label: String,
    pub target: String,
    /// "cpu" | "auto"
    pub accel: String,
    /// "agent" | "chat"
    pub mode: String,
    /// "app" | "terminal"
    pub start_screen: String,
    /// "usb" | "temp"
    pub session_logs: String,
    pub perm_edit: String,
    pub perm_shell: String,
    pub perm_web: String,
    pub ctx: u32,
    pub ngl: String,
    pub port: u16,
    pub only_usb_model: bool,
    /// "tested" | "latest"
    pub llama_build: String,
    pub hf_token: Option<String>,
    /// The models to put on the USB; the first one starts by default.
    pub models: Vec<ModelChoice>,
    /// Chat mode only: "standard" (llama.cpp's own chat page) | "openwebui" (Open WebUI).
    #[serde(default = "standard_ui")]
    pub chat_ui: String,
}

fn standard_ui() -> String {
    "standard".into()
}

impl Job {
    pub fn open_webui(&self) -> bool {
        self.mode == "chat" && self.chat_ui == "openwebui"
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub step: String,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub detail: String,
}

pub type Emit<'a> = &'a dyn Fn(Step);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub root: String,
    pub app: bool,
    pub seconds: u64,
    pub written: u64,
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

pub(crate) fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Stowaway").join("cache")
}

pub(crate) fn write_text(path: &Path, text: &str, crlf: bool) -> Res<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(err("Could not create a folder on the USB drive"))?;
    }
    let body = if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.replace("\r\n", "\n")
    };
    fs::write(path, body).map_err(err("Could not write to the USB drive"))
}

/// Finds this builder's own copy of the Stowaway program for its own system.
pub(crate) fn bundled_app(resource_dir: Option<PathBuf>) -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let mut c = vec![];
    if let Some(r) = resource_dir {
        c.push(r.join("resources").join("Stowaway.exe"));
        c.push(r.join("Stowaway.exe"));
    }
    c.push(exe_dir.join("Stowaway.exe"));
    c.push(exe_dir.join("stowaway.exe"));
    c.into_iter().find(|p| p.is_file())
}

pub(crate) fn model_file_name(m: &ModelChoice) -> String {
    let raw = Path::new(&m.file.replace('\\', "/"))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model.gguf".into());
    raw.chars()
        .map(|c| if r#"<>:"|?*"#.contains(c) { '_' } else { c })
        .collect()
}

pub fn run(
    job: &Job,
    resource_dir: Option<PathBuf>,
    cancel: &AtomicBool,
    emit: Emit,
) -> Res<Outcome> {
    let t0 = Instant::now();
    let mut notes = vec![];
    let agent_mode = job.mode == "agent";
    if !releases::TARGETS.contains(&job.target.as_str()) {
        return Err("Unknown target system.".into());
    }
    if job.models.is_empty() {
        return Err("Pick a model first.".into());
    }
    let mut names = std::collections::HashSet::new();
    for m in &job.models {
        if !names.insert(model_file_name(m).to_lowercase()) {
            return Err(format!(
                "Two of the models have the same file name ({}). Remove one of them.",
                model_file_name(m)
            ));
        }
    }

    // 1. The drive must still be the one the user picked.
    step(emit, "check", "Checking the USB drive", 0, 1, "");
    let now = drives::list()?;
    let drive = now
        .iter()
        .find(|d| d.letter == job.drive.letter && d.serial == job.drive.serial && d.disk_size == job.drive.disk_size)
        .ok_or("The USB drive is no longer connected, or a different drive now has this letter. Nothing was written.")?
        .clone();
    drives::ensure_idle(&drive.letter)?;

    // 2. Resolve downloads first, so a missing package stops us before anything is erased.
    step(
        emit,
        "resolve",
        "Finding llama.cpp and agent packages",
        0,
        1,
        "",
    );
    let llama = releases::llama(&job.target, &job.accel, &job.llama_build)?;
    let agent = if agent_mode {
        Some(releases::agent(&job.target)?)
    } else {
        None
    };
    let own_target = job.target == releases::own_target();
    let bundled = if own_target {
        bundled_app(resource_dir)
    } else {
        None
    };
    let app_asset = if bundled.is_none() {
        releases::app(&job.target)
    } else {
        None
    };
    let webui_parts = if job.open_webui() {
        Some(webui::resolve(&job.target)?)
    } else {
        None
    };
    if bundled.is_none() && app_asset.is_none() {
        notes.push(format!(
            "The Stowaway program for {} is not published yet; the USB starts with the script in the Stowaway folder.",
            job.target
        ));
    }

    // 3. Space check (format frees everything on the drive).
    let need: u64 = job.models.iter().map(|m| m.size).sum::<u64>()
        + llama.iter().map(|a| a.size * 3).sum::<u64>()
        + if job.open_webui() { webui::ESTIMATE } else { 0 }
        + agent.as_ref().map(|a| a.size * 2).unwrap_or(0)
        + 60_000_000;
    let room = if job.format { drive.size } else { drive.free };
    if need > room {
        return Err(format!(
            "Not enough space: about {} is needed, {} is available.",
            gb(need),
            gb(room)
        ));
    }

    // 4. Format.
    if job.format {
        step(
            emit,
            "format",
            "Formatting as exFAT (Windows asks for permission)",
            0,
            1,
            &drive.letter,
        );
        drives::format_exfat(&drive, &job.label)?;
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let usb = PathBuf::from(format!("{}:\\", drive.letter));
    let root = usb.join("Stowaway");
    fs::create_dir_all(root.join("config")).map_err(err("Could not write to the USB drive"))?;
    // Mark the package incomplete until the very end.
    let _ = fs::remove_file(root.join("config").join("package.json"));
    let mut written = 0u64;

    // 5. Runtime and agent packages: cache → USB.
    let cache = cache_dir();
    let mut packs: Vec<&Asset> = llama.iter().collect();
    if let Some(a) = &agent {
        packs.push(a);
    }
    for a in &packs {
        let label = if a.kind == "agent" {
            "Downloading Agent mode package".to_string()
        } else {
            format!(
                "Downloading llama.cpp {} ({})",
                a.version,
                a.dest.rsplit('/').next().unwrap_or("")
            )
        };
        let file = cache.join(&a.version).join(&a.name);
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
        fetch::extract(&file, &root.join(a.dest.replace('/', "\\")), cancel)?;
        written += a.size;
    }

    // 6. The Stowaway program at the top of the drive.
    let mut have_app = false;
    if let Some(src) = &bundled {
        step(emit, "app", "Writing the Stowaway program", 0, 1, "");
        fs::copy(src, usb.join("Stowaway.exe")).map_err(err("Could not write Stowaway.exe"))?;
        have_app = true;
    } else if let Some(a) = &app_asset {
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
        if a.name.ends_with(".tar.gz") || a.name.ends_with(".zip") {
            let out = usb.join("Stowaway-app.new");
            fetch::extract(&file, &out, cancel)?;
            for e in fs::read_dir(&out)
                .map_err(err("Could not read a folder"))?
                .flatten()
            {
                let to = usb.join(e.file_name());
                let _ = fs::remove_dir_all(&to);
                let _ = fs::remove_file(&to);
                fs::rename(e.path(), to).map_err(err("Could not place the Stowaway program"))?;
            }
            let _ = fs::remove_dir_all(&out);
        } else {
            let ext = if a.name.ends_with(".AppImage") {
                "AppImage"
            } else {
                "exe"
            };
            fs::copy(&file, usb.join(format!("Stowaway.{ext}")))
                .map_err(err("Could not place the Stowaway program"))?;
        }
        have_app = true;
    }

    // 7. Open WebUI (chat mode, when chosen): Python and its packages for the target system.
    let webui_info = match &webui_parts {
        Some(parts) => Some(webui::install(
            parts,
            &job.target,
            &root,
            &cache,
            cancel,
            emit,
        )?),
        None => None,
    };

    // 8. The models.
    let mut model_files = vec![];
    for m in &job.models {
        let fname = model_file_name(m);
        let model_path = root.join("models").join(&fname);
        let sha = if m.source == "hf" {
            let repo = m.repo.as_deref().ok_or("Missing model repository.")?;
            let rev = m.revision.as_deref().unwrap_or("main");
            let url = format!("https://huggingface.co/{repo}/resolve/{rev}/{}", m.file);
            fetch::download(
                &url,
                &model_path,
                m.size,
                m.sha256.as_deref(),
                job.hf_token.as_deref(),
                cancel,
                &|d, t| step(emit, "model", &format!("Downloading {fname}"), d, t, ""),
            )?
        } else {
            let sha = fetch::copy(Path::new(&m.file), &model_path, cancel, &|d, t| {
                step(
                    emit,
                    "model",
                    &format!("Copying {fname} to the USB"),
                    d,
                    t,
                    "",
                )
            })?;
            fetch::verify(&model_path, &sha, cancel, &|d, t| {
                step(
                    emit,
                    "verify",
                    &format!("Reading {fname} back from the USB"),
                    d,
                    t,
                    "",
                )
            })?;
            sha
        };
        written += m.size;
        model_files.push((fname, sha));
    }

    // 9. Scripts, notes, licenses.
    step(emit, "files", "Writing start files and settings", 0, 1, "");
    let llama_tag = llama.first().map(|a| a.version.clone()).unwrap_or_default();
    let backends: Vec<String> = llama
        .iter()
        .map(|a| a.dest.rsplit('/').next().unwrap_or("cpu").to_string())
        .collect();
    write_support(job, &usb, &root, &model_files[0].0, have_app)?;

    // 10. Integrity record, then package.json as the very last file.
    step(emit, "verify", "Checking every file on the USB", 0, 1, "");
    let manifest = Manifest {
        llama_tag,
        backends,
        agent: agent.as_ref().map(|a| a.version.clone()),
        models: model_files,
        webui: webui_info,
        created: None,
    };
    write_manifest(&root, job, &manifest, cancel)?;
    // Show the Stowaway icon and label in Explorer now, not only after the stick is plugged in again.
    drives::refresh_icon(&drive.letter);
    step(emit, "done", "Ready", 1, 1, "");
    Ok(Outcome {
        root: usb.display().to_string(),
        app: have_app,
        seconds: t0.elapsed().as_secs(),
        written,
        notes,
    })
}

/// Start scripts, README, autorun, icon, licenses and the data folders. Safe to run again.
pub(crate) fn write_support(
    job: &Job,
    usb: &Path,
    root: &Path,
    fname: &str,
    have_app: bool,
) -> Res<()> {
    let agent_mode = job.mode == "agent";
    write_text(
        &root.join("start-windows.bat"),
        &templates::start_bat(fname, job),
        true,
    )?;
    write_text(
        &root.join("start-linux.sh"),
        &templates::start_sh(fname, job, false),
        false,
    )?;
    write_text(
        &root.join("start-macos.command"),
        &templates::start_sh(fname, job, true),
        false,
    )?;
    // Without the program, a double-click start file still sits at the top of the drive.
    if !have_app {
        match job.target.split('-').next().unwrap_or("") {
            "windows" => write_text(
                &usb.join("Start Stowaway.bat"),
                "@echo off\r\ncall \"%~dp0Stowaway\\start-windows.bat\" %*\r\n",
                true,
            )?,
            "macos" => write_text(
                &usb.join("Start Stowaway.command"),
                "#!/bin/sh\nexec sh \"$(dirname \"$0\")/Stowaway/start-macos.command\" \"$@\"\n",
                false,
            )?,
            _ => write_text(
                &usb.join("Start Stowaway.sh"),
                "#!/bin/sh\nexec sh \"$(dirname \"$0\")/Stowaway/start-linux.sh\" \"$@\"\n",
                false,
            )?,
        }
    }
    write_text(
        &usb.join("README.txt"),
        &templates::readme(job, have_app),
        true,
    )?;
    write_text(
        &usb.join("autorun.inf"),
        &templates::autorun(&job.label),
        true,
    )?;
    if have_app && job.target.starts_with("windows") {
        let ico = root.join("stowaway.ico");
        let _ = fs::write(&ico, templates::ICON_ICO);
    }
    write_text(
        &root.join("licenses").join("llama.cpp-LICENSE.txt"),
        templates::LLAMA_LICENSE,
        true,
    )?;
    write_text(
        &root.join("licenses").join("NOTICE.txt"),
        &templates::notice(job),
        true,
    )?;
    if agent_mode {
        write_text(
            &root.join("licenses").join("opencode-LICENSE.txt"),
            templates::OPENCODE_LICENSE,
            true,
        )?;
    }
    for d in ["data", "logs"] {
        fs::create_dir_all(root.join(d))
            .map_err(err("Could not create a folder on the USB drive"))?;
    }
    // Hide the drive helpers in Explorer (best effort).
    #[cfg(windows)]
    {
        let _ = crate::util::powershell(&format!(
            "foreach($f in @('{0}autorun.inf','{0}Stowaway\\stowaway.ico')){{ if(Test-Path -LiteralPath $f){{ (Get-Item -LiteralPath $f -Force).Attributes = 'Hidden' }} }}",
            usb.display()
        ));
    }
    Ok(())
}

/// What `package.json` records besides the job's own settings.
pub(crate) struct Manifest {
    pub llama_tag: String,
    pub backends: Vec<String>,
    pub agent: Option<String>,
    /// (file name in Stowaway/models, SHA-256) for each of the job's models, in the same order.
    pub models: Vec<(String, String)>,
    pub webui: Option<webui::Installed>,
    /// Kept from the first preparation when the USB is repaired or updated.
    pub created: Option<String>,
}

/// Hashes the runtime and agent files and writes `package.json` (always the last file written).
pub(crate) fn write_manifest(root: &Path, job: &Job, m: &Manifest, cancel: &AtomicBool) -> Res<()> {
    let mut files = vec![];
    for sub in ["runtime", "agent"] {
        let dir = root.join(sub);
        if dir.is_dir() {
            fetch::hash_tree(&root, &dir, cancel, &mut files)?;
        }
    }
    let mut file_map = serde_json::Map::new();
    for (p, h) in files {
        file_map.insert(p, json!(format!("sha256:{h}")));
    }
    for (fname, sha) in &m.models {
        file_map.insert(format!("models/{fname}"), json!(format!("sha256:{sha}")));
    }
    let models: Vec<serde_json::Value> = job
        .models
        .iter()
        .zip(&m.models)
        .enumerate()
        .map(|(i, (c, (fname, sha)))| {
            json!({
                "file": format!("models/{fname}"),
                "name": c.name,
                "source": c.source,
                "repo": c.repo,
                "revision": c.revision,
                "path": if c.source == "hf" { Some(c.file.clone()) } else { None },
                "sha256": sha,
                "size": c.size,
                "license": c.license,
                "tools": c.tools,
                "default": i == 0
            })
        })
        .collect();
    let mut pkg = json!({
        "schema": 1,
        "created": m.created.clone().unwrap_or_else(now_iso),
        "builder": env!("CARGO_PKG_VERSION"),
        "llamacpp": m.llama_tag,
        "backends": m.backends,
        "agent": m.agent,
        "target": job.target,
        "acceleration": job.accel,
        "mode": job.mode,
        "startScreen": job.start_screen,
        "sessionLogs": job.session_logs,
        "server": { "host": "127.0.0.1", "port": job.port, "ctx": job.ctx, "ngl": job.ngl },
        "permissions": { "edit": job.perm_edit, "shell": job.perm_shell, "web": job.perm_web },
        "onlyUsbModel": job.only_usb_model,
        "models": models,
        "chatUi": if job.mode == "chat" { job.chat_ui.as_str() } else { "standard" },
        "webui": m.webui,
        "files": file_map,
    });
    if m.created.is_some() {
        pkg["updated"] = json!(now_iso());
    }
    let text = serde_json::to_string_pretty(&pkg).map_err(err("Could not write package.json"))?;
    write_text(&root.join("config").join("package.json"), &text, false)
}

fn now_iso() -> String {
    // Seconds since epoch → UTC "YYYY-MM-DDTHH:MM:SSZ" without extra crates.
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_shape() {
        let s = super::now_iso();
        assert_eq!(s.len(), 20);
        assert!(s.starts_with("20"));
    }
}
