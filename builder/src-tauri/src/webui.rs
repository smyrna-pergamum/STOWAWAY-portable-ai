//! Open WebUI, the advanced chat interface (Chat mode, optional).
//!
//! The USB gets a Python for the target system (python-build-standalone) and Open WebUI's packages.
//! The packages are installed ahead of time on this computer with uv, for the target system
//! (`--python-platform`), so the stick works offline. Everything goes to `Stowaway/webui/<target>/`:
//! `python/` (the interpreter) and `site/` (the packages). Open WebUI is large: about 2.5 GB.

use crate::fetch;
use crate::package::{Emit, Step};
use crate::releases::{self, Asset};
use crate::util::{err, get_json, http, Res};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Open WebUI supports Python 3.11 and 3.12; 3.11 has wheels for the most packages.
pub const PYTHON: &str = "3.11";
/// Size on the USB, shown before preparing (Python + Open WebUI's packages, CPU-only PyTorch).
pub const ESTIMATE: u64 = 2_700_000_000;
const PBS: &str = "https://github.com/astral-sh/python-build-standalone/releases";

/// What `package.json` records about the Open WebUI install.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub python: String,
    pub files: usize,
}

/// What to download: uv (for this computer) and Python (for the target).
pub struct Parts {
    pub uv: Asset,
    pub python: Asset,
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

/// The platform name Python packaging uses for a Stowaway target.
pub fn triple(target: &str) -> Option<&'static str> {
    Some(match target {
        "windows-x64" => "x86_64-pc-windows-msvc",
        "windows-arm64" => "aarch64-pc-windows-msvc",
        "linux-x64" => "x86_64-unknown-linux-gnu",
        "linux-arm64" => "aarch64-unknown-linux-gnu",
        "macos-arm64" => "aarch64-apple-darwin",
        "macos-x64" => "x86_64-apple-darwin",
        _ => return None,
    })
}

/// Finds the downloads; fails before anything is written when one is missing.
pub fn resolve(target: &str) -> Res<Parts> {
    let t = triple(target).ok_or("Open WebUI is not available for this system.")?;
    Ok(Parts {
        uv: uv()?,
        python: python(t, target)?,
    })
}

fn uv() -> Res<Asset> {
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let want = format!("uv-{arch}-pc-windows-msvc.zip");
    let rel = get_json("https://api.github.com/repos/astral-sh/uv/releases/latest")?;
    let version = rel["tag_name"].as_str().unwrap_or("uv").to_string();
    rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == want.as_str()))
        .and_then(|a| releases::to_asset(a, String::new(), "uv", &version))
        .ok_or_else(|| format!("The uv download ({want}) was not found."))
}

/// The newest Python 3.11 build for `triple`, from the SHA256SUMS list of the latest release.
fn python(triple: &str, target: &str) -> Res<Asset> {
    let sums = http()
        .get(&format!("{PBS}/latest/download/SHA256SUMS"))
        .call()
        .map_err(|e| format!("Could not look up Python downloads: {e}"))?
        .into_string()
        .map_err(err("Could not read the Python download list"))?;
    pick_python(&sums, triple, target)
        .ok_or_else(|| format!("No Python {PYTHON} download was found for {target}."))
}

fn pick_python(sums: &str, triple: &str, target: &str) -> Option<Asset> {
    let re = regex::Regex::new(&format!(
        r"^cpython-({}\.(\d+))\+(\d+)-{}-install_only_stripped\.tar\.gz$",
        regex::escape(PYTHON),
        regex::escape(triple)
    ))
    .ok()?;
    let mut best: Option<(u32, Asset)> = None;
    for line in sums.lines() {
        let mut it = line.split_whitespace();
        let (Some(sha), Some(name)) = (it.next(), it.next()) else {
            continue;
        };
        let Some(c) = re.captures(name) else { continue };
        let patch: u32 = c[2].parse().unwrap_or(0);
        if best.as_ref().map(|(p, _)| patch > *p).unwrap_or(true) {
            best = Some((
                patch,
                Asset {
                    name: name.to_string(),
                    url: format!("{PBS}/download/{}/{}", &c[3], name.replace('+', "%2B")),
                    size: 0,
                    sha256: Some(sha.to_lowercase()),
                    dest: format!("webui/{target}/python"),
                    kind: "python".into(),
                    version: c[1].to_string(),
                },
            ));
        }
    }
    best.map(|(_, a)| a)
}

