// Stowaway: the program on the USB stick. Starts the model and the agent, shows the agent, chat and a browser.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attach;
mod docs;
mod procs;
mod runtime;
mod usb;
mod webui;

use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::webview::WebviewBuilder;
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl};

struct Core {
    root: Option<PathBuf>,
    pkg: Option<usb::Package>,
    temp: PathBuf,
    procs: procs::Procs,
    model: Mutex<Option<runtime::Model>>,
    agent: Mutex<Option<runtime::Agent>>,
    /// Open WebUI's port, when the USB uses it for chat.
    webui: Mutex<Option<u16>>,
    booted: Mutex<bool>,
    /// Light / dark / system, as chosen in Stowaway (the chat page follows it).
    theme: Mutex<String>,
}
type S<'a> = State<'a, Arc<Core>>;

fn data_dir(core: &Core) -> PathBuf {
    match (&core.root, &core.pkg) {
        (Some(r), Some(p)) => runtime::data_dir(r, p, &core.temp),
        _ => core.temp.clone(),
    }
}

fn webview_dir(core: &Core) -> PathBuf {
    data_dir(core).join("webview")
}

#[tauri::command]
fn info(core: S) -> Value {
    let free_mem = sysinfo::System::new()
        .map(|mut s| {
            s.refresh_memory();
            s.available_memory()
        })
        .unwrap_or(0);
    let settings = core
        .root
        .as_ref()
        .map(|r| usb::load_settings(r))
        .unwrap_or_else(|| json!({}));
    let err = match (&core.root, &core.pkg) {
        (None, _) if usb::unfinished() => Some("This USB is not ready yet: Stowaway Builder is still preparing it, or preparing stopped before the end. Wait until the builder says it is ready, or prepare the USB again.".to_string()),
        (None, _) => Some("Stowaway can't find its files. Start it from the top of the prepared USB drive (next to the Stowaway folder).".to_string()),
        (Some(r), None) => usb::read_package(r).err(),
        _ => None,
    };
    json!({
        "root": core.root,
        "package": core.pkg,
        "error": err,
        "target": usb::this_target(),
        "freeMemory": free_mem,
        "settings": settings,
    })
}

/// Which model to start: the one asked for, else the one used last time, else the default.
fn pick_model(core: &Core, asked: Option<usize>) -> usize {
    let Some(pkg) = &core.pkg else { return 0 };
    if let Some(i) = asked.filter(|i| *i < pkg.models.len()) {
        return i;
    }
    let last = core
        .root
        .as_ref()
        .map(|r| usb::load_settings(r))
        .and_then(|s| s["model"].as_str().map(String::from));
    if let Some(i) = last.and_then(|f| pkg.models.iter().position(|m| m.file == f)) {
        return i;
    }
    pkg.models.iter().position(|m| m.default).unwrap_or(0)
}

/// Starts the model (and the agent in Agent mode, or Open WebUI) once; progress arrives as
/// `status` events. `model` is the index of the model to start (several can be on one USB).
#[tauri::command]
fn boot(app: tauri::AppHandle, core: S, model: Option<usize>) -> Result<(), String> {
    {
        let mut b = core.booted.lock().unwrap();
        if *b {
            return Ok(());
        }
        *b = true;
    }
    let index = pick_model(&core, model);
    let core = core.inner().clone();
    std::thread::spawn(move || start_all(app, core, index));
    Ok(())
}

/// Stops the model (and the agent or Open WebUI) and starts another model.
#[tauri::command]
fn switch_model(app: tauri::AppHandle, core: S, model: usize) -> Result<(), String> {
    let n = core.pkg.as_ref().map(|p| p.models.len()).unwrap_or(0);
    if model >= n {
        return Err("No such model on this USB.".into());
    }
    core.procs.kill_all();
    *core.model.lock().unwrap() = None;
    *core.agent.lock().unwrap() = None;
    *core.webui.lock().unwrap() = None;
    // The chat page belongs to the old model's server: it is made again for the new one.
    if let Some(wv) = app.get_webview("chat") {
        let _ = wv.close();
    }
    *core.booted.lock().unwrap() = true;
    let core = core.inner().clone();
    std::thread::spawn(move || start_all(app, core, model));
    Ok(())
}

