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
        use std::os::unix::fs::PermissionsExt;
        let probe = dir.join("llama-server");
        let ok = Command::new(&probe).arg("--version").output().map(|o| o.status.success()).unwrap_or(false);
        if ok {
            return Ok(dir.to_path_buf());
        }
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .ok_or("No cache folder on this computer.")?;
        let dest = base.join("stowaway").join(format!("runtime-{tag}-{}", dir.file_name().unwrap_or_default().to_string_lossy()));
        if !dest.join("llama-server").is_file() {
            std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
            for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
                if e.path().is_file() {
                    std::fs::copy(e.path(), dest.join(e.file_name())).map_err(|e| e.to_string())?;
                }
            }
        }
        for e in std::fs::read_dir(&dest).map_err(|e| e.to_string())?.flatten() {
            let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&dest).output();
        }
        Ok(dest)
    }
    #[cfg(not(unix))]
    {
        let _ = tag;
        Ok(dir.to_path_buf())
    }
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

/// Starts llama-server and waits until the model is loaded. `progress(label)` reports what is happening.
pub fn start_model(
    root: &Path,
    pkg: &Package,
    procs: &Procs,
    logs: &Path,
    progress: &dyn Fn(&str),
) -> Result<Model, String> {
    let stow = root.join("Stowaway");
    let entry = pkg.models.first().ok_or("This USB has no model.")?;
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
    let mut backends: Vec<&str> = vec![];
    if rt.join("vulkan").is_dir() && pkg.server.ngl != "None (CPU only)" {
        backends.push("vulkan");
    }
    if rt.join("cpu").is_dir() {
        backends.push("cpu");
    } else if rt.join(exe("llama-server")).is_file() {
        backends.push("");
    }
    if backends.is_empty() {
        return Err("The llama.cpp files are missing on this USB.".into());
    }

    let key = random_hex(24);
    let id = Path::new(&entry.file)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase().replace(' ', "-"))
        .unwrap_or_else(|| "model".into());
    let mut last_err = String::new();
    for (i, backend) in backends.iter().enumerate() {
        let dir = if backend.is_empty() { rt.clone() } else { rt.join(backend) };
        let dir = runnable_dir(&dir, &pkg.llamacpp)?;
        let port = free_port(pkg.server.port);
        let gpu = *backend == "vulkan";
        let ngl = if !gpu { "0".to_string() } else if pkg.server.ngl == "Auto" || pkg.server.ngl == "All" || pkg.server.ngl.is_empty() { "999".into() } else { pkg.server.ngl.clone() };
        let log = std::fs::File::create(logs.join(format!("llama-{}.log", if backend.is_empty() { "cpu" } else { backend })))
            .map_err(|e| format!("Could not write logs: {e}"))?;
        let mut cmd = Command::new(dir.join(exe("llama-server")));
        cmd.arg("-m").arg(&model_path)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-c", &pkg.server.ctx.to_string(), "-ngl", &ngl])
            .args(["--jinja", "--api-key", &key, "--alias", &id])
            .current_dir(&dir)
            .env("LD_LIBRARY_PATH", &dir)
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
        progress(if gpu { "Starting the model on the graphics card…" } else { "Starting the model on the processor…" });
        procs.spawn("llama", cmd)?;
        let t0 = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(700));
            if let Some(code) = procs.exited("llama") {
                procs.kill("llama");
                last_err = format!("llama.cpp stopped (code {code}).");
                break;
            }
            match health(port, &key) {
                Some(200) => {
                    return Ok(Model {
                        port,
                        key,
                        backend: if gpu { "GPU (Vulkan)".into() } else { "CPU".into() },
                        id,
                        name: entry.name.clone(),
                    })
                }
                Some(503) | None => {
                    let s = t0.elapsed().as_secs();
                    progress(&format!("Loading the model from the USB… {}:{:02}", s / 60, s % 60));
                }
                Some(_) => {}
            }
            if t0.elapsed() > Duration::from_secs(20 * 60) {
                procs.kill("llama");
                return Err("The model did not finish loading in 20 minutes.".into());
            }
        }
        if i + 1 < backends.len() {
            progress("The graphics card could not run the model. Trying the processor…");
        }
    }
    Err(format!("The model could not start. {last_err} See Stowaway/logs for details."))
}

