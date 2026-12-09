//! Open WebUI, the advanced chat interface (Chat mode, when the USB was prepared with it).
//!
//! The USB holds `Stowaway/webui/<target>/openwebui.zip` (Python in `python/`, its packages in
//! `site/`). It is some 35,000 small files, far too slow to run from a stick, so the first start on
//! a computer unpacks it to that computer's cache (Windows: %LOCALAPPDATA%\Stowaway\cache, else
//! ~/.cache/stowaway); later starts use it straight away. Only program files go there: chats and
//! settings stay in the Stowaway data folder (on the USB, or the temporary session folder).
//! Open WebUI talks to llama.cpp with the session key. Nothing is fetched from the internet.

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

const ARCHIVE: &str = "openwebui.zip";

/// Where this computer keeps unpacked program files.
fn cache_root() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let dir = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Stowaway").join("cache"));
    #[cfg(not(windows))]
    let dir = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .map(|d| d.join("stowaway"));
    dir.ok_or_else(|| "No cache folder on this computer.".into())
}

/// The unpacked Open WebUI for this archive, unpacking it first when needed. One version is kept:
/// older ones are removed.
fn unpacked(zip_path: &Path, version: &str, progress: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let size = std::fs::metadata(zip_path).map_err(|e| e.to_string())?.len();
    let name = format!("webui-{version}-{size}");
    let root = cache_root()?;
    let dest = root.join(&name);
    if dest.join(".complete").is_file() {
        return Ok(dest);
    }
    if let Ok(rd) = std::fs::read_dir(&root) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("webui-") && n != name {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).map_err(|e| format!("Could not create {}: {e}", dest.display()))?;
    let file = std::fs::File::open(zip_path).map_err(|e| format!("Could not open Open WebUI on the USB: {e}"))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::with_capacity(4 << 20, file))
        .map_err(|e| format!("Open WebUI on the USB is damaged ({e}). Repair the USB with Stowaway Builder."))?;
    let n = z.len().max(1);
    for i in 0..z.len() {
        let mut entry = z
            .by_index(i)
            .map_err(|e| format!("Open WebUI on the USB is damaged ({e}). Repair the USB with Stowaway Builder."))?;
        let Some(rel) = entry.enclosed_name() else { continue };
        let out = dest.join(rel);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out);
            continue;
        }
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut w = std::fs::File::create(&out).map_err(|e| format!("Could not unpack Open WebUI: {e}"))?;
        std::io::copy(&mut entry, &mut w).map_err(|e| format!("Could not unpack Open WebUI: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = entry.unix_mode().unwrap_or(0o644) | 0o600;
            let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode));
        }
        if i % 500 == 0 {
            progress(&format!(
                "Unpacking Open WebUI onto this computer (first start only)… {}%",
                i * 100 / n
            ));
        }
    }
    std::fs::write(dest.join(".complete"), b"").map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Makes Open WebUI's packages a real site folder of the Python next to them, so Python also runs
/// their `.pth` files (pywin32 adds its folders and DLLs that way; PYTHONPATH would skip them).
fn link_site(py_dir: &Path, site: &Path) -> Result<(), String> {
    let own = if cfg!(windows) {
        py_dir.join("Lib").join("site-packages")
    } else {
        py_dir.join("lib").join("python3.11").join("site-packages")
    };
    std::fs::create_dir_all(&own).map_err(|e| e.to_string())?;
    let line = format!("import site; site.addsitedir({:?})
", site.to_string_lossy());
    let pth = own.join("stowaway.pth");
    if std::fs::read_to_string(&pth).ok().as_deref() != Some(line.as_str()) {
        std::fs::write(&pth, line).map_err(|e| format!("Could not set up Open WebUI: {e}"))?;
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
    if !base.join(ARCHIVE).is_file() {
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
    let base = unpacked(&base.join(ARCHIVE), &version, progress)?;
    let py_dir = base.join("python");
    link_site(&py_dir, &base.join("site"))?;
    let home = data.join("webui");
    let cache = home.join("cache");
    std::fs::create_dir_all(home.join("data")).and_then(|_| std::fs::create_dir_all(&cache))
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
    // Open WebUI's own `open-webui serve`: it finds its web page files and picks the right event
    // loop on Windows (plain uvicorn does neither).
    cmd.args([
        "-c",
        &format!(
            "import sys; from open_webui import app; sys.argv = ['open-webui', 'serve', '--host', '127.0.0.1', '--port', '{port}']; app()"
        ),
    ])
    .env("FORWARDED_ALLOW_IPS", "127.0.0.1")
    .current_dir(&home)
    .stdout(log.try_clone().map_err(|e| e.to_string())?)
    .stderr(log)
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