fn start_all(app: tauri::AppHandle, core: Arc<Core>, index: usize) {
    let emit = |phase: &str, text: &str| {
        let _ = app.emit("status", json!({ "phase": phase, "text": text }));
    };
    let (Some(root), Some(pkg)) = (core.root.clone(), core.pkg.clone()) else {
        emit("error", "No package.");
        return;
    };
    let logs = root.join("Stowaway").join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let model = match runtime::start_model(&root, &pkg, index, &core.procs, &logs, &|t| {
        emit("model", t)
    }) {
        Ok(m) => m,
        Err(e) => {
            emit("error", &e);
            return;
        }
    };
    if let Some(entry) = pkg.models.get(index) {
        let mut s = usb::load_settings(&root);
        s["model"] = json!(entry.file);
        usb::save_settings(&root, &s);
    }
    let summary =
        json!({ "backend": model.backend, "name": model.name, "port": model.port, "index": index });
    *core.model.lock().unwrap() = Some(model);
    let _ = app.emit("model-ready", summary);
    let data = data_dir(&core);
    if pkg.mode == "agent" {
        emit("agent", "Starting the agent…");
        let started = {
            let m = core.model.lock().unwrap();
            runtime::start_agent(&root, &pkg, m.as_ref().unwrap(), &data, &core.procs, &logs)
        };
        match started {
            Ok(a) => {
                *core.agent.lock().unwrap() = Some(a);
                emit("ready", "Agent ready");
            }
            Err(e) => emit("error", &e),
        }
    } else if pkg.chat_ui == "openwebui" {
        let started = {
            let m = core.model.lock().unwrap();
            webui::start(
                &root,
                &pkg,
                m.as_ref().unwrap(),
                &data,
                &core.procs,
                &logs,
                &|t| emit("webui", t),
            )
        };
        match started {
            Ok(w) => {
                *core.webui.lock().unwrap() = Some(w.port);
                emit("ready", "Open WebUI ready");
            }
            Err(e) => emit("error", &e),
        }
    } else {
        emit("ready", "Model ready");
    }
}

/// Bridge to the agent's HTTP API (keeps the password out of the page).
#[tauri::command]
async fn agent(
    core: S<'_>,
    method: String,
    path: String,
    body: Option<Value>,
) -> Result<Value, String> {
    if !path.starts_with("/api/") {
        return Err("Not an agent path.".into());
    }
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let a = core.agent.lock().unwrap();
        let a = a.as_ref().ok_or("The agent is not running yet.")?;
        runtime::call(a, &method, &path, body.as_ref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn remember_folder(core: S, path: String) {
    if let Some(root) = &core.root {
        let mut s = usb::load_settings(root);
        let mut recent: Vec<String> = s["recent"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        recent.retain(|p| p != &path);
        recent.insert(0, path);
        recent.truncate(6);
        s["recent"] = json!(recent);
        usb::save_settings(root, &s);
    }
}

#[tauri::command]
fn save_setting(core: S, key: String, value: Value) {
    if let Some(root) = &core.root {
        let mut s = usb::load_settings(root);
        s[key] = value;
        usb::save_settings(root, &s);
    }
}

#[tauri::command]
fn open_terminal(core: S, folder: String) -> Result<(), String> {
    let (Some(root), Some(pkg)) = (&core.root, &core.pkg) else {
        return Err("No package.".into());
    };
    let m = core.model.lock().unwrap();
    let m = m.as_ref().ok_or("The model is still loading.")?;
    runtime::open_terminal(
        root,
        pkg,
        m,
        &data_dir(&core),
        std::path::Path::new(&folder),
    )
}

/// Which developer tools this computer has (shown on the folder screen).
#[tauri::command]
async fn check_tools() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        let has = |c: &str, a: &str| {
            let mut cmd = std::process::Command::new(c);
            cmd.arg(a);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            cmd.output().map(|o| o.status.success()).unwrap_or(false)
        };
        let online = std::net::TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), std::time::Duration::from_secs(2)).is_ok();
        json!({ "git": has("git", "--version"), "node": has("node", "--version"), "python": has("python", "--version") || has("python3", "--version"), "online": online })
    })
    .await
    .unwrap_or(json!({}))
}