fn agent_bin(stow: &Path) -> Option<PathBuf> {
    let dir = stow.join("agent").join(crate::usb::this_target());
    ["stowaway-agent", "opencode"].iter().map(|n| dir.join(exe(n))).find(|p| p.is_file())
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
    let me = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok())?;
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).ok()?;
    #[cfg(windows)]
    {
        let body = format!("@echo off\r\n\"{}\" make-doc %*\r\n", me.display());
        std::fs::write(bin.join("stowaway-doc.cmd"), body).ok()?;
        // The agent's shell is often Git Bash, which does not run `.cmd` files by bare name.
        let unix_path = me.display().to_string().replace('\\', "/");
        std::fs::write(bin.join("stowaway-doc"), format!("#!/bin/sh\nexec \"{unix_path}\" make-doc \"$@\"\n")).ok()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let f = bin.join("stowaway-doc");
        std::fs::write(&f, format!("#!/bin/sh\nexec \"{}\" make-doc \"$@\"\n", me.display())).ok()?;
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
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not write agent settings: {e}"))?;
        std::fs::write(dir.join("opencode.json"), serde_json::to_string_pretty(cfg).unwrap())
            .map_err(|e| format!("Could not write agent settings: {e}"))?;
        std::fs::write(dir.join("AGENTS.md"), AGENT_GUIDE).map_err(|e| format!("Could not write agent settings: {e}"))?;
    }
    Ok(())
}

pub fn start_agent(root: &Path, pkg: &Package, model: &Model, data: &Path, procs: &Procs, logs: &Path) -> Result<Agent, String> {
    let stow = root.join("Stowaway");
    let bin = agent_bin(&stow).ok_or("The agent is missing on this USB. Prepare it again in Agent mode.")?;
    let bin = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ok = Command::new(&bin).arg("--version").output().map(|o| o.status.success()).unwrap_or(false);
            if ok {
                bin
            } else {
                let cache = std::env::var_os("HOME").map(PathBuf::from).ok_or("No home folder.")?.join(".cache/stowaway");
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
    std::fs::create_dir_all(&home).map_err(|e| format!("Could not create the agent folder: {e}"))?;
    write_agent_config(&home, &agent_config(pkg, model))?;
    let password = random_hex(24);
    let port = free_port(pkg.server.port.saturating_add(16));
    let log = std::fs::File::create(logs.join("agent.log")).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&bin);
    cmd.args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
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
            return Err("The agent stopped right after starting. See Stowaway/logs/agent.log.".into());
        }
        if call(&agent, "GET", "/api/info", None).is_ok() {
            return Ok(agent);
        }
    }
    Err("The agent did not start within 90 seconds.".into())
}

/// Opens the agent's own terminal interface in a new console window (Start screen: Terminal).
pub fn open_terminal(root: &Path, pkg: &Package, model: &Model, data: &Path, folder: &Path) -> Result<(), String> {
    let stow = root.join("Stowaway");
    let bin = agent_bin(&stow).ok_or("The agent is missing on this USB.")?;
    let home = data.join("agent").join("home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    write_agent_config(&home, &agent_config(pkg, model))?;
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/c", "start", "Stowaway Agent", "/d"]).arg(folder).arg(&bin);
        agent_env(&mut cmd, &home, &random_hex(16));
        cmd.spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let script = format!("cd '{}' && '{}'", folder.display(), bin.display());
        let mut cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("osascript");
            c.args(["-e", &format!("tell application \"Terminal\" to do script \"{}\"", script.replace('"', "\\\""))]);
            c
        } else {
            let mut c = Command::new("x-terminal-emulator");
            c.args(["-e", "sh", "-c", &script]);
            c
        };
        agent_env(&mut cmd, &home, &random_hex(16));
        cmd.spawn().map_err(|e| format!("Could not open a terminal: {e}"))?;
    }
    Ok(())
}

/// One HTTP call to the agent server (HTTP Basic, user `opencode`).
pub fn call(agent: &Agent, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    use base64::Engine;
    let auth = base64::engine::general_purpose::STANDARD.encode(format!("opencode:{}", agent.password));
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
            Err(format!("Agent answered {code}: {}", text.chars().take(300).collect::<String>()))
        }
        Err(e) => Err(format!("Agent not reachable: {e}")),
    }
}
