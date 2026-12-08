# Stowaway Builder — Design Document (v0.3)

> **v0.3 change:** There are two usage modes: **Agent mode** (main and default) and **Chat mode**.
> Agent mode uses the **OpenCode** coding agent in the background, but the name OpenCode does not appear in the UI;
> it only says "Agent mode" / "Chat mode". Details are in §11. The screen drawing in §1 is left over from v0.2;
> the current screen is `ui/index.html`.
>
> **The target system is single-choice:** each USB is prepared for a single target (operating system + architecture).
> Selecting multiple targets was removed because it would cause wrong launcher/runtime pairings and errors.

> **Purpose:** Prepare a GGUF model, chosen from Hugging Face or from the computer, on a USB stick together with the
> files needed to run it. The user plugs the USB into the target computer, clicks the launcher,
> and uses the model in the browser. No internet, Python or Ollama is needed.
>
> **Program language: English.** This document is in English; all text in the UI is written in English
> (see §1 and `ui/index.html`).
>
> Difference from v0.1: your specification and UI draft were taken as the basis; the technical
> details I proposed (llama.cpp release resolution, HF API, exFAT notes) were placed inside it.

---

## 1. Main screen

The layout of your draft is kept: three numbered steps on the left, the **On the USB** summary on the right, the status
bar and main button at the bottom. From my draft: architecture selection, chat history option, formatting warning.

```
┌ Stowaway Builder v0.1 ───────────────────────────────────────────────────────┐
│ Your AI, wherever you go.                         (✓ Ready for offline use) │
│ Pick a model, prepare your USB, run it anywhere.                           │
├──────────────────────────────────────────────┬─────────────────────────────┤
│ 01 TARGET DRIVE                              │ ON THE USB                  │
│ [ SanDisk Ultra USB 3.0 · E: · 64 GB ▾ ]     │   [ AI USB ]                │
│ ███░░░░░░░░░░░░░░  6.4 GB / 64 GB            │   start-windows.bat         │
│ 02 MODEL                                     │   start-linux.sh            │
│ [ Hugging Face | From computer ]             │   Prelude 9B · Q4_K_M       │
│ Model link [huggingface.co/…/prelude-base ]  │   llama.cpp · Windows x64   │
│ Prelude 9B  GGUF  [Q4_K_M · 5.8 GB ▾]        │   llama.cpp · Linux x64     │
│ ⚠ Base model: continues text instead of chat │ Model              5.8 GB   │
│ 03 RUN SETTINGS                              │ Runtime files      0.6 GB   │
│ Target system [Windows · x64 ▾]              │ Total approx.      6.4 GB   │
│ Acceleration [Auto ▾]   Interface [Standard▾]│ ⓘ Prepare once. Use offline.│
│ Chat history [Save on USB ▾] File sys [exFAT]│                             │
│ [ ] Format USB   Off: existing files kept    │                             │
├──────────────────────────────────────────────┴─────────────────────────────┤
│ ● Ready to prepare                    [Advanced settings] [Prepare USB →]  │
└────────────────────────────────────────────────────────────────────────────┘
```

| Field | Options (English name in the UI) |
|---|---|
| **Target drive** | Drive name, letter, capacity, free space; required-space bar |
| **Model source** | `Hugging Face` / `From computer` |
| **Model** | Repository link / search, or a local `.gguf` file |
| **Model file** | GGUF versions (quants) with their sizes |
| **Target system** | `Windows · x64`, `Windows · ARM64`, `Linux · x64`, `Linux · ARM64`, `macOS · Apple Silicon`, `macOS · Intel` — **single choice** |
| **Acceleration** | `Auto` / `CPU only` / `GPU (Vulkan, CUDA, Metal)` |
| **Interface** | `Standard chat` / `Open WebUI (advanced)` — the second is a later version |
| **Chat history** | `Save on USB` / `Temporary session` |
| **File system** | `exFAT` (recommended) |
| **Format USB** | Off: existing files are kept, a `Stowaway/` folder is added. On: wiped with exFAT |
| **Bottom bar** | Status, `Advanced settings`, `Prepare USB` |

The default action is to add the `Stowaway/` folder **without formatting**. Formatting is selected separately;
the final confirmation window shows the drive name, letter and capacity, and asks the user to
type the drive letter.

**Advanced settings** window: context length, port, GPU layer count, cluster size, volume
label, HF access token, pinning the llama.cpp version, cache folder.

## 2. Model selection

### 2.1 Hugging Face