/// The Python program inside `webui/<target>/python`.
pub fn python_exe(dir: &Path, target: &str) -> PathBuf {
    if target.starts_with("windows") {
        dir.join("python.exe")
    } else {
        dir.join("bin").join("python3")
    }
}

/// True when the Open WebUI install on the USB looks whole.
pub fn present(root: &Path, target: &str) -> bool {
    let base = root.join("webui").join(target);
    python_exe(&base.join("python"), target).is_file()
        && base
            .join("site")
            .join("open_webui")
            .join("main.py")
            .is_file()
}

/// Downloads uv and Python, installs Open WebUI's packages for the target into the local cache,
/// then writes Python and the packages to `root/webui/<target>`.
pub fn install(
    parts: &Parts,
    target: &str,
    root: &Path,
    cache: &Path,
    cancel: &AtomicBool,
    emit: Emit,
) -> Res<Installed> {
    let triple = triple(target).ok_or("Open WebUI is not available for this system.")?;

    // uv, the package installer (runs on this computer only; it is not put on the USB).
    let uv_zip = cache
        .join("uv")
        .join(&parts.uv.version)
        .join(&parts.uv.name);
    fetch::download(
        &parts.uv.url,
        &uv_zip,
        parts.uv.size,
        parts.uv.sha256.as_deref(),
        None,
        cancel,
        &|d, t| {
            step(
                emit,
                "download",
                "Downloading uv (it installs Open WebUI)",
                d,
                t,
                &parts.uv.name,
            )
        },
    )?;
    let uv_dir = cache.join("uv").join(&parts.uv.version).join("bin");
    if !uv_dir.join("uv.exe").is_file() {
        fetch::extract(&uv_zip, &uv_dir, cancel)?;
    }
    let uv = uv_dir.join("uv.exe");
    if !uv.is_file() {
        return Err("The uv download did not contain uv.exe.".into());
    }

    // Python for the target system, straight to the USB.
    let py = &parts.python;
    let py_file = cache.join("python").join(&py.name);
    fetch::download(
        &py.url,
        &py_file,
        py.size,
        py.sha256.as_deref(),
        None,
        cancel,
        &|d, t| {
            step(
                emit,
                "download",
                &format!("Downloading Python {} for Open WebUI", py.version),
                d,
                t,
                &py.name,
            )
        },
    )?;
    let base = root.join("webui").join(target);
    step(emit, "unpack", "Writing Python to the USB", 0, 1, "");
    fetch::extract(&py_file, &base.join("python"), cancel)?;

    // Open WebUI's packages, for the target system, into the local cache first (fast disk).
    let site = cache.join("webui").join(format!("{target}-site"));
    let _ = fs::remove_dir_all(&site);
    fs::create_dir_all(&site).map_err(err("Could not create a folder in the cache"))?;
    let mut cmd = Command::new(&uv);
    cmd.args(["pip", "install", "--target"])
        .arg(&site)
        .args([
            "--python",
            PYTHON,
            "--python-version",
            PYTHON,
            "--python-platform",
            triple,
        ])
        // PyTorch comes from its CPU-only index: the default Linux build pulls in 3 GB of CUDA.
        .args([
            "--extra-index-url",
            "https://download.pytorch.org/whl/cpu",
            "--index-strategy",
            "unsafe-best-match",
        ])
        .args(["--link-mode", "copy", "open-webui"])
        .env("UV_CACHE_DIR", cache.join("uv-cache"))
        .env("UV_PYTHON_INSTALL_DIR", cache.join("uv-python"))
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    step(
        emit,
        "webui",
        "Installing Open WebUI (downloads about 1 GB)",
        0,
        1,
        "",
    );
    let mut child = cmd.spawn().map_err(err("Could not start uv"))?;
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let readers: Vec<_> = [
        child
            .stderr
            .take()
            .map(|r| Box::new(r) as Box<dyn std::io::Read + Send>),
        child
            .stdout
            .take()
            .map(|r| Box::new(r) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|r| {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(r).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                t.push(line);
                if t.len() > 40 {
                    t.remove(0);
                }
            }
        })
    })
    .collect();
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled.".into());
        }
        if let Some(s) = child.try_wait().map_err(err("uv stopped"))? {
            break s;
        }
        let last = tail.lock().unwrap().last().cloned().unwrap_or_default();
        step(
            emit,
            "webui",
            "Installing Open WebUI (downloads about 1 GB)",
            0,
            1,
            &last,
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    for r in readers {
        let _ = r.join();
    }
    if !status.success() {
        let t = tail.lock().unwrap();
        let why: Vec<&String> = t
            .iter()
            .filter(|l| !l.trim().is_empty())
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        return Err(format!(
            "Open WebUI could not be installed for {target}. uv said:\n{}",
            why.iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    let version = fs::read_dir(&site)
        .map_err(err("Could not read the installed packages"))?
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.strip_prefix("open_webui-")
                .and_then(|v| v.strip_suffix(".dist-info"))
                .map(str::to_string)
        })
        .next()
        .ok_or("Open WebUI was not installed (no open_webui package).")?;

    // Then to the USB.
    let files = copy_tree(&site, &base.join("site"), cancel, emit)?;
    Ok(Installed {
        version,
        python: py.version.clone(),
        files,
    })
}

/// Copies a folder tree with progress, replacing what was there. Returns the number of files.
fn copy_tree(from: &Path, to: &Path, cancel: &AtomicBool, emit: Emit) -> Res<usize> {
    let mut list = vec![];
    walk(from, &mut list)?;
    let total: u64 = list.iter().map(|(_, n)| *n).sum::<u64>().max(1);
    let tmp = PathBuf::from(format!("{}.new", to.display()));
    let _ = fs::remove_dir_all(&tmp);
    let mut done = 0u64;
    for (i, (p, n)) in list.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        let rel = p.strip_prefix(from).unwrap_or(p);
        let out = tmp.join(rel);
        if let Some(d) = out.parent() {
            fs::create_dir_all(d).map_err(err("Could not create a folder on the USB drive"))?;
        }
        fs::copy(p, &out).map_err(err("Could not write Open WebUI to the USB drive"))?;
        done += n;
        if i % 50 == 0 {
            step(
                emit,
                "webui-copy",
                "Writing Open WebUI to the USB",
                done,
                total,
                &format!("{} of {} files", i + 1, list.len()),
            );
        }
    }
    let _ = fs::remove_dir_all(to);
    fs::rename(&tmp, to).map_err(err("Could not finish writing Open WebUI"))?;
    step(
        emit,
        "webui-copy",
        "Writing Open WebUI to the USB",
        total,
        total,
        "",
    );
    Ok(list.len())
}

