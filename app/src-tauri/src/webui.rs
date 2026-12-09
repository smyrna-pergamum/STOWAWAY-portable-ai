//! Open WebUI, the advanced chat interface (Chat mode, when the USB was prepared with it).
//!
//! Runs from `Stowaway/webui/<target>/` with the Python on the USB (`python/`) and its packages
//! (`site/`), talks to llama.cpp with the session key, and keeps its data in the Stowaway data
//! folder (on the USB, or the temporary session folder). Nothing is fetched from the internet.

use crate::procs::{free_port, random_hex, Procs};
use crate::runtime::Model;
use crate::usb::Package;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub struct WebUi {
    pub port: u16,
}

fn python(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("python.exe")
    } else {
        dir.join("bin").join("python3")
    }
}

/// On Linux/macOS an exFAT USB may forbid running programs (and loading their libraries):
/// then the whole Open WebUI folder is copied to ~/.cache/stowaway once.
fn runnable(base: &Path, version: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        let ok = Command::new(python(&base.join("python")))
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return Ok(base.to_path_buf());
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or("No home folder.")?;
        let dest = home
            .join(".cache")
            .join("stowaway")
            .join(format!("webui-{version}"));
        if !dest.join(".complete").is_file() {
            let _ = std::fs::remove_dir_all(&dest);
            copy_tree(base, &dest)?;
            std::fs::write(dest.join(".complete"), b"").map_err(|e| e.to_string())?;
        }
        Ok(dest)
    }
    #[cfg(not(unix))]
    {
        let _ = version;
        Ok(base.to_path_buf())
    }
}

#[cfg(unix)]
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let p = e.path();
        let out = to.join(e.file_name());
        if p.is_dir() {
            copy_tree(&p, &out)?;
        } else {
            std::fs::copy(&p, &out).map_err(|e| e.to_string())?;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755));
        }
    }
    Ok(())
}

fn healthy(port: u16) -> bool {
    ureq::get(&format!("http://127.0.0.1:{port}/health"))
        .timeout(Duration::from_secs(3))
        .call()
        .map(|r| r.status() == 200)
        .unwrap_or(false)
}

/// Starts Open WebUI and waits until it answers. `progress(label)` reports the wait.
pub fn start(
    root: &Path,
    pkg: &Package,
    model: &Model,
    data: &Path,
    procs: &Procs,
    logs: &Path,
    progress: &dyn Fn(&str),
) -> Result<WebUi, String> {
    let target = crate::usb::this_target();
    let base = root.join("Stowaway").join("webui").join(&target);
    if !python(&base.join("python")).is_file() || !base.join("site").join("open_webui").is_dir() {
        return Err(
            "Open WebUI is missing on this USB. Repair the USB with Stowaway Builder.".into(),
        );
    }
    progress("Getting Open WebUI ready…");
    let version = pkg
        .webui
        .as_ref()
        .and_then(|v| v["version"].as_str())
        .unwrap_or("0")
        .to_string();
    let base = runnable(&base, &version)?;
    let py_dir = base.join("python");
    let home = data.join("webui");
    let cache = home.join("cache");
    std::fs::create_dir_all(&cache)
        .map_err(|e| format!("Could not create the Open WebUI folder: {e}"))?;
    // One secret per stick (or per temporary session): it signs Open WebUI's own sessions.
    let key_file = home.join("secret.key");
    let secret = std::fs::read_to_string(&key_file)
        .ok()
        .filter(|s| s.trim().len() >= 32)
        .unwrap_or_else(|| {
            let k = random_hex(32);
            let _ = std::fs::write(&key_file, &k);
            k
        });
    let port = free_port(pkg.server.port.saturating_add(8));
    let origin = format!("http://127.0.0.1:{port}");
    let log = std::fs::File::create(logs.join("webui.log")).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(python(&py_dir));
    cmd.args([
        "-m",
        "uvicorn",
        "open_webui.main:app",
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
    ])
    .args([
        "--forwarded-allow-ips",
        "127.0.0.1",
        "--log-level",
        "warning",
    ])
    .current_dir(&home)
    .stdout(log.try_clone().map_err(|e| e.to_string())?)
    .stderr(log)
    .env("PYTHONPATH", base.join("site"))
    .env("PYTHONNOUSERSITE", "1")
    .env("PYTHONUTF8", "1")
    .env("PYTHONIOENCODING", "utf-8")
    .env("DATA_DIR", home.join("data"))
    .env("WEBUI_SECRET_KEY", secret.trim())
    // One person, on this computer: no sign-in.
    .env("WEBUI_AUTH", "False")
    // The model's address and key change every session, so settings come from here each time.
    .env("ENABLE_PERSISTENT_CONFIG", "False")
    .env("ENABLE_OLLAMA_API", "False")
    .env("ENABLE_OPENAI_API", "True")
    .env(
        "OPENAI_API_BASE_URL",
        format!("http://127.0.0.1:{}/v1", model.port),
    )
    .env("OPENAI_API_KEY", &model.key)
    .env("DEFAULT_MODELS", &model.id)
    .env("CORS_ALLOW_ORIGIN", &origin)
    // Offline: no model downloads, update checks or usage reports.
    .env("OFFLINE_MODE", "True")
    .env("HF_HUB_OFFLINE", "1")
    .env("TRANSFORMERS_OFFLINE", "1")
    .env("RAG_EMBEDDING_MODEL_AUTO_UPDATE", "False")
    .env("RAG_RERANKING_MODEL_AUTO_UPDATE", "False")
    .env("ENABLE_VERSION_UPDATE_CHECK", "False")
    .env("ANONYMIZED_TELEMETRY", "False")
    .env("DO_NOT_TRACK", "true")
    .env("SCARF_NO_ANALYTICS", "true")
    .env("HF_HOME", cache.join("huggingface"))
    .env("XDG_CACHE_HOME", &cache)
    .env("USER_AGENT", "Stowaway");
    procs.spawn("webui", cmd)?;
    let t0 = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(800));
        if let Some(code) = procs.exited("webui") {
            return Err(format!(
                "Open WebUI stopped (code {code}). See Stowaway/logs/webui.log."
            ));
        }
        if healthy(port) {
            return Ok(WebUi { port });
        }
        let s = t0.elapsed().as_secs();
        progress(&format!(
            "Starting Open WebUI from the USB… {}:{:02}",
            s / 60,
            s % 60
        ));
        if t0.elapsed() > Duration::from_secs(15 * 60) {
            procs.kill("webui");
            return Err("Open WebUI did not start within 15 minutes.".into());
        }
    }
}