| Task | Endpoint |
|---|---|
| Search | `GET https://huggingface.co/api/models?search={q}&filter=gguf&sort=downloads&limit=30` |
| Model info, license, gated | `GET https://huggingface.co/api/models/{repo}` → `cardData.license`, `gated`, `sha` (commit) |
| Files (size, SHA-256) | `GET https://huggingface.co/api/models/{repo}/tree/{sha}?recursive=true` → `.gguf`, `lfs.oid` |
| Download | `GET https://huggingface.co/{repo}/resolve/{sha}/{file}` (resume with `Range`) |

- A link can be pasted (`huggingface.co/org/repo`, `…/blob/main/x.gguf`) or a search can be made.
- Only GGUF files are listed: size, quant type, license.
- **Split GGUF** (`-00001-of-0000N.gguf`): all parts are selected together; the first part is given to llama-server.
- **Vision models**: `mmproj-*.gguf` is recommended and packaged together.
- **Base / Instruct**: the repository name, tags (`base`, `instruct`, `chat`) and the
  `tokenizer.chat_template` field in the GGUF are checked. If there is no chat template, a warning:
  *"Base model: continues text instead of chatting."*
- The download can be paused; if the connection drops, it resumes where it left off.
- The download is pinned to the repository **commit** (`sha`) and written to the package record → reproducible.
- For private/gated repositories, the access token is stored in Windows Credential Manager; it is not copied to the USB.

### 2.2 From computer

- A `.gguf` is selected; the first 4 bytes must be `GGUF`.
- Read from the header: architecture, parameter count, quant, context length, chat template.
- For a split model, missing parts are listed.
- For vision models, the `mmproj` file is requested separately.

## 3. Preparation flow

1. The USB and target systems are selected.
2. The space needed for the model + runtime packages is calculated (including the exFAT cluster overhead).
3. If needed, it is formatted with confirmation (separate privileged helper, §8).
4. The llama.cpp package suitable for the selected target is downloaded (from the cache, if present).
5. The model is downloaded (directly to the USB, as `.part`) or copied from local.
6. SHA-256 verification: HF `lfs.oid`, the `digest` in the GitHub asset.
7. Launchers, `config/package.json`, `KULLANIM.txt`, `licenses/` are written.
8. Package integrity check (each file is compared against the digest in the record).
9. Result screen: `Open folder` · `Test on this PC` · `Safely eject`.

Statuses are shown separately:
- **Verified** — the files were verified.
- **Tested** — actually run on this computer (only for the same system as the builder).

A half-finished package is never shown as "ready": `package.json` is written last, after all
verifications pass; if it is missing, the launcher says "incomplete package".

## 4. USB folder structure

```text
Stowaway/
├── start-windows.bat
├── start-linux.sh
├── start-macos.command
├── launcher/
│   ├── stowaway-launcher-windows-x64.exe
│   ├── stowaway-launcher-linux-x64
│   └── stowaway-launcher-macos-arm64
├── runtime/
│   ├── windows-x64/{cpu,vulkan,cuda}/
│   ├── linux-x64/{cpu,vulkan}/
│   └── macos-arm64/
├── models/
│   └── prelude-9b-Q4_K_M.gguf
├── config/
│   └── package.json
├── data/
│   ├── chats/          (browser profile goes here if Save on USB is selected)
│   └── cache/
├── logs/
├── licenses/           (llama.cpp MIT, model license, Open WebUI)
└── KULLANIM.txt        (because the program language is English: README.txt)
```

Only the files of the selected target are added. The USB contains a single target and its single launcher;
the tree above shows all possible folders.
When formatting is off, everything goes under `Stowaway/`; when on, it can also be placed in the root directory
(`Advanced settings`).

`config/package.json`:

```json
{
  "schema": 1,
  "created": "2026-12-08T10:00:00Z",
  "builder": "0.1.0",
  "llamacpp": "b6xxx",
  "target": "windows-x64",
  "acceleration": "auto",
  "interface": "standard",
  "chatHistory": "usb",
  "server": { "host": "127.0.0.1", "port": 18080, "ctx": 8192, "ngl": "auto" },
  "models": [{
    "file": "models/prelude-9b-Q4_K_M.gguf",
    "source": "hf", "repo": "openeurollm/prelude-base", "revision": "<commit sha>",
    "sha256": "…", "license": "…", "kind": "base", "default": true
  }],
  "files": { "runtime/windows-x64/cpu/llama-server.exe": "sha256:…" }
}
```

## 5. Launcher

The business logic does not live in scripts but in **a small Rust program** (`stowaway-launcher`). The scripts
are only thin shells that call the right launcher:

```bat
@echo off
setlocal
cd /d "%~dp0"
"launcher\stowaway-launcher-windows-x64.exe" %*
if errorlevel 1 pause
```

