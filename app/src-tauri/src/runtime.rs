//! Starts the model server (llama.cpp) and the agent server (Stowaway Agent) from the USB.

use crate::procs::{free_port, random_hex, Procs};
use crate::usb::Package;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub struct Model {
    pub port: u16,
    pub key: String,
    pub backend: String,
    pub id: String,
    pub name: String,
}

pub struct Agent {
    pub port: u16,
    pub password: String,
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// Data folder: on the USB, or a temporary one removed on exit.
pub fn data_dir(root: &Path, pkg: &Package, temp: &Path) -> PathBuf {
    if pkg.session_logs == "temp" {
        temp.to_path_buf()
    } else {
        root.join("Stowaway").join("data")
    }
}

/// On Linux/macOS an exFAT USB may forbid running programs: copy the folder to the local cache.
fn runnable_dir(dir: &Path, tag: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        let probe = dir.join("llama-server");
        let ok = Command::new(&probe)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if ok {
            return Ok(dir.to_path_buf());
        }
        cache_copy(dir, tag)
    }
    #[cfg(not(unix))]
    {
        let _ = tag;
        Ok(dir.to_path_buf())
    }
}

/// Copies a runtime folder (files only) to ~/.cache/stowaway and makes it runnable.
#[cfg(unix)]
fn cache_copy(dir: &Path, tag: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .ok_or("No cache folder on this computer.")?;
    let dest = base.join("stowaway").join(format!(
        "runtime-{tag}-{}",
        dir.file_name().unwrap_or_default().to_string_lossy()
    ));
    let marker = dest.join(".complete");
    if !marker.is_file() {
        std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
            if e.path().is_file() {
                std::fs::copy(e.path(), dest.join(e.file_name())).map_err(|e| e.to_string())?;
            }
        }
        let _ = std::fs::write(&marker, b"");
    }
    for e in std::fs::read_dir(&dest)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&dest)
            .output();
    }
    Ok(dest)
}

fn health(port: u16, key: &str) -> Option<u16> {
    let r = ureq::get(&format!("http://127.0.0.1:{port}/health"))
        .set("Authorization", &format!("Bearer {key}"))
        .timeout(Duration::from_secs(3))
        .call();
    match r {
        Ok(resp) => Some(resp.status()),
        Err(ureq::Error::Status(code, _)) => Some(code),
        Err(_) => None,
    }
}

/// Extra llama.cpp settings that make the model answer faster on everyday computers.
/// Draft tokens come from text already in the conversation (n-gram speculative decoding), which
/// speeds up an agent that rewrites files it has read, with no second model to load.
const TUNING: [&str; 2] = ["--spec-type", "ngram-mod"];

/// `-ngl` for llama.cpp. On a graphics card "auto" lets llama.cpp fit as many layers as its memory
/// holds and keep the rest (and, for mixture-of-experts models, the experts) in RAM, instead of
/// failing when the whole model does not fit.
fn gpu_layers(gpu: bool, setting: &str) -> String {
    match (gpu, setting) {
        (false, _) => "0".into(),
        (true, "" | "Auto") => "auto".into(),
        (true, "All") => "all".into(),
        (true, n) if n.parse::<u32>().is_ok() => n.into(),
        (true, _) => "auto".into(),
    }
}

/// One way to run llama.cpp: a folder, the GPU kind it uses (None = processor) and an extra folder
/// of libraries (the CUDA runtime).
struct Way {
    dir: PathBuf,
    gpu: Option<&'static str>,
    libs: Option<PathBuf>,
}

