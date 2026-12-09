//! Resumable downloads, copies with progress, SHA-256 checks and archive extraction.

use crate::util::{err, http, Res};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Progress<'a> = &'a dyn Fn(u64, u64);

const BUF: usize = 4 << 20;

fn cancelled(c: &AtomicBool) -> Res<()> {
    if c.load(Ordering::Relaxed) {
        Err("Cancelled.".into())
    } else {
        Ok(())
    }
}

pub fn sha256_file(path: &Path, cancel: &AtomicBool, progress: Progress) -> Res<String> {
    let mut f = File::open(path).map_err(err("Could not read a file"))?;
    let total = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let mut done = 0u64;
    loop {
        cancelled(cancel)?;
        let n = f.read(&mut buf).map_err(err("Could not read a file"))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    Ok(hex::encode(h.finalize()))
}

fn check(expected: Option<&str>, got: &str, what: &str) -> Res<()> {
    match expected {
        Some(e) if !e.eq_ignore_ascii_case(got) => Err(format!(
            "{what} failed the SHA-256 check (expected {}…, got {}…). It was removed; try again.",
            &e[..12.min(e.len())],
            &got[..12]
        )),
        _ => Ok(()),
    }
}

/// Downloads `url` to `dest`, resuming from `dest.part`. Returns the SHA-256 of the file.
pub fn download(
    url: &str,
    dest: &Path,
    size: u64,
    sha256: Option<&str>,
    token: Option<&str>,
    cancel: &AtomicBool,
    progress: Progress,
) -> Res<String> {
    // A local archive (development builds).
    if let Some(src) = url.strip_prefix("file:") {
        return copy(Path::new(src), dest, cancel, progress);
    }
    // Already there and correct (cache hit or an earlier run).
    if let (Ok(m), Some(want)) = (fs::metadata(dest), sha256) {
        if m.len() == size {
            let got = sha256_file(dest, cancel, &|_, _| {})?;
            if got.eq_ignore_ascii_case(want) {
                progress(size, size);
                return Ok(got);
            }
        }
    }
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(err("Could not create a folder"))?;
    }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let mut hasher = Sha256::new();
    let mut have = 0u64;
    if let Ok(mut f) = File::open(&part) {
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if size > 0 && len < size {
            let mut buf = vec![0u8; BUF];
            loop {
                cancelled(cancel)?;
                let n = f.read(&mut buf).map_err(err("Could not read a partial download"))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                have += n as u64;
            }
        }
    }
    if have == 0 {
        let _ = fs::remove_file(&part);
    }

    let mut req = http().get(url);
    if let Some(t) = token.filter(|t| !t.trim().is_empty()) {
        if url.contains("huggingface.co") {
            req = req.set("Authorization", &format!("Bearer {}", t.trim()));
        }
    }
    if have > 0 {
        req = req.set("Range", &format!("bytes={have}-"));
    }
    let resp = req.call().map_err(|e| match e {
        ureq::Error::Status(401 | 403, _) => {
            "Hugging Face refused the download. This model may need you to accept its license on huggingface.co and add an access token in Advanced settings.".to_string()
        }
        ureq::Error::Status(code, _) => format!("Download failed: HTTP {code}"),
        other => format!("Download failed: {other}. Check the internet connection; the download resumes where it stopped."),
    })?;
    if have > 0 && resp.status() != 206 {
        // Server ignored the range: start over.
        hasher = Sha256::new();
        have = 0;
        let _ = fs::remove_file(&part);
    }
    let total = if size > 0 {
        size
    } else {
        resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0) + have
    };
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)
        .map_err(err("Could not write to the USB drive"))?;
    let mut body = resp.into_reader();
    let mut buf = vec![0u8; BUF];
    let mut done = have;
    progress(done, total);
    loop {
        cancelled(cancel)?;
        let n = body.read(&mut buf).map_err(|e| {
            format!("Download stopped: {e}. Start again to resume where it stopped.")
        })?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(err("Could not write to the USB drive"))?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    out.sync_all().map_err(err("Could not finish writing"))?;
    drop(out);
    if size > 0 && done != size {
        return Err(format!(
            "Download ended early ({done} of {size} bytes). Start again to resume."
        ));
    }
    let got = hex::encode(hasher.finalize());
    if let Err(e) = check(sha256, &got, "The download") {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let _ = fs::remove_file(dest);
    fs::rename(&part, dest).map_err(err("Could not finish the download"))?;
    Ok(got)
}

/// Copies a local file with progress; returns the SHA-256 of what was read.
pub fn copy(src: &Path, dest: &Path, cancel: &AtomicBool, progress: Progress) -> Res<String> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(err("Could not create a folder"))?;
    }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let mut input = File::open(src).map_err(err("Could not open the model file"))?;
    let total = input.metadata().map(|m| m.len()).unwrap_or(0);
    let mut out = File::create(&part).map_err(err("Could not write to the USB drive"))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; BUF];
    let mut done = 0u64;
    loop {
        cancelled(cancel)?;
        let n = input.read(&mut buf).map_err(err("Could not read the model file"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(err("Could not write to the USB drive"))?;
        h.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    out.sync_all().map_err(err("Could not finish writing"))?;
    drop(out);
    let _ = fs::remove_file(dest);
    fs::rename(&part, dest).map_err(err("Could not finish the copy"))?;
    Ok(hex::encode(h.finalize()))
}

/// Reads a written file back and compares it with the expected hash.
pub fn verify(path: &Path, sha256: &str, cancel: &AtomicBool, progress: Progress) -> Res<()> {
    let got = sha256_file(path, cancel, progress)?;
    check(Some(sha256), &got, &path.file_name().unwrap_or_default().to_string_lossy())
}

/// Common leading folder of all entries (archives often wrap everything in `llama-bNNNN/`).
fn common_prefix(names: &[String]) -> String {
    let first = match names.iter().find(|n| n.contains('/')) {
        Some(f) => f.split('/').next().unwrap_or("").to_string() + "/",
        None => return String::new(),
    };
    if names.iter().all(|n| n.starts_with(&first) || n.trim_end_matches('/') == first.trim_end_matches('/')) {
        first
    } else {
        String::new()
    }
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut p = root.to_path_buf();
    for c in rel.split('/') {
        match c {
            "" | "." => {}
            ".." => return None,
            c if c.contains(':') || c.contains('\\') => return None,
            c => p.push(c),
        }
    }
    Some(p)
}

/// Lets the programs in a folder run (macOS and Linux; archives unpacked here lose the flag).
pub fn make_runnable(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    make_runnable(&p);
                } else {
                    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o755));
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Extracts a .zip or .tar.gz into `dest` (replacing it), stripping one wrapping folder.
/// Symlinks (exFAT has none) are replaced by copies of their targets.
pub fn extract(archive: &Path, dest: &Path, cancel: &AtomicBool) -> Res<()> {
    let tmp = PathBuf::from(format!("{}.new", dest.display()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).map_err(err("Could not create a folder on the USB drive"))?;
    let name = archive.to_string_lossy().to_lowercase();
    if name.ends_with(".zip") {
        let f = File::open(archive).map_err(err("Could not open a package"))?;
        let mut z = zip::ZipArchive::new(f).map_err(err("Damaged package"))?;
        let names: Vec<String> = (0..z.len())
            .filter_map(|i| z.by_index(i).ok().map(|e| e.name().to_string()))
            .collect();
        let prefix = common_prefix(&names);
        for i in 0..z.len() {
            cancelled(cancel)?;
            let mut e = z.by_index(i).map_err(err("Damaged package"))?;
            let rel = e.name().strip_prefix(&prefix).unwrap_or(e.name()).to_string();
            let Some(out) = safe_join(&tmp, &rel) else { continue };
            if e.is_dir() {
                fs::create_dir_all(&out).map_err(err("Could not create a folder"))?;
                continue;
            }
            if let Some(p) = out.parent() {
                fs::create_dir_all(p).map_err(err("Could not create a folder"))?;
            }
            let mut w = File::create(&out).map_err(err("Could not write to the USB drive"))?;
            std::io::copy(&mut e, &mut w).map_err(err("Could not unpack a package"))?;
        }
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        let open = || -> Res<tar::Archive<flate2::read::GzDecoder<File>>> {
            let f = File::open(archive).map_err(err("Could not open a package"))?;
            Ok(tar::Archive::new(flate2::read::GzDecoder::new(f)))
        };
        let mut names = vec![];
        for e in open()?.entries().map_err(err("Damaged package"))? {
            let e = e.map_err(err("Damaged package"))?;
            names.push(e.path().map_err(err("Damaged package"))?.to_string_lossy().replace('\\', "/"));
        }
        let names: Vec<String> = names.into_iter().map(|n| n.trim_start_matches("./").to_string()).collect();
        let prefix = common_prefix(&names);
        let mut links: Vec<(PathBuf, PathBuf)> = vec![];
        for e in open()?.entries().map_err(err("Damaged package"))? {
            cancelled(cancel)?;
            let mut e = e.map_err(err("Damaged package"))?;
            let path = e.path().map_err(err("Damaged package"))?.to_string_lossy().replace('\\', "/");
            let path = path.trim_start_matches("./");
            let rel = path.strip_prefix(&prefix).unwrap_or(path).to_string();
            let Some(out) = safe_join(&tmp, &rel) else { continue };
            let kind = e.header().entry_type();
            if kind.is_dir() {
                fs::create_dir_all(&out).map_err(err("Could not create a folder"))?;
            } else if kind.is_symlink() || kind.is_hard_link() {
                if let Ok(Some(target)) = e.link_name() {
                    let t = target.to_string_lossy().replace('\\', "/");
                    let base = if kind.is_hard_link() {
                        safe_join(&tmp, t.strip_prefix(&prefix).unwrap_or(&t))
                    } else {
                        out.parent().and_then(|p| safe_join(p, &t))
                    };
                    if let Some(b) = base {
                        links.push((out, b));
                    }
                }
            } else if kind.is_file() {
                if let Some(p) = out.parent() {
                    fs::create_dir_all(p).map_err(err("Could not create a folder"))?;
                }
                let mut w = File::create(&out).map_err(err("Could not write to the USB drive"))?;
                std::io::copy(&mut e, &mut w).map_err(err("Could not unpack a package"))?;
            }
        }
        // Resolve links in a few passes (a link may point to another link).
        for _ in 0..4 {
            links.retain(|(link, target)| fs::copy(target, link).is_err());
        }
    } else {
        return Err(format!("Unknown package type: {}", archive.display()));
    }
    let _ = fs::remove_dir_all(dest);
    fs::rename(&tmp, dest).map_err(err("Could not finish unpacking"))?;
    Ok(())
}

/// All files under `dir` with their SHA-256, as paths relative to `root` with `/`.
pub fn hash_tree(root: &Path, dir: &Path, cancel: &AtomicBool, out: &mut Vec<(String, String)>) -> Res<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(err("Could not read a folder"))?
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            hash_tree(root, &p, cancel, out)?;
        } else {
            let rel = p.strip_prefix(root).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            out.push((rel, sha256_file(&p, cancel, &|_, _| {})?));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix() {
        let n = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(common_prefix(&n(&["llama-b1/", "llama-b1/a", "llama-b1/b/c"])), "llama-b1/");
        assert_eq!(common_prefix(&n(&["a.dll", "b.exe"])), "");
        assert_eq!(common_prefix(&n(&["x/a", "y/b"])), "");
    }
    #[test]
    fn no_escape() {
        let r = Path::new("C:/root");
        assert!(safe_join(r, "../evil").is_none());
        assert!(safe_join(r, "a/../../evil").is_none());
        assert!(safe_join(r, "a/b").is_some());
    }
}
