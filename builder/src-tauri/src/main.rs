// Stowaway Builder: prepares a USB stick with a local AI model, llama.cpp and an offline agent.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod drives;
mod fetch;
mod maintain;
mod model;
mod package;
mod releases;
mod templates;
mod util;
mod webui;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Emitter, Manager, State};
use util::Res;

#[derive(Default)]
struct AppState {
    cancel: Arc<AtomicBool>,
    busy: Arc<AtomicBool>,
}

#[tauri::command]
async fn list_drives() -> Res<Vec<drives::Drive>> {
    tauri::async_runtime::spawn_blocking(drives::list)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hf_search(query: String) -> Res<Vec<model::RepoHit>> {
    tauri::async_runtime::spawn_blocking(move || model::search(&query))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hf_files(repo: String) -> Res<model::ModelInfo> {
    tauri::async_runtime::spawn_blocking(move || model::repo_files(&repo))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn local_model(path: String) -> Res<model::ModelInfo> {
    tauri::async_runtime::spawn_blocking(move || model::local_info(&path))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Packages {
    llama: Vec<releases::Asset>,
    agent: Option<releases::Asset>,
}

/// Real download sizes for the capacity summary.
#[tauri::command]
async fn packages(target: String, accel: String, mode: String, build: String) -> Res<Packages> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(Packages {
            llama: releases::llama(&target, &accel, &build)?,
            agent: if mode == "agent" {
                Some(releases::agent(&target)?)
            } else {
                None
            },
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn prepare(app: tauri::AppHandle, state: State<AppState>, job: package::Job) -> Res<()> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("A USB is already being prepared.".into());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let cancel = state.cancel.clone();
    let busy = state.busy.clone();
    let res_dir = app.path().resource_dir().ok();
    std::thread::spawn(move || {
        let emit = |s: package::Step| {
            let _ = app.emit("prep", s);
        };
        let result = package::run(&job, res_dir, &cancel, &emit);
        busy.store(false, Ordering::SeqCst);
        match result {
            Ok(o) => {
                let _ = app.emit("prep-done", o);
            }
            Err(e) => {
                let _ = app.emit("prep-error", e);
            }
        }
    });
    Ok(())
}

/// What is already on a drive: a Stowaway package, its versions, and what is newer.
#[tauri::command]
async fn inspect_usb(
    app: tauri::AppHandle,
    letter: String,
    online: bool,
) -> Res<maintain::Existing> {
    let res = app.path().resource_dir().ok();
    tauri::async_runtime::spawn_blocking(move || {
        // Only a drive the builder lists (a drive letter, or a USB drive's mount point).
        let l = if cfg!(windows) {
            letter.chars().filter(|c| c.is_ascii_alphabetic()).take(1).collect()
        } else {
            drives::list()?
                .into_iter()
                .find(|d| d.letter == letter)
                .map(|d| d.letter)
                .ok_or("The drive is no longer connected.")?
        };
        Ok(maintain::inspect(&l, res, online))
    })
        .await
        .map_err(|e| e.to_string())?
}

/// Check, repair and update an existing Stowaway USB. Same events as `prepare`.
#[tauri::command]
fn maintain(app: tauri::AppHandle, state: State<AppState>, job: maintain::MaintainJob) -> Res<()> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("A USB is already being prepared.".into());
    }
    state.cancel.store(false, Ordering::SeqCst);
    let cancel = state.cancel.clone();
    let busy = state.busy.clone();
    let res_dir = app.path().resource_dir().ok();
    std::thread::spawn(move || {
        let emit = |s: package::Step| {
            let _ = app.emit("prep", s);
        };
        let result = maintain::run(&job, res_dir, &cancel, &emit);
        busy.store(false, Ordering::SeqCst);
        match result {
            Ok(o) => {
                let _ = app.emit("maint-done", o);
            }
            Err(e) => {
                let _ = app.emit("prep-error", e);
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn cancel(state: State<AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn open_path(path: String) -> Res<()> {
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn eject(letter: String) -> Res<()> {
    tauri::async_runtime::spawn_blocking(move || drives::eject(&letter))
        .await
        .map_err(|e| e.to_string())?
}

/// The system this builder runs on (the default target).
#[tauri::command]
fn own_target() -> &'static str {
    releases::own_target()
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_drives,
            own_target,
            hf_search,
            hf_files,
            local_model,
            packages,
            prepare,
            inspect_usb,
            maintain,
            cancel,
            open_path,
            eject
        ])
        .run(tauri::generate_context!())
        .expect("error while running Stowaway Builder");
}

#[cfg(test)]
mod online {
    // Real network / hardware checks: cargo test -p stowaway-builder -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_sources() {
        let hits = crate::model::search("qwen3.5 4b").unwrap();
        println!("search: {} hits, first {}", hits.len(), hits[0].id);
        let info = crate::model::repo_files("unsloth/Qwen3.5-4B-GGUF").unwrap();
        println!(
            "repo: tools={} base={} files={} license={:?}",
            info.tools,
            info.base,
            info.files.len(),
            info.license
        );
        assert!(info.tools && !info.files.is_empty());
        for b in ["latest", "tested"] {
            let l = crate::releases::llama("windows-x64", "auto", b).unwrap();
            println!(
                "llama {b}: {:?}",
                l.iter().map(|a| (&a.name, a.size)).collect::<Vec<_>>()
            );
        }
        for t in crate::releases::TARGETS {
            let l = crate::releases::llama(t, "cpu", "latest").unwrap();
            let a = crate::releases::agent(t).unwrap();
            println!("{t}: {} + {}", l[0].name, a.name);
        }
        println!("drives: {:?}", crate::drives::list().unwrap());
        let p = "D:/AI-USB/models/qwen3.5-4b.gguf";
        if std::path::Path::new(p).exists() {
            let m = crate::model::local_info(p).unwrap();
            println!(
                "local: {:?} arch={:?} ctx={:?} tools={} lic={:?}",
                m.name, m.architecture, m.context_length, m.tools, m.license
            );
        }
    }
}

#[cfg(test)]
mod e2e {
    // Writes a real package to the USB drive D: (no format). cargo test -p stowaway-builder e2e -- --ignored --nocapture
    // STOWAWAY_E2E_MODE=chat STOWAWAY_E2E_UI=openwebui prepares chat mode with Open WebUI.
    #[test]
    #[ignore]
    fn prepare_d() {
        let drive = crate::drives::list()
            .unwrap()
            .into_iter()
            .find(|d| d.letter == "D")
            .expect("USB D: missing");
        let job: crate::package::Job = serde_json::from_value(serde_json::json!({
            "drive": drive, "format": false, "label": "STOWAWAY", "target": "windows-x64", "accel": "auto",
            "mode": std::env::var("STOWAWAY_E2E_MODE").unwrap_or_else(|_| "agent".into()),
            "chatUi": std::env::var("STOWAWAY_E2E_UI").unwrap_or_else(|_| "standard".into()),
            "startScreen": "app", "sessionLogs": "usb", "permEdit": "ask", "permShell": "ask",
            "permWeb": "ask", "ctx": 16384, "ngl": "Auto", "port": 18080, "onlyUsbModel": false, "llamaBuild": "latest",
            "hfToken": null,
            "models": [
                { "source": "local", "repo": null, "revision": null, "file": "C:/Users/Januam/Desktop/qwen3.5-4b.gguf",
                  "size": std::fs::metadata("C:/Users/Januam/Desktop/qwen3.5-4b.gguf").unwrap().len(), "sha256": null,
                  "name": "Qwen3.5 4B", "license": "apache-2.0", "tools": true },
                { "source": "local", "repo": null, "revision": null, "file": "C:/Users/Januam/Downloads/qwen2.5-0.5b-instruct-q2_k.gguf",
                  "size": std::fs::metadata("C:/Users/Januam/Downloads/qwen2.5-0.5b-instruct-q2_k.gguf").unwrap().len(), "sha256": null,
                  "name": "Qwen2.5 0.5B Instruct", "license": "apache-2.0", "tools": true }]
        })).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let last = std::sync::Mutex::new(String::new());
        let emit = |s: crate::package::Step| {
            let mut l = last.lock().unwrap();
            if *l != s.label || s.done == s.total {
                println!("[{:>4}s] {} {}/{}", 0, s.label, s.done, s.total);
                *l = s.label.clone();
            }
        };
        let res = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release");
        let out = crate::package::run(&job, Some(res), &cancel, &emit).unwrap();
        println!("{out:?}");
    }
}

#[cfg(test)]
mod e2e_maintain {
    // Damages the package on USB D:, repairs it, then checks it is whole.
    // cargo test -p stowaway-builder e2e_maintain -- --ignored --nocapture
    #[test]
    #[ignore]
    fn repair_d() {
        let drive = crate::drives::list()
            .unwrap()
            .into_iter()
            .find(|d| d.letter == "D")
            .expect("USB D: missing");
        let res = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/release");
        let before = crate::maintain::inspect("D", Some(res.clone()), true);
        println!("{before:#?}");
        let rt = std::path::Path::new("D:/Stowaway/runtime/windows-x64");
        let _ = std::fs::remove_file(rt.join("cpu/ggml-base.dll"));
        let _ = std::fs::remove_file("D:/Stowaway/start-windows.bat");
        let v = rt.join("vulkan/ggml-base.dll");
        let mut b = std::fs::read(&v).unwrap();
        b[5000] ^= 0xFF;
        std::fs::write(&v, b).unwrap();

        let job = |update_app: bool| crate::maintain::MaintainJob {
            drive: drive.clone(),
            check_model: false,
            update_llama: false,
            update_agent: false,
            update_app,
            llama_build: "latest".into(),
            hf_token: None,
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let last = std::sync::Mutex::new(String::new());
        let emit = |s: crate::package::Step| {
            let mut l = last.lock().unwrap();
            if *l != s.label {
                println!("  {} ", s.label);
                *l = s.label.clone();
            }
        };
        let out = crate::maintain::run(&job(true), Some(res.clone()), &cancel, &emit).unwrap();
        println!("{out:#?}");
        assert!(out.damaged.iter().any(|d| d.ends_with("cpu/ggml-base.dll")));
        assert!(out
            .damaged
            .iter()
            .any(|d| d.ends_with("vulkan/ggml-base.dll")));
        assert!(std::path::Path::new("D:/Stowaway/start-windows.bat").is_file());

        let again = crate::maintain::run(&job(false), Some(res), &cancel, &emit).unwrap();
        println!("{again:#?}");
        assert!(
            again.damaged.is_empty(),
            "still damaged: {:?}",
            again.damaged
        );
        assert!(again.done.is_empty());
    }
}