/// Lets llama.cpp find its libraries: its own folder and the extra one.
fn lib_env(cmd: &mut Command, dir: &Path, libs: Option<&Path>) {
    let mut paths: Vec<PathBuf> = vec![dir.to_path_buf()];
    if let Some(l) = libs {
        paths.push(l.to_path_buf());
    }
    let var = if cfg!(windows) {
        "PATH"
    } else if cfg!(target_os = "macos") {
        "DYLD_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    };
    if let Some(old) = std::env::var_os(var) {
        paths.extend(std::env::split_paths(&old));
    }
    if let Ok(j) = std::env::join_paths(paths) {
        cmd.env(var, j);
    }
}

/// Asks llama.cpp which devices it can use (`--list-devices`), with a time limit.
fn list_devices(server: &Path, dir: &Path, libs: Option<&Path>) -> String {
    let mut cmd = Command::new(server);
    cmd.arg("--list-devices")
        .current_dir(dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    lib_env(&mut cmd, dir, libs);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if t0.elapsed() < Duration::from_secs(30) => {
                std::thread::sleep(Duration::from_millis(200))
            }
            _ => {
                let _ = child.kill();
                break;
            }
        }
    }
    child
        .wait_with_output()
        .map(|o| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .unwrap_or_default()
}

/// True when the device list names a device of this kind.
fn has_device(list: &str, gpu: &str) -> bool {
    let names: &[&str] = match gpu {
        "CUDA" => &["CUDA"],
        "Vulkan" => &["Vulkan"],
        "Metal" => &["Metal", "MTL"],
        _ => &[],
    };
    list.lines().any(|l| {
        let l = l.trim_start();
        names.iter().any(|n| l.starts_with(n)) && l.contains(':')
    })
}

/// The ways to run llama.cpp on this computer, fastest first: NVIDIA CUDA, Vulkan or Apple Metal,
/// then the processor.
fn ways(rt: &Path, pkg: &Package, target: &str) -> Vec<Way> {
    let mut out = vec![];
    let gpu_allowed = pkg.server.ngl != "None (CPU only)" && pkg.acceleration != "cpu";
    let cpu = if rt.join("cpu").is_dir() {
        Some(rt.join("cpu"))
    } else if rt.join(exe("llama-server")).is_file() {
        Some(rt.to_path_buf())
    } else {
        None
    };
    if gpu_allowed {
        if rt.join("cuda").is_dir() {
            let libs = rt.join("cuda-rt");
            out.push(Way {
                dir: rt.join("cuda"),
                gpu: Some("CUDA"),
                libs: libs.is_dir().then_some(libs),
            });
        }
        if rt.join("vulkan").is_dir() {
            out.push(Way {
                dir: rt.join("vulkan"),
                gpu: Some("Vulkan"),
                libs: None,
            });
        }
        // The Apple silicon build of llama.cpp has Metal built in.
        if target == "macos-arm64" {
            if let Some(c) = &cpu {
                out.push(Way {
                    dir: c.clone(),
                    gpu: Some("Metal"),
                    libs: None,
                });
            }
        }
    }
    if let Some(c) = cpu {
        out.push(Way {
            dir: c,
            gpu: None,
            libs: None,
        });
    }
    out
}

/// Starts llama-server with model number `index` and waits until it is loaded.
/// `progress(label)` reports what is happening.
pub fn start_model(
    root: &Path,
    pkg: &Package,
    index: usize,
    procs: &Procs,
    logs: &Path,
    progress: &dyn Fn(&str),
) -> Result<Model, String> {
    let stow = root.join("Stowaway");
    let entry = pkg
        .models
        .get(index)
        .or_else(|| pkg.models.first())
        .ok_or("This USB has no model.")?;
    let model_path = stow.join(entry.file.replace('/', std::path::MAIN_SEPARATOR_STR));
    if !model_path.is_file() {
        return Err(format!("The model file is missing: {}", entry.file));
    }
    let target = crate::usb::this_target();
    let rt = stow.join("runtime").join(&target);
    if !rt.is_dir() {
        return Err(format!(
            "This USB was prepared for {}, but this computer is {target}. Prepare a USB for this system with Stowaway Builder.",
            pkg.target
        ));
    }
    let ways = ways(&rt, pkg, &target);
    if ways.is_empty() {
        return Err("The llama.cpp files are missing on this USB.".into());
    }

    let key = random_hex(24);
    let id = Path::new(&entry.file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase().replace(' ', "-"))
        .unwrap_or_else(|| "model".into());
    let mut last_err = String::new();
    let count = ways.len();
    for (i, way) in ways.iter().enumerate() {
        let dir = runnable_dir(&way.dir, &pkg.llamacpp)?;
        // The CUDA libraries must be runnable too: copied like llama.cpp itself when needed.
        let libs = match &way.libs {
            #[cfg(unix)]
            Some(l) if dir != way.dir => Some(cache_copy(l, &pkg.llamacpp)?),
            Some(l) => Some(l.clone()),
            None => None,
        };
        let server = dir.join(exe("llama-server"));
        if let Some(gpu) = way.gpu {
            progress(&format!("Looking for a graphics card ({gpu})…"));
            if !has_device(&list_devices(&server, &dir, libs.as_deref()), gpu) {
                continue;
            }
        }
        let ngl = gpu_layers(way.gpu.is_some(), &pkg.server.ngl);
        let tag = way
            .gpu
            .map(|g| g.to_lowercase())
            .unwrap_or_else(|| "cpu".into());
        // Tuned first (speculative decoding); if this llama.cpp build refuses it, plain.
        for tuned in [true, false] {
            let port = free_port(pkg.server.port);
            let log = std::fs::File::create(logs.join(format!("llama-{tag}.log")))
                .map_err(|e| format!("Could not write logs: {e}"))?;
            let mut cmd = Command::new(&server);
            cmd.arg("-m")
                .arg(&model_path)
                .args(["--host", "127.0.0.1", "--port", &port.to_string()])
                .args(["-c", &pkg.server.ctx.to_string(), "-ngl", &ngl])
                .args(["--jinja", "--api-key", &key, "--alias", &id]);
            if tuned {
                cmd.args(TUNING);
            }
            cmd.current_dir(&dir)
                .stdout(log.try_clone().map_err(|e| e.to_string())?)
                .stderr(log);
            lib_env(&mut cmd, &dir, libs.as_deref());
            progress(&match way.gpu {
                Some(g) => format!("Starting the model on the graphics card ({g})…"),
                None => "Starting the model on the processor…".to_string(),
            });
            procs.spawn("llama", cmd)?;
            let t0 = Instant::now();
            let mut early_exit = false;
            loop {
                std::thread::sleep(Duration::from_millis(700));
                if let Some(code) = procs.exited("llama") {
                    procs.kill("llama");
                    last_err = format!("llama.cpp stopped (code {code}).");
                    early_exit = t0.elapsed() < Duration::from_secs(20);
                    break;
                }
                match health(port, &key) {
                    Some(200) => {
                        return Ok(Model {
                            port,
                            key,
                            backend: way
                                .gpu
                                .map(|g| format!("GPU ({g})"))
                                .unwrap_or_else(|| "CPU".into()),
                            id,
                            name: entry.name.clone(),
                        })
                    }
                    Some(503) | None => {
                        let s = t0.elapsed().as_secs();
                        progress(&format!(
                            "Loading the model from the USB… {}:{:02}",
                            s / 60,
                            s % 60
                        ));
                    }
                    Some(_) => {}
                }
                if t0.elapsed() > Duration::from_secs(20 * 60) {
                    procs.kill("llama");
                    return Err("The model did not finish loading in 20 minutes.".into());
                }
            }
            if !(tuned && early_exit) {
                break;
            }
        }
        if i + 1 < count {
            progress("The graphics card could not run the model. Trying the next way…");
        }
    }
    Err(format!(
        "The model could not start. {last_err} See Stowaway/logs for details."
    ))
}

fn agent_bin(stow: &Path) -> Option<PathBuf> {
    let dir = stow.join("agent").join(crate::usb::this_target());
    ["stowaway-agent", "opencode"]
        .iter()
        .map(|n| dir.join(exe(n)))
        .find(|p| p.is_file())
}

/// Agent config: the USB model first; free online models and API keys unless the package forbids them.
pub fn agent_config(pkg: &Package, model: &Model) -> Value {
    let p = &pkg.permissions;
    let mut policies = vec![
        // Never talk to model servers installed on this computer.
        json!({ "action": "provider.use", "resource": "ollama", "effect": "deny" }),
        json!({ "action": "provider.use", "resource": "lmstudio", "effect": "deny" }),
    ];
    if pkg.only_usb_model {
        policies.push(json!({ "action": "provider.use", "resource": "*", "effect": "deny" }));
        policies.push(json!({ "action": "provider.use", "resource": "local", "effect": "allow" }));
    }
    json!({
        "model": format!("local/{}", model.id),
        "update": "disable",
        "share": "disabled",
        "providers": {
            "local": {
                "name": "On this USB",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": { "baseURL": format!("http://127.0.0.1:{}/v1", model.port), "apiKey": model.key },
                "models": { model.id.clone(): { "name": format!("{} (USB)", model.name) } }
            }
        },
        "permissions": [
            { "action": "*", "resource": "*", "effect": "allow" },
            { "action": "edit", "resource": "*", "effect": p.edit },
            { "action": "shell", "resource": "*", "effect": p.shell },
            { "action": "webfetch", "resource": "*", "effect": p.web },
            { "action": "websearch", "resource": "*", "effect": p.web }
        ],
        "policies": policies
    })
}

fn agent_env(cmd: &mut Command, home: &Path, password: &str) {
    let x = |s: &str| home.join(s);
    let tmp = x("tmp");
    let _ = std::fs::create_dir_all(&tmp);
    cmd.env("XDG_CONFIG_HOME", x(".config"))
        .env("XDG_DATA_HOME", x(".local/share"))
        .env("XDG_CACHE_HOME", x(".cache"))
        .env("XDG_STATE_HOME", x(".local/state"))
        .env("TEMP", &tmp)
        .env("TMP", &tmp)
        .env("TMPDIR", &tmp)
        .env("OPENCODE_PASSWORD", password)
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1");
    // `stowaway-doc` (Markdown → PDF / Word / HTML) is on the agent's PATH.
    if let Some(bin) = doc_tool(home) {
        let mut paths = vec![bin];
        if let Some(old) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&old));
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }
}

