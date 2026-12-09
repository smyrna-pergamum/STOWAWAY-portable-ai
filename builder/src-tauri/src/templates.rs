//! Files written to the USB next to the model: start scripts, README, autorun.inf, notices.
//!
//! The scripts are a fallback: they open the Stowaway program when it is there, otherwise they
//! start the model and open chat in the browser. `.bat` gets CRLF, `.sh`/`.command` LF (no BOM).

use crate::package::Job;

pub const LLAMA_LICENSE: &str = include_str!("../licenses/llama.cpp-LICENSE.txt");
pub const OPENCODE_LICENSE: &str = include_str!("../licenses/opencode-LICENSE.txt");
pub const ICON_ICO: &[u8] = include_bytes!("../icons/icon.ico");

pub fn start_bat(model: &str, job: &Job) -> String {
    let arch = if job.target == "windows-arm64" {
        "arm64"
    } else {
        "x64"
    };
    format!(
        r#"@echo off
rem Stowaway start script. Double-click Stowaway.exe on the USB instead; this is the fallback.
setlocal
cd /d "%~dp0"
if exist "..\Stowaway.exe" (
  start "" "..\Stowaway.exe"
  exit /b 0
)
set "PORT={port}"
set "RT=runtime\windows-{arch}\cpu"
if not exist "%RT%\llama-server.exe" (
  echo This USB has no llama.cpp package for Windows {arch}.
  pause
  exit /b 1
)
echo Starting the local model. The chat opens in your browser when it is ready.
echo Keep this window open. Close it to stop the model.
start "" /b powershell -NoProfile -WindowStyle Hidden -Command "for($i=0;$i -lt 900;$i++){{try{{Invoke-WebRequest -UseBasicParsing http://127.0.0.1:%PORT%/health | Out-Null; Start-Process http://127.0.0.1:%PORT%; break}}catch{{Start-Sleep 1}}}}"
"%RT%\llama-server.exe" -m "models\{model}" --host 127.0.0.1 --port %PORT% -c {ctx} -ngl 0 --jinja
if errorlevel 1 pause
"#,
        port = job.port,
        ctx = job.ctx,
    )
}

pub fn start_sh(model: &str, job: &Job, mac: bool) -> String {
    let open = if mac { "open" } else { "xdg-open" };
    let app = if mac {
        r#"xattr -dr com.apple.quarantine "$USB/Stowaway.app" "$STOW/runtime" "$STOW/agent" 2>/dev/null
if [ -d "$USB/Stowaway.app" ]; then
  open "$USB/Stowaway.app" --env STOWAWAY_ROOT="$USB" 2>/dev/null || open "$USB/Stowaway.app"
  exit 0
fi"#
    } else {
        r#"if [ -f "$USB/Stowaway.AppImage" ]; then
  "$USB/Stowaway.AppImage" --appimage-extract-and-run "$@"
  CODE=$?
  [ $CODE -ne 126 ] && exit $CODE
  echo "This USB does not allow programs to run from it. Copying Stowaway to $CACHE ..."
  mkdir -p "$CACHE" && cp "$USB/Stowaway.AppImage" "$CACHE/" && chmod +x "$CACHE/Stowaway.AppImage" &&
    exec "$CACHE/Stowaway.AppImage" --appimage-extract-and-run "$@"
  exit 1
fi"#
    };
    let os = if mac { "macos" } else { "linux" };
    format!(
        r#"#!/bin/sh
# Stowaway start script. Opens the Stowaway program; without it, chat opens in the browser.
cd "$(dirname "$0")" || exit 1
STOW="$(pwd)"
USB="$(dirname "$STOW")"
export STOWAWAY_ROOT="$USB"
CACHE="${{XDG_CACHE_HOME:-$HOME/.cache}}/stowaway"
{app}

case "$(uname -m)" in
  x86_64|amd64) A=x64 ;;
  aarch64|arm64) A=arm64 ;;
  *) echo "Unsupported CPU: $(uname -m)"; exit 1 ;;
esac
RT="$STOW/runtime/{os}-$A/cpu"
[ -d "$RT" ] || RT="$STOW/runtime/{os}-$A"
[ -d "$RT" ] || {{ echo "This USB was prepared for another system ({target})."; exit 1; }}
PORT={port}
if ! "$RT/llama-server" --version >/dev/null 2>&1; then
  printf "This USB does not allow programs to run from it. Copy the model runtime to %s? [y/N] " "$CACHE"
  read -r ANSWER
  case "$ANSWER" in y|Y|yes) ;; *) exit 1 ;; esac
  mkdir -p "$CACHE/runtime" && cp -R "$RT/." "$CACHE/runtime/" && chmod +x "$CACHE/runtime/"llama-* || exit 1
  RT="$CACHE/runtime"
