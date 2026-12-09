//! Finds the Stowaway package on the USB and reads its settings.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub port: u16,
    pub ctx: u32,
    #[serde(default)]
    pub ngl: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Perms {
    pub edit: String,
    pub shell: String,
    pub web: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub file: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub default: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub target: String,
    pub mode: String,
    #[serde(default)]
    pub start_screen: String,
    pub session_logs: String,
    pub server: Server,
    pub permissions: Perms,
    #[serde(default)]
    pub only_usb_model: bool,
    #[serde(default)]
    pub backends: Vec<String>,
    #[serde(default)]
    pub llamacpp: String,
    /// "cpu" | "auto" | "cuda" (as chosen in the builder).
    #[serde(default)]
    pub acceleration: String,
    /// Chat mode: "standard" (llama.cpp's chat page) | "openwebui".
    #[serde(default)]
    pub chat_ui: String,
    /// Open WebUI install record: { version, python, files }.
    #[serde(default)]
    pub webui: Option<Value>,
    pub models: Vec<ModelEntry>,
}

/// The folder that holds `Stowaway/` (the top of the USB drive).
pub fn find_root() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![];
    if let Some(r) = std::env::var_os("STOWAWAY_ROOT") {
        candidates.push(PathBuf::from(r));
    }
    // Linux AppImage: the image's own location.
    if let Some(a) = std::env::var_os("APPIMAGE") {
        if let Some(p) = Path::new(&a).parent() {
            candidates.push(p.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe.parent().map(Path::to_path_buf);
        // Next to the exe, or up to four levels above (macOS: Stowaway.app/Contents/MacOS/).
        for _ in 0..5 {
            if let Some(dir) = p {
                candidates.push(dir.clone());
                p = dir.parent().map(Path::to_path_buf);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    candidates.into_iter().find(|c| {
        c.join("Stowaway")
            .join("config")
            .join("package.json")
            .is_file()
    })
}

/// True when the program sits next to a Stowaway folder that has no package record yet: the USB is
/// still being prepared, or preparing stopped half way.
pub fn unfinished() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .map(|d| d.join("Stowaway").is_dir() && !d.join("Stowaway").join("config").join("package.json").is_file())
        .unwrap_or(false)
}

pub fn read_package(root: &Path) -> Result<Package, String> {
    let p = root.join("Stowaway").join("config").join("package.json");
    let text = std::fs::read_to_string(&p).map_err(|_| {
        "This USB package is incomplete: Stowaway/config/package.json is missing. Prepare the USB again with Stowaway Builder.".to_string()
    })?;
    serde_json::from_str(&text)
        .map_err(|e| format!("The package settings are damaged ({e}). Prepare the USB again."))
}

/// Small settings file on the USB: theme, recent folders.
pub fn settings_path(root: &Path) -> PathBuf {
    root.join("Stowaway").join("data").join("settings.json")
}

pub fn load_settings(root: &Path) -> Value {
    std::fs::read_to_string(settings_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub fn save_settings(root: &Path, v: &Value) {
    let p = settings_path(root);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, serde_json::to_string_pretty(v).unwrap_or_default());
}

/// `windows-x64` style name of the system we run on.
pub fn this_target() -> String {
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        _ => "x64",
    };
    format!("{os}-{arch}")
}