```sh
#!/bin/sh
cd "$(dirname "$0")" || exit 1
case "$(uname -m)" in x86_64|amd64) A=x64 ;; aarch64|arm64) A=arm64 ;; *) echo "Unsupported CPU: $(uname -m)"; exit 1 ;; esac
exec "./launcher/stowaway-launcher-linux-$A" "$@"
```

(`start-windows.bat` is CRLF; `.sh` / `.command` are LF, UTF-8 without BOM. On an ARM64 device the Windows script
checks `PROCESSOR_ARCHITECTURE` and picks the `-arm64` launcher.)

What the launcher does:
1. Finds the USB root from its own location (not tied to the drive letter; paths with spaces and Turkish characters are supported).
2. Reads `config/package.json`; if the package is missing/incomplete, it stops with a clear message.
3. Checks operating system, architecture, free RAM, GPU. If the model + context does not fit in RAM:
   *"This model needs about 7.2 GB of memory; this computer has 5.9 GB free."*
4. Backend selection: CUDA (`nvidia-smi` present) → Vulkan → CPU. If the GPU cannot start:
   *"GPU failed to start. Continue on CPU?"*
5. Linux/macOS: if exFAT has no execute permission or is mounted `noexec`, it copies the runtime to
   `~/.cache/stowaway/` **with the user's consent**. On macOS it clears the quarantine attribute;
   if an unsigned binary is blocked, it explains what to do.
6. Port: the preferred fixed port (`18080`); if taken, the next one. (Since chat history is kept in the browser
   by origin = host+port, the same port is used wherever possible.)
7. Starts `llama-server -m … --host 127.0.0.1 --port … -c … -ngl …` and waits until `/health` is ready.
8. Opens the browser (see §6 chat history).
9. A small console/tray window: `Stop and exit` → shuts down **only the processes it started itself**
   (by PID, with a Job Object on Windows). If the launcher dies, the server dies too.
10. Logs go to `logs/`.

After the first preparation, basic use is **offline**.

## 6. Chat interface and history

**Standard chat (v0.1):** llama-server's built-in web interface. No extra downloads.

The built-in interface keeps chats in the **browser's** storage (not on the server). Therefore:

- **Save on USB:** The launcher opens the browser with a profile on the USB:
  Edge/Chrome/Chromium → `--user-data-dir=<USB>/Stowaway/data/chats/browser --app=http://127.0.0.1:18080`;
  Firefox → `-profile <USB>/…`. On Windows, Edge is always present. If no suitable browser exists, the default
  browser is opened and a "history will not be saved on the USB" warning is shown.
- **Temporary session:** A temporary profile folder, deleted on close.
- The claim "leaves no trace on the computer" is **not made** (operating system caches, swap file, etc.).

**Open WebUI (later version):** Python 3.11 + dependencies, per target with `uv` on the USB
(`UV_PYTHON_INSTALL_DIR`, `UV_LINK_MODE=copy` — no symlinks on exFAT), `DATA_DIR` on the USB,
`OPENAI_API_BASE_URL=http://127.0.0.1:<port>/v1`. About 1.5–2 GB per target. It is not presented as
"portable without installation" until it has been tested to run offline on every target. Its license requires
brand protection; it is packaged unmodified.

## 7. llama.cpp packages and platform support

Source: `GET https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10` → the **newest `bNNNNN` build** that contains binaries (or the pinned tag).
**`/releases/latest` is not used:** during testing (2026-12-08) "latest" was `v1.1.1` and contained only `nightly-tag.txt`; builds are published as pre-releases (§12).
macOS and Linux packages are now **`.tar.gz`**, not `.zip`.
Because asset names can change, an **updatable pattern table** (`targets.json`) is used:

| Target | Backend | Pattern | USB folder |
|---|---|---|---|
| Windows x64 | CPU | `bin-win-cpu-x64\.zip$` | `runtime/windows-x64/cpu` |
| Windows x64 | Vulkan | `bin-win-vulkan-x64\.zip$` | `runtime/windows-x64/vulkan` |
| Windows x64 | CUDA 12 | `bin-win-cuda-12.*-x64\.zip$` + `cudart-.*win-cuda-12.*\.zip$` | `runtime/windows-x64/cuda` |
| Windows ARM64 | CPU | `bin-win-cpu-arm64\.zip$` | `runtime/windows-arm64/cpu` |
| Linux x64 | CPU | `bin-ubuntu-x64\.zip$` | `runtime/linux-x64/cpu` |
| Linux x64 | Vulkan | `bin-ubuntu-vulkan-x64\.zip$` | `runtime/linux-x64/vulkan` |
| Linux ARM64 | CPU | `bin-ubuntu-arm64\.zip$` *(our own CI build if not published)* | `runtime/linux-arm64/cpu` |
| macOS Apple Silicon | Metal | `bin-macos-arm64\.zip$` | `runtime/macos-arm64` |
| macOS Intel | CPU | `bin-macos-x64\.zip$` | `runtime/macos-x64` |