// ---------- embedded web views (browser and chat) ----------

#[derive(serde::Deserialize)]
struct Bounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn place(wv: &tauri::Webview, b: &Bounds) {
    let _ = wv.set_position(LogicalPosition::new(b.x, b.y));
    let _ = wv.set_size(LogicalSize::new(b.w.max(1.0), b.h.max(1.0)));
    let _ = wv.show();
}

// Must be async: creating a webview from a synchronous command deadlocks on Windows
// (the command runs on the main thread, which add_child waits for).
#[tauri::command]
async fn view_show(
    app: tauri::AppHandle,
    core: S<'_>,
    which: String,
    url: Option<String>,
    b: Bounds,
) -> Result<(), String> {
    if let Some(wv) = app.get_webview(&which) {
        if let Some(u) = url {
            let parsed: tauri::Url = u.parse().map_err(|_| "Not a web address.")?;
            let _ = wv.navigate(parsed);
        }
        place(&wv, &b);
        return Ok(());
    }
    let window = app.get_window("main").ok_or("No window.")?;
    let (start, init) = match which.as_str() {
        "chat" if core.webui.lock().unwrap().is_some() => {
            let port = core.webui.lock().unwrap().unwrap_or(0);
            (format!("http://127.0.0.1:{port}"), None)
        }
        "chat" => {
            let m = core.model.lock().unwrap();
            let m = m.as_ref().ok_or("The model is still loading.")?;
            let origin = format!("http://127.0.0.1:{}", m.port);
            // The chat page gets the session key; requests to its own origin carry it.
            let script = format!(
                r#"(()=>{{if(location.origin!=={o:?})return;const K={k:?};const f=window.fetch;window.fetch=(i,o={{}})=>{{try{{const u=new URL(typeof i==="string"?i:i.url,location.href);if(u.origin===location.origin){{o=Object.assign({{}},o);const h=new Headers(o.headers||(typeof i!=="string"?i.headers:undefined));h.set("Authorization","Bearer "+K);o.headers=h;}}}}catch(e){{}}return f(i,o)}};}})();"#,
                o = origin,
                k = m.key
            );
            (origin, Some(script))
        }
        _ => (
            url.unwrap_or_else(|| "https://duckduckgo.com/".into()),
            None,
        ),
    };
    let parsed: tauri::Url = start.parse().map_err(|_| "Not a web address.")?;
    let label = which.clone();
    let handle = app.clone();
    let mut builder = WebviewBuilder::new(&which, WebviewUrl::External(parsed))
        .data_directory(webview_dir(&core))
        .on_page_load(move |wv, _| {
            let _ = handle.emit("view-url", json!({ "which": label, "url": wv.url().map(|u| u.to_string()).unwrap_or_default() }));
        });
    let (h2, l2) = (app.clone(), which.clone());
    builder = builder.on_document_title_changed(move |_, title| {
        let _ = h2.emit("view-title", json!({ "which": l2, "title": title }));
    });
    // Links that open a new window (target=_blank, window.open) open in a new Browser tab.
    let h3 = app.clone();
    builder = builder.on_new_window(move |url, _| {
        let _ = h3.emit("view-new-tab", json!({ "url": url.to_string() }));
        tauri::webview::NewWindowResponse::Deny
    });
    if core
        .pkg
        .as_ref()
        .map(|p| p.session_logs == "temp")
        .unwrap_or(false)
    {
        builder = builder.incognito(true);
    }
    if let Some(s) = init {
        builder = builder.initialization_script(&s);
    }
    if which == "chat" {
        // Before the chat page loads: its theme setting (Open WebUI and llama.cpp's page both read it).
        let mode = core.theme.lock().unwrap().clone();
        builder = builder.initialization_script(&theme_script(&mode, false));
    }
    window
        .add_child(
            builder,
            LogicalPosition::new(b.x, b.y),
            LogicalSize::new(b.w.max(1.0), b.h.max(1.0)),
        )
        .map_err(|e| format!("Could not open the page: {e}"))?;
    Ok(())
}

#[tauri::command]
fn view_hide(app: tauri::AppHandle, which: String) {
    if let Some(wv) = app.get_webview(&which) {
        let _ = wv.hide();
    }
}

