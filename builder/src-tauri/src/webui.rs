//! Open WebUI, the advanced chat interface (Chat mode, optional).
//!
//! The USB gets a Python for the target system (python-build-standalone) and Open WebUI's packages.
//! The packages are installed ahead of time on this computer with uv, for the target system
//! (`--python-platform`), so the stick works offline. Both go into one archive,
//! `Stowaway/webui/<target>/openwebui.zip` (`python/` and `site/` inside): Open WebUI is some 35,000
//! small files, and USB sticks often use 1 MB clusters, where each small file would take 1 MB (and
//! reading them one by one is slow). The Stowaway app unpacks the archive once on the computer.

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
/// Size on the USB, shown before preparing (the archive of Python + Open WebUI's packages).
pub const ESTIMATE: u64 = 1_000_000_000;
/// The archive on the USB, in `webui/<target>/`.
pub const ARCHIVE: &str = "openwebui.zip";
const PBS: &str = "https://github.com/astral-sh/python-build-standalone/releases";

/// What `package.json` records about the Open WebUI install.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub python: String,
    pub files: usize,
}

/// What to download: uv and a Python for this computer (uv resolves packages with it), and
/// Python for the target system.
pub struct Parts {
    pub uv: Asset,
    pub python: Asset,
    pub host_python: Asset,
}

/// The platform name of the computer the builder runs on.
fn host_triple() -> &'static str {
    triple(releases::own_target()).unwrap_or("x86_64-pc-windows-msvc")
}

/// A program's file name on this computer.
fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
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
    let sums = python_list()?;
    let find = |triple: &str, target: &str| {
        pick_python(&sums, triple, target)
            .ok_or_else(|| format!("No Python {PYTHON} download was found for {target}."))
    };
    Ok(Parts {
        uv: uv()?,
        python: find(t, target)?,
        host_python: find(host_triple(), "host")?,
    })
}

fn uv() -> Res<Asset> {
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    };
    let _ = arch;
    let want = if cfg!(windows) {
        format!("uv-{}.zip", host_triple())
    } else {
        format!("uv-{}.tar.gz", host_triple())
    };
    let rel = get_json("https://api.github.com/repos/astral-sh/uv/releases/latest")?;
    let version = rel["tag_name"].as_str().unwrap_or("uv").to_string();
    rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == want.as_str()))
        .and_then(|a| releases::to_asset(a, String::new(), "uv", &version))
        .ok_or_else(|| format!("The uv download ({want}) was not found."))
}