fn walk(dir: &Path, out: &mut Vec<(PathBuf, u64)>) -> Res<()> {
    for e in fs::read_dir(dir)
        .map_err(err("Could not read a folder"))?
        .flatten()
    {
        let p = e.path();
        let ft = e.file_type().map_err(err("Could not read a folder"))?;
        if ft.is_dir() {
            // Byte-code compiled on this computer is for its Python, not the USB's; Python makes its own.
            if e.file_name() != "__pycache__" {
                walk(&p, out)?;
            }
        } else {
            out.push((p, e.metadata().map(|m| m.len()).unwrap_or(0)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn python_pick() {
        let sums = "\
aa  cpython-3.11.9+20250101-x86_64-pc-windows-msvc-install_only_stripped.tar.gz
bb  cpython-3.11.14+20251209-x86_64-pc-windows-msvc-install_only_stripped.tar.gz
cc  cpython-3.11.14+20251209-x86_64-pc-windows-msvc-install_only.tar.gz
dd  cpython-3.12.12+20251209-x86_64-pc-windows-msvc-install_only_stripped.tar.gz
ee  cpython-3.11.14+20251209-aarch64-apple-darwin-install_only_stripped.tar.gz
";
        let a = pick_python(sums, "x86_64-pc-windows-msvc", "windows-x64").unwrap();
        assert_eq!(a.version, "3.11.14");
        assert_eq!(a.sha256.as_deref(), Some("bb"));
        assert!(a.url.ends_with("/download/20251209/cpython-3.11.14%2B20251209-x86_64-pc-windows-msvc-install_only_stripped.tar.gz"));
        assert_eq!(a.dest, "webui/windows-x64/python");
        assert!(pick_python(sums, "x86_64-unknown-linux-gnu", "linux-x64").is_none());
        for t in releases::TARGETS {
            assert!(triple(t).is_some());
        }
    }
}