/// Writes the `stowaway-doc` command, which runs this program's document maker.
fn doc_tool(home: &Path) -> Option<PathBuf> {
    // In an AppImage the running file sits in a temporary mount; APPIMAGE is the real file.
    let me = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())?;
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).ok()?;
    #[cfg(windows)]
    {
        let body = format!("@echo off\r\n\"{}\" make-doc %*\r\n", me.display());
        std::fs::write(bin.join("stowaway-doc.cmd"), body).ok()?;
        // The agent's shell is often Git Bash, which does not run `.cmd` files by bare name.
        let unix_path = me.display().to_string().replace('\\', "/");
        std::fs::write(
            bin.join("stowaway-doc"),
            format!("#!/bin/sh\nexec \"{unix_path}\" make-doc \"$@\"\n"),
        )
        .ok()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let f = bin.join("stowaway-doc");
        std::fs::write(
            &f,
            format!("#!/bin/sh\nexec \"{}\" make-doc \"$@\"\n", me.display()),
        )
        .ok()?;
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).ok()?;
    }
    Some(bin)
}

/// Standing instructions for the agent (its global AGENTS.md).
pub const AGENT_GUIDE: &str = "# Working in Stowaway

You run from a USB stick on the user's computer, often without internet. Answer in the user's language.

## Making documents

