<p align="center"><img src="assets/icon.svg" width="112" alt="STOWAWAY icon"></p>

<h1 align="center">STOWAWAY</h1>

<p align="center"><b>Your AI, wherever you go.</b><br>
Put a local AI model — and a coding agent — on a USB stick. Plug it into any computer, double-click, and work.
No internet, no installation, no account.</p>

<p align="center"><a href="https://smyrna-pergamum.github.io/STOWAWAY-portable-ai/"><b>🌐 Website</b></a> ·
<a href="https://github.com/smyrna-pergamum/STOWAWAY-portable-ai/releases/latest"><b>Download</b></a></p>

<p align="center"><img src="docs/media/stowaway-demo.gif" width="420" alt="Demo: a USB stick plugs into a laptop, Stowaway starts a local model, answers about a file offline, and its agent sorts a folder and asks before running a command"></p>

> A *stowaway* slips on board and travels wherever the ship goes. STOWAWAY rides on your USB stick and brings
> your AI to whatever computer you plug it into.

> [!IMPORTANT]
> **Status: v0.3.0 released — experimental.** Download Stowaway Builder (Windows, macOS or Linux; x64 and ARM64) from the
> [latest release](https://github.com/smyrna-pergamum/STOWAWAY-portable-ai/releases/latest): it puts everything else on
> the stick. The Stowaway program and Stowaway Agent for each system are on the separate
> [parts](https://github.com/smyrna-pergamum/STOWAWAY-portable-ai/releases/tag/parts) pre-release, where the builder gets them.
> Builds are not signed yet. See the [roadmap](#roadmap).

## What it is

Think *Rufus, but for AI models*. Rufus prepares a USB stick to boot an operating system. STOWAWAY prepares a
USB stick that carries a ready-to-run AI:

| Part | What it does |
|---|---|
| **Stowaway Builder** | Program for Windows, macOS and Linux. Pick a USB drive, a GGUF model (from Hugging Face or your computer) and a target system. It formats the stick as exFAT if you want, downloads and verifies everything, and writes the package. |
| **Stowaway** (on the USB) | A normal program with its own icon on the stick. Double-click it on any computer: it starts the model and opens the agent or the chat in one window. |

<p align="center"><img src="docs/media/builder-demo.gif" width="720" alt="Stowaway Builder: search Hugging Face for a model, pick it, format the stick as exFAT, confirm, watch the steps, then eject"><br>
<sub>Preparing a stick with Stowaway Builder (download sped up).</sub></p>

Two ways to use it:

- **Agent mode** (default): pick a work folder and give a task. The agent reads and edits files and runs commands,
  and asks you first — *Allow once · Always allow in this folder · Don't allow*. A built-in web browser lets you
  look things up and send a page to the agent. Attach PDF, Word or text files to a task, and ask for a report:
  the agent writes HTML, PDF or Word files — offline.
- **Chat mode**: talk with the model, in the built-in chat page or, if you choose it, in
  [Open WebUI](https://github.com/open-webui/open-webui) (installed on the stick ahead of time, so it works offline).

Open WebUI is stored on the stick as one archive; the first start on a computer unpacks it there (about 2 GB,
a couple of minutes), later starts take about a minute. Your chats and settings stay on the stick.

On macOS the builder formats with `diskutil` (it may ask for your password). On Linux formatting needs
`mkfs.exfat` (package `exfatprogs`) and asks for your password through polkit; the stick must be mounted
(desktops do that when you plug it in).

Put several models on one stick: Stowaway asks which one to start, and you can change it while it runs.

The Browser tab has tabs: + opens one (Ctrl+T), × closes it (Ctrl+W), and links that open a new window open a new tab.

Stowaway uses the computer's graphics card when it can — NVIDIA (CUDA), any Vulkan card, or Apple Metal — and
otherwise the processor. Like [Magnitude](https://github.com/magnitudedev/magnitude), it spreads a model over the
graphics card and RAM: llama.cpp puts as many layers on the card as fit, keeps the rest (and the experts of
mixture-of-experts models) in RAM, and reads the model from the stick as it goes. Draft tokens taken from the
conversation itself (n-gram speculative decoding) speed up the agent when it rewrites files.

Already have a STOWAWAY stick? The builder recognizes it, checks every file, repairs what is damaged and updates
llama.cpp, the agent and the program — without erasing your model, sessions or settings.

Everything runs on the computer you plug into. Chats and logs stay on the USB, or are deleted when you stop.

## Screenshots

| Builder (light) | Builder (dark) |
|---|---|
| <img src="docs/screenshots/builder-light.jpg" alt="Stowaway Builder in light theme, warning that FAT32 can't store the 5 GB model"> | <img src="docs/screenshots/builder-dark.jpg" alt="Stowaway Builder in dark theme"> |

| Stowaway app · Agent (dark) | Stowaway app · Browser (light) |
|---|---|
| <img src="docs/screenshots/app-agent-dark.jpg" alt="Agent view with file reads, a diff and a permission card"> | <img src="docs/screenshots/app-browser-light.jpg" alt="Built-in web browser with a Send page to agent button"> |

## Try the prototypes

Download this repository (or the zip from [Releases](../../releases)) and open in a browser:

- [`ui/index.html`](ui/index.html) — Stowaway Builder
- [`ui/app.html`](ui/app.html) — the Stowaway app that runs from the USB

They are clickable mockups: try both modes, the model check, the size and space warnings, *Advanced settings*,
formatting confirmation, the agent's permission card, the browser tab and the theme button
(*System → Light → Dark*). Nothing is downloaded or written.

## How it works

```
Stowaway Builder (Win/macOS/Linux)               USB stick (exFAT)
──────────────────────────                       ─────────────────
1 pick drive, model, target  ─┐                  Stowaway.exe / .app / .AppImage   ← double-click
2 optional exFAT format (UAC) │                  Stowaway/
3 download + SHA-256 verify   ├──── writes ───►    runtime/   llama.cpp for the target
4 write, check, eject        ─┘                    agent/     OpenCode (agent mode)
                                                   models/    your .gguf
                                                   config/    package.json, settings
                                                   data/      chats, sessions, browser profile
```

On the target computer, Stowaway:

1. checks the system and memory, picks a free port, starts `llama-server` with a fresh API key per session;
2. in agent mode, starts [OpenCode](https://opencode.ai) as a private server on the USB with a random password
   and talks to it over its HTTP API (sessions, prompts, events, permission replies);
3. keeps all of OpenCode's data on the USB (`HOME`, `XDG_*`, `TEMP` redirected) and uses only the model on the
   stick — not online models and not models installed on that computer;
4. stops everything it started when you click **Stop and exit**.

### The builder warns before it writes

- size of every item (model, app, agent, llama.cpp, settings), total to write and space left on the stick;
- **blocks** a model over 4 GB on a FAT32 stick and asks to format as exFAT;
- warns when very little space would be left;
- shows how much memory the model needs on the target computer and roughly how long writing takes;
- a summary window before writing; formatting needs the drive letter typed in, and the drive is checked again
  right before it's erased.

## Feasibility test

Run on 2026-12-08 on a real USB stick (Intenso 29 GB, exFAT, 22 MB/s write), Windows 11, Ryzen 5 7430U, CPU only,
internet blocked for the agent:

| Check | Result |
|---|---|
| exFAT format through an elevated helper | ✅ |
| llama.cpp `b13071` + Qwen3.5 4B (2.5 GB) started from the USB | ✅ ready in 115 s |
| Tool calls with `--jinja` | ✅ |
| OpenCode `v2.4.6` started offline from the USB | ✅ 1 s, no outside connections |
| Local model provider ships inside OpenCode | ✅ nothing to download |
| OpenCode data kept on the USB, nothing in the user profile | ✅ |
| Path with spaces and Turkish characters | ✅ |
| Real task: find and fix a failing test, asking before each change and command | ✅ correct fix |

What it taught us — now part of the design: llama.cpp builds are pre-releases (don't use `/releases/latest`);
`llama-server` allows every web origin by default, so each session gets an API key; the USB copy of OpenCode must
run its own server, because the shared one clashed with OpenCode Desktop on the test PC; OpenCode adds the
computer's own Ollama models unless told not to; on CPU the first agent answer takes minutes, so GPU support
moves up the roadmap.

Full details: [DESIGN.md §12](DESIGN.md).

## Roadmap

| Version | Scope |
|---|---|
| v0.1 | Windows builder for x64 and ARM64 (Tauri 2 + Rust), Windows/Linux/macOS targets (x64/ARM64), local GGUF + Hugging Face, CPU + Vulkan, agent and chat mode, exFAT, the Stowaway app with built-in browser, file attachments (PDF, Word, text), documents out (HTML, PDF, Word), works offline, recognize / repair / update an existing stick, light/dark theme |
| **v0.2** | NVIDIA CUDA and Apple Metal acceleration, layers fitted to the graphics card's memory, speculative decoding, several models on one stick with a model picker, Open WebUI as an optional chat interface, the stick's own drive icon, releases that hold only the builder |
| v0.3 | Stowaway Builder for macOS (dmg) and Linux (AppImage, deb); Linux and macOS tested on real hardware |
| v0.4 | Magnitude as an optional engine for the model families it supports, if it can run from a USB stick |
| v1.0 | Signed builds |

## Repository

| Path | Contents |
|---|---|
| [`DESIGN.md`](DESIGN.md) | Full design: UI, Hugging Face and llama.cpp integration, USB layout, launcher, agent mode, security, test results |
| [`builder/`](builder) | Stowaway Builder (Tauri 2 + Rust): drives, Hugging Face, llama.cpp releases, preparing, repair and update |
| [`app/`](app) | Stowaway, the program on the USB: model and agent start-up, agent UI, browser, attachments, `stowaway-doc` |
| [`agent/`](agent) | How Stowaway Agent is made from OpenCode (pinned version + patch) |
| [`.github/workflows/release.yml`](.github/workflows/release.yml) | Builds the installers, the app and the agent for every target |
| [`ui/index.html`](ui/index.html) | Builder prototype |
| [`ui/app.html`](ui/app.html) | Stowaway app prototype |
| [`ui/theme.css`](ui/theme.css) | Shared light/dark theme |
| [`assets/icon.svg`](assets/icon.svg) | App icon |
| [`docs/`](docs) | [Website](https://smyrna-pergamum.github.io/STOWAWAY-portable-ai/) (GitHub Pages) |
| [`docs/screenshots/`](docs/screenshots), [`docs/media/`](docs/media) | Screenshots and demo GIFs |

## Credits

STOWAWAY builds on [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT) and
[OpenCode](https://github.com/anomalyco/opencode) (MIT), and plans optional support for
[Open WebUI](https://github.com/open-webui/open-webui). Models keep their own licenses; the builder shows each
model's license before downloading.

## License

[MIT](LICENSE)