According to the **Acceleration** choice: `CPU only` → only the CPU package; `Auto` → CPU + the available GPU
packages (the launcher picks); `GPU` → only GPU packages (a CPU fallback is still included, it is small).

Why exFAT: files over 4 GB + read-write on Windows/macOS/Linux. But the file system alone does not
guarantee it will run:
- Windows: for CUDA, the `cudart` DLLs come with the package; for Vulkan, the driver must be on the target.
- Linux: llama.cpp Ubuntu builds depend on glibc; they may not run on very old distributions.
  The launcher catches the `ldd`/execution error and explains it. `noexec` → local copy (with consent).
- macOS: unsigned binary and quarantine; Apple Silicon ↔ Intel distinction.
- GPU support depends on the driver on the target.

USB read speed can slow model startup (e.g. 5.8 GB takes ~1 min on a 100 MB/s USB).
`Advanced settings` → *"Copy model to local cache for faster start"* (optional).

## 8. Technical structure

**Rust core + Tauri 2 UI** (same stack as NAVARCH/SPINNAKER). UI prototype:
`ui/index.html` — to be used directly as Tauri's frontend.

| Component | Role |
|---|---|
| `usb` | Listing removable drives (WMI), capacity, target validation; the system disk is never listed |
| `model` | HF API, GGUF header reading, quant/base/instruct detection |
| `download` | Resuming, cache (`%LOCALAPPDATA%\Stowaway\cache`), SHA-256 |
| `runtime` | Resolving the llama.cpp package suitable for the target (`targets.json`) |
| `packager` | Placement of model, runtime, launcher, `package.json`; atomic update |
| `elevated-helper` | Formatting only; separate administrator process |
| `stowaway-launcher` | Portable launcher (§5), separate crate, built for 6 targets |

- **Formatting** happens only when needed, in a separate helper via UAC: disk number, serial number and
  size are re-verified at the moment of the operation (if the USB was swapped in between, it stops). Downloading and copying
  run with normal user privileges.

```powershell
Clear-Disk -Number $n -RemoveData -RemoveOEM -Confirm:$false
Initialize-Disk -Number $n -PartitionStyle MBR
New-Partition -DiskNumber $n -UseMaximumSize -AssignDriveLetter |
  Format-Volume -FileSystem exFAT -NewFileSystemLabel "STOWAWAY" -AllocationUnitSize 1048576 -Confirm:$false
```

- **Launcher build:** Windows/Linux targets can be cross-compiled from Windows; macOS
  binaries need the Apple SDK, so they are built with GitHub Actions (macOS runner) and embedded
  in the builder. All targets in a single CI workflow.
- **Update / repair:** new files are written as `.new`, verified, then swapped in;
  `package.json` is updated last. A running package is never overwritten directly.

## 9. Release scope

I moved the items you added to the "first version" list in your specification (Linux files, ARM/x86, three target
systems) into v0.1. Recognizing, repairing and updating an existing USB package is also in v0.1 now (it is being built for v0.1).
The **Linux and macOS packages and multiple models** items at the end of the list, I placed below,
assuming they belong under the "Later versions" heading —
since the Linux/macOS packages are already in v0.1, only *full testing/polish* remains there.

**v0.1**
- Windows x64 preparation app, UI in English.
- Targets: Windows x64/ARM64, Linux x64/ARM64, macOS Apple Silicon/Intel; **a single target** per USB.
- Local GGUF + Hugging Face; resumable downloads and SHA-256 verification.
- Running on CPU; the Acceleration option is in the UI, GPU packages come in v0.2.
- **Agent mode (default):** OpenCode + permission settings + folder selection at startup (§11).
- **Chat mode:** llama.cpp built-in chat interface; chat history on the USB or temporary.
- `start-windows.bat`, `start-linux.sh`, `start-macos.command` + `stowaway-launcher`.
- Preparation that keeps existing files; optional exFAT formatting.
- Recognize, verify, repair and update an existing Stowaway USB (keeps the model and user data; no reformat).

**Later versions**
- v0.2: Vulkan, NVIDIA CUDA, Metal acceleration.
- v0.3: Linux and macOS packages tested on real hardware and moved to the "Tested" status.
- v0.4: Multiple models (model selection screen in the launcher).
- v0.6: Open WebUI advanced package.
- v1.0: Signed release, GitHub publication.

## 10. Completion criteria (v0.1)