/// The SHA256SUMS list of the latest python-build-standalone release (every build's file name).
fn python_list() -> Res<String> {
    http()
        .get(&format!("{PBS}/latest/download/SHA256SUMS"))
        .call()
        .map_err(|e| format!("Could not look up Python downloads: {e}"))?
        .into_string()
        .map_err(err("Could not read the Python download list"))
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

/// True when the Open WebUI archive is on the USB and opens.
pub fn present(root: &Path, target: &str) -> bool {
    let zip = root.join("webui").join(target).join(ARCHIVE);
    fs::File::open(zip)
        .ok()
        .and_then(|f| zip::ZipArchive::new(f).ok())
        .map(|z| z.index_for_name("site/open_webui/main.py").is_some())
        .unwrap_or(false)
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
    let uv = uv_dir.join(exe("uv"));
    if !uv.is_file() {
        fetch::extract(&uv_zip, &uv_dir, cancel)?;
        fetch::make_runnable(&uv_dir);
    }
    if !uv.is_file() {
        return Err("The uv download did not contain the uv program.".into());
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
    let py_dir = cache.join("webui").join(format!("{target}-python"));
    step(emit, "unpack", "Unpacking Python", 0, 1, "");
    let _ = fs::remove_dir_all(&py_dir);
    fetch::extract(&py_file, &py_dir, cancel)?;

    // A Python for this computer, in the cache: uv needs one to resolve packages. uv's own
    // Python downloads are turned off (they fail on some Windows setups while linking folders).
    let host = &parts.host_python;
    let host_dir = cache.join("python-host").join(&host.version);
    let host_exe = if cfg!(windows) {
        host_dir.join("python.exe")
    } else {
        host_dir.join("bin").join("python3")
    };
    if !host_exe.is_file() {
        let host_file = cache.join("python").join(&host.name);
        fetch::download(
            &host.url,
            &host_file,
            host.size,
            host.sha256.as_deref(),
            None,
            cancel,
            &|d, t| {
                step(
                    emit,
                    "download",
                    &format!("Downloading Python {} for this computer", host.version),
                    d,
                    t,
                    &host.name,
                )
            },
        )?;
        let _ = fs::remove_dir_all(&host_dir);
        fetch::extract(&host_file, &host_dir, cancel)?;
        fetch::make_runnable(&host_dir);
    }
    if !host_exe.is_file() {
        return Err("The Python download for this computer did not contain Python.".into());
    }

    // Open WebUI's packages, for the target system, into the local cache first (fast disk).
    let site = cache.join("webui").join(format!("{target}-site"));
    let _ = fs::remove_dir_all(&site);
    fs::create_dir_all(&site).map_err(err("Could not create a folder in the cache"))?;
    let mut cmd = Command::new(&uv);
    cmd.args(["pip", "install", "--target"])
        .arg(&site)
        .arg("--python")
        .arg(&host_exe)
        .args([
            "--no-python-downloads",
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

    // Then to the USB, as one archive.
    let files = pack(&[("python", &py_dir), ("site", &site)], &base, cancel, emit)?;
    Ok(Installed {
        version,
        python: py.version.clone(),
        files,
    })
}

/// Writes the folders into `<base>/openwebui.zip` (each under its name), replacing an older
/// install. Returns the number of files.
fn pack(trees: &[(&str, &Path)], base: &Path, cancel: &AtomicBool, emit: Emit) -> Res<usize> {
    let mut list = vec![];
    for (name, dir) in trees {
        let mut files = vec![];
        walk(dir, &mut files)?;
        for (p, n) in files {
            let rel = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            list.push((format!("{name}/{rel}"), p, n));
        }
    }
    let total: u64 = list.iter().map(|(_, _, n)| *n).sum::<u64>().max(1);
    fs::create_dir_all(base).map_err(err("Could not create a folder on the USB drive"))?;
    let out = base.join(ARCHIVE);
    let part = base.join(format!("{ARCHIVE}.part"));
    let file = fs::File::create(&part).map_err(err("Could not write Open WebUI to the USB drive"))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::with_capacity(4 << 20, file));
    // Fast compression: the archive is written once and unpacked on each new computer.
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1))
        .unix_permissions(0o755);
    let mut done = 0u64;
    let write_err = |e: String| format!("Could not write Open WebUI to the USB drive: {e}");
    for (i, (name, p, n)) in list.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            drop(zip);
            let _ = fs::remove_file(&part);
            return Err("Cancelled.".into());
        }
        zip.start_file(name.as_str(), opts).map_err(|e| write_err(e.to_string()))?;
        let mut src = fs::File::open(p).map_err(err("Could not read an Open WebUI file"))?;
        std::io::copy(&mut src, &mut zip).map_err(|e| write_err(e.to_string()))?;
        done += n;
        if i % 200 == 0 {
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
    let mut w = zip.finish().map_err(|e| write_err(e.to_string()))?;
    std::io::Write::flush(&mut w).map_err(|e| write_err(e.to_string()))?;
    drop(w);
    // Remove older layouts (loose folders) and half-written leftovers, then put the archive in place.
    for old in ["python", "site", "python.new", "site.new"] {
        let _ = fs::remove_dir_all(base.join(old));
    }
    let _ = fs::remove_file(&out);
    fs::rename(&part, &out).map_err(err("Could not finish writing Open WebUI"))?;
    step(emit, "webui-copy", "Writing Open WebUI to the USB", total, total, "");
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