/// Gives the keyboard back to Stowaway's own page (a newly opened web page takes it).
#[tauri::command]
fn focus_main(app: tauri::AppHandle) {
    if let Some(wv) = app.get_webview("main") {
        let _ = wv.set_focus();
    }
}

/// Script that gives the chat page Stowaway's theme. `now` also switches the open page at once.
fn theme_script(mode: &str, now: bool) -> String {
    let mode = match mode {
        "light" | "dark" => mode,
        _ => "system",
    };
    let apply = if now {
        "const d=M==='dark'||(M==='system'&&matchMedia('(prefers-color-scheme: dark)').matches);const c=document.documentElement.classList;c.toggle('dark',d);c.toggle('light',!d);"
    } else {
        ""
    };
    format!("(()=>{{const M={mode:?};try{{localStorage.setItem('theme',M);localStorage.setItem('mode-watcher-mode',M);}}catch(e){{}}{apply}}})();")
}

/// Stowaway's light/dark choice: the window (pages that follow the system theme see it) and the chat page.
#[tauri::command]
fn set_theme(app: tauri::AppHandle, core: S, mode: String) {
    *core.theme.lock().unwrap() = mode.clone();
    if let Some(w) = app.get_window("main") {
        let _ = w.set_theme(match mode.as_str() {
            "light" => Some(tauri::Theme::Light),
            "dark" => Some(tauri::Theme::Dark),
            _ => None,
        });
    }
    if let Some(wv) = app.get_webview("chat") {
        let _ = wv.eval(theme_script(&mode, true));
    }
}

/// Closes a Browser tab's page.
#[tauri::command]
fn view_close(app: tauri::AppHandle, which: String) {
    if which == "chat" || which == "main" {
        return;
    }
    if let Some(wv) = app.get_webview(&which) {
        let _ = wv.close();
    }
}

#[tauri::command]
fn view_nav(app: tauri::AppHandle, which: String, action: String) {
    if let Some(wv) = app.get_webview(&which) {
        let js = match action.as_str() {
            "back" => "history.back()",
            "forward" => "history.forward()",
            _ => "location.reload()",
        };
        let _ = wv.eval(js);
    }
}

/// Opens a file the agent made. Pages, PDFs and pictures open in the Browser tab (the answer is
/// its file:// address); anything else opens in the computer's own program for it.
#[tauri::command]
fn open_file(folder: String, path: String) -> Result<Option<String>, String> {
    let base = std::path::Path::new(&folder);
    let p = std::path::Path::new(&path);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    let full = full
        .canonicalize()
        .map_err(|_| format!("{path} is no longer there."))?;
    let ext = full
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if [
        "html", "htm", "pdf", "svg", "png", "jpg", "jpeg", "gif", "webp", "txt",
    ]
    .contains(&ext.as_str())
    {
        // canonicalize gives \\?\C:\... on Windows; file URLs want the plain form.
        let plain = full
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        let url = tauri::Url::from_file_path(&plain)
            .map_err(|_| "Could not open the file.".to_string())?;
        return Ok(Some(url.to_string()));
    }
    #[cfg(windows)]
    let r = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer")
            .arg(&full)
            .creation_flags(0x0800_0000)
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(&full).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(&full).spawn();
    r.map(|_| None)
        .map_err(|e| format!("Could not open the file: {e}"))
}

/// Text of files the user attached to a task (PDF, Word, plain text).
#[tauri::command]
async fn read_attachment(path: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || attach::read(&path))
        .await
        .map_err(|e| e.to_string())?
}