When the user asks for a document, report, letter, CV, table or similar, produce a real file in the work folder:

- **HTML**: write a complete, self-contained `.html` file (inline CSS, no external links or CDNs, so it works offline).
- **PDF or Word**: write the content as Markdown first (`name.md`: headings, lists, tables, **bold**, *italic*, code blocks), then convert it with the shell command
  `stowaway-doc name.md name.pdf` or `stowaway-doc name.md name.docx` (`stowaway-doc name.md name.html` also works).
  The type follows the output file's extension. Keep the `.md` file unless the user asks you to remove it.
- Do not install packages (pandoc, LaTeX, Python libraries) for this; `stowaway-doc` is already here and works offline.
- When done, tell the user the file name; Stowaway shows it under the changed files, where they can open it.
";

fn write_agent_config(home: &Path, cfg: &Value) -> Result<(), String> {
    for app in ["stowaway-agent", "opencode"] {
        let dir = home.join(".config").join(app);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not write agent settings: {e}"))?;
        std::fs::write(
            dir.join("opencode.json"),
            serde_json::to_string_pretty(cfg).unwrap(),
        )
        .map_err(|e| format!("Could not write agent settings: {e}"))?;
        std::fs::write(dir.join("AGENTS.md"), AGENT_GUIDE)
            .map_err(|e| format!("Could not write agent settings: {e}"))?;
    }
    Ok(())
}