- The prepared USB opens and works with a different drive letter.
- No Ollama or Python installation is needed on the target computer.
- The model works with the internet off.
- Paths containing spaces and Turkish characters work (`E:\Yapay Zekâ\Stowaway\`).
- An interrupted download resumes; a half-finished package is not shown as "ready".
- There is a target check that prevents formatting the wrong drive.
- Insufficient memory is explained with an understandable message.
- When the launcher is closed, the server it started stops.
- All text in the UI is in English.

## 11. Agent mode (OpenCode)

### 11.1 UI (v0.3 screen)

Left side: **01 Target drive · 02 Usage mode · 03 Model · 04 Package settings**.
Right side: **Agent package** (file list + sizes) and **Agent permissions**.

| Field | Content |
|---|---|
| Usage mode | `Agent mode` — *Review and edit files, carry out tasks* (default) · `Chat mode` — *Talk with the model* |
| Mode note | Agent: *You pick the work folder when you start the USB.* |
| Model hint | *For agent mode, pick a model that follows instructions and supports tool use.* |
| Model card | `GGUF` + `Tool use` / `No tool use` badge |
| Start screen | Agent → `Stowaway app · Agent` (default) / `Terminal · Agent`; Chat → `Stowaway app · Chat` (default) / `Web browser · Chat` |
| File changes | `Ask first` (default) / `Allow` / `Don't allow` |
| Run commands | `Ask first` (default) / `Allow` / `Don't allow` |
| Web access | `Ask first` (default) / `Allow` / `Don't allow` — the agent reading pages from the web |
| Session logs | `Save on USB` / `Temporary session` (called `Chat history` in Chat mode) |
| Info box | *Plug in. Pick a folder. Give it a task.* |

`Prepare USB` is **disabled** (grey) in the following cases, and the status bar gives the reason:
- no model selected → *Pick a model to continue* (orange dot),
- in Agent mode, a model without tool use → *This model can't run in agent mode*,
- no target system or not enough space.

### 11.2 Tool-use detection

A model counts as **Tool use** if the `tokenizer.chat_template` field in the GGUF has tool support (`tools`, `tool_call`).
If there is no template (base model), Agent mode is not allowed; Chat mode is recommended.
On the HF side, tags (`instruct`, `tool-use`, `function-calling`) and the template in the file
list are also used for pre-screening; the final decision comes from the GGUF header (the first few MB of the download, HTTP Range).
llama-server is started for the agent with **`--jinja`** (required for tool calls).

### 11.3 Additional files on the USB

```text
Stowaway/
├── agent/
│   ├── windows-x64/opencode.exe
│   ├── linux-x64/opencode
│   └── macos-arm64/opencode
├── config/
│   └── agent.json          (OpenCode configuration, produced by the builder)
└── data/
    └── agent/              (session database: OPENCODE_DB points here)
```

License: OpenCode is MIT; it is placed under `licenses/`.

### 11.4 Configuration

The OpenCode documentation (read: 2026-12-08, version v2.4.6) describes the **V2 configuration**:
`providers`, `package`, `settings.baseURL`, a `permissions` array. The file the builder produces:

```json
{
  "model": "local/model",
  "update": "disable",
  "providers": {
    "local": {
      "name": "Local model",
      "package": "@opencode/ai/providers/openai-compatible",
      "settings": { "baseURL": "http://127.0.0.1:{PORT}/v1" },
      "models": { "model": { "name": "{MODEL_NAME}" } }
    }
  },
  "permissions": [
    { "action": "*",     "resource": "*", "effect": "allow" },
    { "action": "edit",  "resource": "*", "effect": "ask" },
    { "action": "shell", "resource": "*", "effect": "ask" }
  ]
}
```

- `File changes` → the `edit` rule, `Run commands` → the `shell` rule; values are `ask` / `allow` / `deny`.
  The last matching rule wins.
- `{PORT}` is written by the launcher at run time (because a free port is chosen).
- The configuration is **not written** to the work folder as `opencode.json` (so as not to
  pollute the user's project). How the launcher will present it (env variable or global config directory)
  was not made clear in the documentation → to be verified.

### 11.5 Startup flow (Agent mode)

1. The user opens the **Stowaway** program on the USB (§11.7). The program starts llama-server with `--jinja`
   and waits for `/health`.
2. The program's own **"Pick a work folder"** screen: system folder picker + recently used folders.
   Readiness status is shown: *Model loaded · Agent ready · Git found*.
3. It checks the required tools on the target (`git` etc.); if missing, it warns but does not stop.
4. It starts OpenCode in the background for the selected folder
   (`OPENCODE_DB=<USB>/Stowaway/data/agent/opencode.db`, a temporary path in Temporary session).
   No terminal is visible; everything happens in the program window.
5. On `Stop and exit` or when the window closes, OpenCode and llama-server shut down together.

If `Terminal · Agent` is selected, the old path is used: OpenCode's own terminal interface opens.

### 11.6 Things to verify (risks)

Points that are unclear in the documentation and **need to be tried before v0.1 coding**:

1. **Offline operation:** does the `openai-compatible` provider package ship with OpenCode,
   or is it downloaded from the internet on first run? If it is downloaded, the builder must cache this package
   and put it on the USB.
2. **Network requests at startup:** model catalog, LSP downloads, sharing/telemetry — do they
   block an offline start? The only documented switch to turn off is `"update": "disable"`.
3. **Configuration path:** there is no documented env variable for a custom config file; alternative:
   the launcher sets up a temporary `HOME`/config directory.
4. **Server API:** OpenCode's HTTP API is described as *experimental* in the documentation; the permission-reply
   endpoints could not be read fully. The program in §11.7 uses this API as its main path; if the API changes or
   falls short, the fallback is an embedded terminal inside the program window (xterm.js + pty) with
   OpenCode's own interface. The user still sees a single program.
5. **Release file names** (Windows/Linux/macOS, x64/ARM64): to be taken from the `anomalyco/opencode`
   releases page and added to the `targets.json` patterns.
6. **Quality with small local models:** the agent workflow may stay limited with 7–9B models; the recommendation
   list will put models suited to coding/tool use first.

### 11.7 The Stowaway program (plug-and-play app that runs from the USB)

Agent mode is not a terminal but a **windowed program**. Prototype: `ui/app.html`.

**Files (in the USB root, double-clicked):**

| Target | File | Note |
|---|---|---|
| Windows | `Stowaway.exe` | Tauri, single portable exe; WebView2 is ready on Windows 10/11 |
| macOS | `Stowaway.app` | unsigned → right-click > Open on first launch; quarantine note in KULLANIM |
| Linux | `Stowaway.AppImage` | if there are FUSE/permission problems on exFAT, `start-linux.sh` → `--appimage-extract-and-run` |

`start-windows.bat` / `start-linux.sh` / `start-macos.command` remain as a fallback and open the same program.
The separate `stowaway-launcher` of the earlier design is now inside this program (model startup, port,
hardware check, shutting down processes).

**Window layout:**
- Tabs on top: **Agent** · **Browser** (in Chat mode: **Chat** · **Browser**).
- Left sidebar: work folder, sessions, changed files, file tree.
- Agent tab: the conversation; tool steps as cards (*Read*, *Edit* + diff, *Run* + output);
  permission card: **Allow once · Always allow in this folder · Don't allow**; task box,
  `@ Add file`.
- Bottom status bar: model and backend, agent status, internet status, log location, **Stop and exit**.

**Agent connection:** the program starts OpenCode as a background server
(`opencode serve --hostname 127.0.0.1 --port <free port>`, a random `OPENCODE_PASSWORD` per session, HTTP Basic user name `opencode`) and talks over the HTTP API — tested on a real USB in §12:
open a session (`POST /api/session`), send a task (`POST /api/session/{id}/prompt`), watch events
(session log, `follow=true`), reply to permission requests. Because the API is experimental, the OpenCode
version on the USB is **pinned**; the builder only puts in the tested version.

**Built-in web browser (with internet access):**
- Browser tab: back/forward/refresh, address bar, full internet access.
- **Security separation:** pages open in a separate webview; this webview is
  given no Tauri IPC/command privileges (a foreign page cannot reach the program's file/command functions).
- **Profile:** cookies and history follow the `Session logs` setting: `Save on USB` → `data/browser/`
  (WebView2 user data folder on the USB), `Temporary session` → a temporary folder deleted on close.
- **Send page to agent:** the text of the open page (title + main content) is added to the agent as context.
- **The agent's web access** is a separate permission (`Web access`: Ask first / Allow / Don't allow) and
  is translated into a permission rule for OpenCode's web-reading tool. The user can always use the browser.
- If there is no internet, the browser shows a warning: *No internet connection. The model and agent keep
  working offline.* The model and agent keep working offline.

**In Chat mode** the same program opens; the Chat tab shows llama-server's built-in chat interface
in the program's webview, and chat history stays in the profile folder (USB or temporary).

### 11.8 Program, icon and drive appearance

Stowaway is **a standard program with an icon** inside the USB; the user opens the USB and
double-clicks the icon. They see no terminal or script.

```text
STOWAWAY (E:)
├── Stowaway.exe            ← Windows: program with icon (double-click)
├── Stowaway.app            ← macOS
├── Stowaway.AppImage       ← Linux
├── autorun.inf           ← only drive icon and label (hidden)
└── Stowaway/               ← model, runtime, agent, data (not hidden but a "don't touch" folder)
```

- **Icon:** `assets/icon.svg` (green background, white USB stick, yellow AI sparkle).
  Tauri's `tauri icon` command produces `.ico` (Windows), `.icns` (macOS) and PNG sizes from it.
  The same icon is also used in the builder program (Stowaway Builder).
- **Drive icon:** `icon=` and `label=STOWAWAY` in `autorun.inf` → the USB appears in Explorer with the Stowaway
  icon (where Windows supports it). For macOS, an optional `.VolumeIcon.icns`.
- **No auto-open on plug-in:** for security reasons Windows blocks automatically launching programs
  from a USB. So the flow is: plug in → open the USB → double-click the **Stowaway** icon.
  The builder's last screen shows this with a picture.
- **Windows SmartScreen:** an unsigned exe gives a warning on first launch; code signing in v1.0.
- **Scripts** (`start-*.bat/.sh/.command`) remain inside `Stowaway/` as a fallback.

### 11.9 Light and dark theme

Both programs (the builder and Stowaway on the USB) come with **light and dark** themes.
- The button in the title bar: **System → Light → Dark** (default: System, follows the operating system's
  theme). The choice is saved (on the computer for the builder, in a settings file on the USB for Stowaway).
- Colors are in a single shared file: `ui/theme.css` (CSS variables). Both programs use the same
  palette; a new component does not write fixed colors, it uses variables.
- Web pages in the built-in browser use their own colors; the theme only applies to the program's own
  interface (if the page supports `prefers-color-scheme`, it is passed on to it too).

## 12. Feasibility test (2026-12-08, real USB)

Goal: to see whether Agent mode works from the USB, offline and without installation.

**Environment:** Windows 11, AMD Ryzen 5 7430U, 15.4 GB RAM (only ~1.5 GB was free during the test), no GPU (CPU).
USB: Intenso Speed Line 29.3 GB. Model: Qwen3.5 4B Q4_K_M (2.47 GB). llama.cpp `b13071` (win-cpu-x64),
OpenCode `v2.4.6` (windows-x64). Both downloads were verified with the GitHub SHA-256 digest.

### 12.1 Results

| Step | Result |
|---|---|
| exFAT formatting (privileged helper via UAC, disk name/size re-verified) | ✅ `Format-Volume … -AllocationUnitSize 1MB` |
| Writing the model to the USB | ✅ 2.47 GB, **114 s, 22 MB/s**, SHA-256 identical |
| Starting llama-server from the USB | ✅ `/health` ready: **115 s** (slow USB + little free RAM) |
| Tool call (`--jinja`) | ✅ `read_file({"path":"README.md"})` returned correctly |
| Speed (CPU) | prompt reading **~40 tokens/s**, generation **~4 tokens/s** |
| Keeping OpenCode data on the USB | ✅ `HOME`/`USERPROFILE`/`XDG_*` → USB; `TEMP`/`TMP` must also be redirected. Nothing was written to the user profile |
| OpenCode starting offline | ✅ the server came up in **1 s**, no outside connection (the internet was cut off with a fake proxy) |
| Local provider (`@opencode/ai/providers/openai-compatible`) | ✅ **ships inside OpenCode**, no download needed; the V2 configuration (§11.4) is correct |
| Path with Turkish characters and spaces (`…\Proje Çalışması\invoice-tool`) | ✅ read/write/commands without problems |
| Real task: "the test fails, find the cause, fix it" | ✅ the agent read the files and fixed `src/dates.js` correctly; it asked for permission on every command and file change |
| Permission flow via API | ✅ `permission` list + `reply {decision: "once"}` |

Task duration: **~15 min**; first reply **~4 min** (OpenCode's system prompt is ~10,000 tokens, at 40 tokens/s on CPU).
Flaws of the small model: it thought an existing test file did not exist and rewrote it, and mistakenly blamed the `npm test` failure
on Turkish characters (the real cause was the test's own `package.json` script). The fix was still correct.

### 12.2 Design implications (to be applied)

1. **llama.cpp version:** not `/releases/latest`, but the newest `bNNNNN` pre-release (§7). macOS/Linux `.tar.gz`.
2. **llama-server security:** the default CORS is *open to all origins*. A site in the built-in browser could
   send requests to the local model → a random **`--api-key`** every session; the same key is written to the OpenCode configuration.
3. **Run OpenCode as a dedicated server:** `opencode serve --hostname 127.0.0.1 --port <free>`.
   The shared background service (port 28894) **conflicted** with OpenCode Desktop installed on the computer — the USB copy
   must never use the shared service.
4. **API authentication:** the server rejects requests without a password (401). `OPENCODE_PASSWORD` (random per session)
   + HTTP Basic, user name `opencode`. API definition: `GET /openapi.json` (168 paths).
5. **Real API endpoints** (not experimental, `session.*`): `POST /api/session` (`location.directory`),
   `POST /api/session/{id}/prompt` (`text`), `GET /api/event`, `GET /api/session/{id}/permission`,
   `POST /api/session/{id}/permission/{requestID}/reply` → `decision: once | always | reject`
   (= *Allow once · Always allow in this folder · Don't allow* in the UI).
6. **USB-only model:** OpenCode on its own adds and connects to online free models and **the Ollama on the computer**
   (127.0.0.1:11434). Advanced settings → *Use only the model on this USB* (on by default):
   other providers are turned off in the configuration.
7. **OpenCode's own web interface:** `opencode serve` also serves a web interface (works offline). It can be embedded
   as a fallback for our own interface (§11.6).
8. **Performance:** the agent is slow on CPU. Recommendations: bring the GPU backends (Vulkan) forward from v0.2; recommend
   at least 16 GB RAM and a 7–8B tool-capable model for Agent mode; tell the user in the UI that the first reply may take long
   (*"The first answer can take a few minutes on this computer"*); thanks to llama-server's prompt cache, later
   steps are faster.
9. **Capacity warnings** (added to the UI): the size of each file to be written, the total, the free space left on the USB,
   a block on files over 4 GB on FAT32, a low-free-space warning, the memory needed on the target computer, the estimated write time
   (assuming 25 MB/s based on the measured ~22 MB/s) and a summary confirmation window before writing.

## 12.3 Added during v0.1 development (2026-12-08)

**Attachments.** The composer has an attach button (and drag and drop). PDF (`pdf-extract`), Word `.docx`
(`word/document.xml`) and text files are turned into text in the Stowaway program and sent with the task, so a
small local model without vision can use them. At most 60,000 characters per file; the agent is told the file's
path when the text is cut. Scanned PDFs (pictures only) are refused with a clear message.

**Documents out.** The agent writes HTML itself (self-contained, works offline). For PDF and Word it writes
Markdown and runs `stowaway-doc in.md out.pdf|out.docx|out.html` — the Stowaway program in a windowless mode
(`Stowaway make-doc …`), put on the agent's `PATH` by the program. Standing instructions in the agent's global
`AGENTS.md` tell it so. PDF text uses the computer's own fonts (Arial/Consolas on Windows, Arial/Courier New on
macOS, DejaVu/Liberation/Noto on Linux; or `Stowaway/fonts/Sans-*.ttf` on the USB), so Turkish and other
Latin-script languages work. Embedded fonts are cut to the glyphs used: a one-page PDF is ~100 KB instead of 5 MB.
Changed files in the sidebar open with a click: HTML, PDF and pictures in the Browser tab, others in the
computer's own program.

**Offline.** Tested with the internet blocked (dead proxy): the model loaded from the USB, the agent read
`notes.txt` and wrote `summary.txt` in a folder named `Çalışma Klasörü`. The first answer took ~7 minutes on the
test laptop because the agent's ~8,000-token system prompt is processed on a weak GPU; later steps took seconds.

**Existing USB: recognize, verify, repair, update** (moved from v0.5 into v0.1). When the chosen drive already
holds `Stowaway/config/package.json`, the builder shows what is on it (mode, target, llama.cpp build, model,
date) and what is newer (llama.cpp build, agent, the Stowaway program). *Check and repair* hashes every recorded
file (the model only by size unless *read the whole model back* is ticked), reinstalls damaged parts from the
same versions, optionally updates, rewrites the start files and records a new `package.json` (keeping
`created`, adding `updated`). New packages are unpacked into `<folder>.new` and swapped in, so a failed
download or a pulled stick leaves the old copy working. A model that came from the computer cannot be fetched
again; the builder says so. Tested on D:: two damaged llama.cpp files found and repaired in 106 s; a second check
found nothing.

## 13. Open decisions

1. ~~Final project name~~ → **STOWAWAY** (Stowaway Builder + Stowaway).
2. ~~With formatting on, should files go in the root or still under `Stowaway/`?~~ → **Always under `Stowaway/`**, formatted or not. Only `Stowaway.exe`/`.app`/`.AppImage`, `README.txt` and the hidden `autorun.inf` sit at the top of the drive.
3. ~~Should the builder itself also have an ARM64 version for the Windows ARM64 target?~~ → **Yes, from v0.1.** GitHub Actions builds Stowaway Builder for Windows x64 and Windows ARM64 (native `windows-11-arm` runner), next to macOS and Linux (see `.github/workflows/release.yml`).