fi
export LD_LIBRARY_PATH="$RT${{LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}}"
export DYLD_LIBRARY_PATH="$RT"
echo "Starting the local model. The chat opens in your browser when it is ready."
echo "Keep this window open. Press Ctrl+C to stop the model."
(
  i=0
  while [ $i -lt 900 ]; do
    if curl -fs "http://127.0.0.1:$PORT/health" >/dev/null 2>&1 || wget -qO- "http://127.0.0.1:$PORT/health" >/dev/null 2>&1; then
      {open} "http://127.0.0.1:$PORT" >/dev/null 2>&1; break
    fi
    i=$((i+1)); sleep 1
  done
) &
exec "$RT/llama-server" -m "$STOW/models/{model}" --host 127.0.0.1 --port $PORT -c {ctx} --jinja
"#,
        target = job.target,
        port = job.port,
        ctx = job.ctx,
    )
}

pub fn autorun(label: &str) -> String {
    let label = if label.trim().is_empty() {
        "STOWAWAY"
    } else {
        label.trim()
    };
    format!("[autorun]\nicon=Stowaway\\stowaway.ico\nlabel={label}\n")
}

pub fn readme(job: &Job, have_app: bool) -> String {
    let (prog, how) = match job.target.split('-').next().unwrap_or("") {
        "windows" => ("Stowaway.exe", "Double-click Stowaway.exe. If Windows SmartScreen warns about an unknown publisher, choose More info > Run anyway."),
        "macos" => ("Stowaway.app", "Open Stowaway.app. The first time, right-click it and choose Open: the app is not signed yet. If macOS still blocks it, run Stowaway/start-macos.command."),
        _ => ("Stowaway.AppImage", "Run Stowaway.AppImage (or Stowaway/start-linux.sh). If the USB is mounted without permission to run programs, the script offers to copy the program to ~/.cache/stowaway."),
    };
    let mode = if job.mode == "agent" {
        "Agent mode: pick a work folder when Stowaway starts. The agent can read your files; it asks before it changes files or runs commands (you can change this in the package settings)."
    } else if job.open_webui() {
        "Chat mode with Open WebUI: a private chat with the model on this USB. Open WebUI takes a minute or two to start."
    } else {
        "Chat mode: a private chat with the model on this USB."
    };
    let start = if have_app {
        format!("HOW TO START\n  {how}\n")
    } else {
        format!(
            "HOW TO START\n  The {prog} program is not on this USB yet. Double-click \"Start Stowaway\" at the top of the USB.\n  Chat opens in your browser.\n"
        )
    };
    format!(
        r#"STOWAWAY - portable AI on a USB stick
=====================================

{start}
WHAT IS ON THIS USB
  {model}
  Target:  {target}
  {mode}

  Everything runs on this computer. The model works without internet.
  Chats and agent sessions are stored {logs}.

GOOD TO KNOW
  - Keep the Stowaway folder as it is. Moving files breaks the package.
  - The first answer can take a few minutes on a computer without a graphics card.
  - Close Stowaway with "Stop and exit": it stops the model and the agent.
  - Prepared with Stowaway Builder {ver}. https://github.com/smyrna-pergamum/STOWAWAY-portable-ai
"#,
        model =
            if job.models.len() == 1 {
                format!("Model:   {}", job.models[0].name)
            } else {
                format!(
                "Models:  {} (starts by default), {}\n           Stowaway asks which one to start.",
                job.models[0].name,
                job.models[1..].iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
            )
            },
        target = job.target,
        logs = if job.session_logs == "usb" {
            "on this USB (Stowaway/data)"
        } else {
            "only while Stowaway runs (temporary session)"
        },
        ver = env!("CARGO_PKG_VERSION"),
    )
}

pub fn notice(job: &Job) -> String {
    let mut s = String::from(
        "Third-party software on this USB\n\nllama.cpp - MIT License - https://github.com/ggml-org/llama.cpp\n",
    );
    if job.mode == "agent" {
        s.push_str(
            "OpenCode (Agent mode engine) - MIT License - https://github.com/anomalyco/opencode\n",
        );
    }
    if job.open_webui() {
        s.push_str("Open WebUI (Chat interface) - Open WebUI License (BSD-3-Clause with a branding clause) - https://github.com/open-webui/open-webui\n");
        s.push_str("Python (python-build-standalone) - Python Software Foundation License - https://github.com/astral-sh/python-build-standalone\n");
        s.push_str("Open WebUI's Python packages keep their own licenses, in Stowaway/webui/<system>/openwebui.zip (site/*.dist-info).\n");
    }
    for m in &job.models {
        s.push_str(&format!(
            "\nModel: {}\nSource: {}\nLicense: {}\n",
            m.name,
            m.repo
                .as_deref()
                .map(|r| format!("https://huggingface.co/{r}"))
                .unwrap_or_else(|| "a file from the preparing computer".into()),
            m.license.as_deref().unwrap_or("not stated by the source"),
        ));
    }
    s.push_str(
        "\nEach model is covered by its own license. Read it before you use or share the model.\n",
    );
    s
}