pub fn start_agent(
    root: &Path,
    pkg: &Package,
    model: &Model,
    data: &Path,
    procs: &Procs,
    logs: &Path,
) -> Result<Agent, String> {
    let stow = root.join("Stowaway");
    let bin = agent_bin(&stow)
        .ok_or("The agent is missing on this USB. Prepare it again in Agent mode.")?;
    let bin = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ok = Command::new(&bin)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if ok {
                bin
            } else {
                let cache = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .ok_or("No home folder.")?
                    .join(".cache/stowaway");
                std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
                let dest = cache.join(bin.file_name().unwrap());
                std::fs::copy(&bin, &dest).map_err(|e| e.to_string())?;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
                dest
            }
        }
        #[cfg(not(unix))]
        bin
    };
    let home = data.join("agent").join("home");
    std::fs::create_dir_all(&home)
        .map_err(|e| format!("Could not create the agent folder: {e}"))?;
    write_agent_config(&home, &agent_config(pkg, model))?;
    let password = random_hex(24);
    let port = free_port(pkg.server.port.saturating_add(16));
    let log = std::fs::File::create(logs.join("agent.log")).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&bin);
    cmd.args([
        "serve",
        "--hostname",
        "127.0.0.1",
        "--port",
        &port.to_string(),
    ])
    .current_dir(&home)
    .stdout(log.try_clone().map_err(|e| e.to_string())?)
    .stderr(log);
    agent_env(&mut cmd, &home, &password);
    procs.spawn("agent", cmd)?;
    let agent = Agent { port, password };
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(500));
        if procs.exited("agent").is_some() {
            return Err(
                "The agent stopped right after starting. See Stowaway/logs/agent.log.".into(),
            );
        }
        if call(&agent, "GET", "/api/info", None).is_ok() {
            return Ok(agent);
        }
    }
    Err("The agent did not start within 90 seconds.".into())
}

/// Opens the agent's own terminal interface in a new console window (Start screen: Terminal).
pub fn open_terminal(
    root: &Path,
    pkg: &Package,
    model: &Model,
    data: &Path,
    folder: &Path,
) -> Result<(), String> {
    let stow = root.join("Stowaway");
    let bin = agent_bin(&stow).ok_or("The agent is missing on this USB.")?;
    let home = data.join("agent").join("home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    write_agent_config(&home, &agent_config(pkg, model))?;
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/c", "start", "Stowaway Agent", "/d"])
            .arg(folder)
            .arg(&bin);
        agent_env(&mut cmd, &home, &random_hex(16));
        cmd.spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let script = format!("cd '{}' && '{}'", folder.display(), bin.display());
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("osascript");
            c.args([
                "-e",
                &format!(
                    "tell application \"Terminal\" to do script \"{}\"",
                    script.replace('"', "\\\"")
                ),
            ]);
            c
        } else {
            let mut c = Command::new("x-terminal-emulator");
            c.args(["-e", "sh", "-c", &script]);
            c
        };
        agent_env(&mut cmd, &home, &random_hex(16));
        cmd.spawn()
            .map_err(|e| format!("Could not open a terminal: {e}"))?;
    }
    Ok(())
}

/// One HTTP call to the agent server (HTTP Basic, user `opencode`).
pub fn call(
    agent: &Agent,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    use base64::Engine;
    let auth =
        base64::engine::general_purpose::STANDARD.encode(format!("opencode:{}", agent.password));
    let url = format!("http://127.0.0.1:{}{}", agent.port, path);
    let req = ureq::request(method, &url)
        .set("Authorization", &format!("Basic {auth}"))
        .timeout(Duration::from_secs(60));
    let resp = match body {
        Some(b) => req.send_json(b.clone()),
        None => req.call(),
    };
    match resp {
        Ok(r) => {
            let text = r.into_string().map_err(|e| e.to_string())?;
            if text.trim().is_empty() {
                Ok(Value::Null)
            } else {
                serde_json::from_str(&text).or(Ok(Value::String(text)))
            }
        }
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            Err(format!(
                "Agent answered {code}: {}",
                text.chars().take(300).collect::<String>()
            ))
        }
        Err(e) => Err(format!("Agent not reachable: {e}")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn layers() {
        assert_eq!(super::gpu_layers(false, "All"), "0");
        assert_eq!(super::gpu_layers(true, "Auto"), "auto");
        assert_eq!(super::gpu_layers(true, "All"), "all");
        assert_eq!(super::gpu_layers(true, "24"), "24");
        assert_eq!(super::gpu_layers(true, "None (CPU only)"), "auto");
    }

    #[test]
    fn devices() {
        let list = "ggml_cuda_init: found 1 CUDA devices\nAvailable devices:\n  CUDA0: NVIDIA GeForce RTX 3060 (12287 MiB, 11000 MiB free)\n";
        assert!(super::has_device(list, "CUDA"));
        assert!(!super::has_device(list, "Vulkan"));
        assert!(!super::has_device("Available devices:\n", "CUDA"));
        assert!(super::has_device(
            "Available devices:\n  Vulkan0: AMD Radeon Graphics (4096 MiB, 3000 MiB free)",
            "Vulkan"
        ));
        assert!(super::has_device(
            "Available devices:\n  MTL0: Apple M2 (10922 MiB, 10922 MiB free)",
            "Metal"
        ));
    }
}