/// Text of the page open in the browser, fetched again here (the page itself has no access to Stowaway).
#[tauri::command]
async fn page_text(app: tauri::AppHandle, which: Option<String>) -> Result<Value, String> {
    let url = app
        .get_webview(which.as_deref().unwrap_or("browser"))
        .and_then(|w| w.url().ok())
        .ok_or("No page is open.")?;
    let u = url.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let html = ureq::get(&u)
            .timeout(std::time::Duration::from_secs(20))
            .call()
            .map_err(|e| format!("Could not read the page: {e}"))?
            .into_string()
            .map_err(|e| e.to_string())?;
        let (title, text) = html_to_text(&html);
        Ok(json!({ "url": u, "title": title, "text": text.chars().take(20000).collect::<String>() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn html_to_text(html: &str) -> (String, String) {
    let lower = html.to_lowercase();
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|s| {
            lower[s..]
                .find("</title>")
                .map(|e| html[s..s + e].trim().to_string())
        })
        .unwrap_or_default();
    let mut out = String::with_capacity(html.len() / 3);
    let mut i = 0;
    let bytes = html.as_bytes();
    let skip = [
        "script", "style", "noscript", "svg", "nav", "footer", "head",
    ];
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &lower[i + 1..];
            if let Some(tag) = skip.iter().find(|t| rest.starts_with(*t)) {
                let close = format!("</{tag}");
                if let Some(e) = lower[i..].find(&close) {
                    i += e + close.len();
                    i += lower[i..].find('>').map(|g| g + 1).unwrap_or(0);
                    continue;
                }
            }
            let block = [
                "p", "div", "br", "li", "h1", "h2", "h3", "h4", "tr", "section", "article",
            ]
            .iter()
            .any(|t| rest.starts_with(t) || rest.starts_with(&format!("/{t}")));
            match lower[i..].find('>') {
                Some(e) => i += e + 1,
                None => break,
            }
            if block {
                out.push('\n');
            }
            continue;
        }
        let next = lower[i..].find('<').map(|n| i + n).unwrap_or(bytes.len());
        out.push_str(&html[i..next]);
        i = next;
    }
    let text = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    (title, lines.join("\n"))
}

#[tauri::command]
fn quit(app: tauri::AppHandle, core: S) {
    core.procs.kill_all();
    app.exit(0);
}

fn main() {
    // `Stowaway make-doc in.md out.pdf`: the agent's document maker, no window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|a| a == "make-doc").unwrap_or(false) {
        std::process::exit(docs::cli(&args[1..]));
    }
    let root = usb::find_root();
    let pkg = root.as_ref().and_then(|r| usb::read_package(r).ok());
    let temp = std::env::temp_dir().join(format!("stowaway-{}", procs::random_hex(6)));
    let core = Arc::new(Core {
        root,
        pkg,
        temp,
        procs: procs::Procs::new(),
        model: Mutex::new(None),
        agent: Mutex::new(None),
        webui: Mutex::new(None),
        booted: Mutex::new(false),
        theme: Mutex::new("system".into()),
    });
    let for_exit = core.clone();
    tauri::Builder::default()
        // One Stowaway at a time: a second double-click brings the open window forward instead of
        // loading the model a second time (which would need twice the memory).
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(core.clone())
        .setup(move |app| {
            let window = tauri::window::WindowBuilder::new(app, "main")
                .title("Stowaway")
                .inner_size(1240.0, 820.0)
                .min_inner_size(900.0, 600.0)
                .center()
                .build()?;
            let size = window
                .inner_size()?
                .to_logical::<f64>(window.scale_factor()?);
            let mut main = WebviewBuilder::new("main", WebviewUrl::App("index.html".into()))
                .data_directory(webview_dir(&core))
                .auto_resize();
            if core
                .pkg
                .as_ref()
                .map(|p| p.session_logs == "temp")
                .unwrap_or(false)
            {
                main = main.incognito(true);
            }
            window.add_child(
                main,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(size.width, size.height),
            )?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            info,
            boot,
            switch_model,
            agent,
            remember_folder,
            save_setting,
            open_terminal,
            check_tools,
            view_show,
            view_close,
            set_theme,
            focus_main,
            view_hide,
            view_nav,
            page_text,
            read_attachment,
            open_file,
            quit
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Stowaway")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                for_exit.procs.kill_all();
                let _ = std::fs::remove_dir_all(&for_exit.temp);
            }
        });
}

#[cfg(test)]
mod tests {
    #[test]
    fn page_text() {
        let (t, x) = super::html_to_text("<html><head><title>Hi</title><style>a{}</style></head><body><p>One &amp; two</p><script>x()</script><div>Three</div></body></html>");
        assert_eq!(t, "Hi");
        assert_eq!(x, "One & two\nThree");
    }
}
