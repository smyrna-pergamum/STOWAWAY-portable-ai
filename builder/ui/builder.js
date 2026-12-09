// Stowaway Builder UI: talks to the Rust side through Tauri commands and events.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;

const $ = (id) => document.getElementById(id);
const GiB = 1073741824;
const gb = (bytes) => {
  const n = bytes / GiB;
  return n < 0.95 ? Math.max(1, Math.round(n * 1024)) + " MB" : n.toFixed(1) + " GB";
};
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const fileIcon = '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" aria-hidden="true"><path d="M14 3H6v18h12V7z"/><path d="M14 3v4h4"/></svg>';
const PROGRAM = { windows: "Stowaway.exe", linux: "Stowaway.AppImage", macos: "Stowaway.app" };
const SCRIPT = { windows: "start-windows.bat", linux: "start-linux.sh", macos: "start-macos.command" };
// Unpacked size vs. download size, measured on real packages.
const UNPACK = { llama: 4.0, cuda: 1.6, agent: 2.05 };
const APP_SIZE = 12 * 1024 * 1024;
const WEBUI_SIZE = 1.0e9;
// llama.cpp has CUDA 12 builds only for these systems.
const CUDA_TARGETS = ["windows-x64", "linux-x64"];

let drives = [];
let mode = "agent";
// The models to put on the USB, the first starts by default: [{ info, source, localPath, q }].
let chosen = [];
let adding = false; // the model picker is open for one more model
let source = "hf";
let localPath = "";
let pkgs = null; // { llama: [...], agent } for the current target
let pkgKey = "";
let lastCalc = null;

// ---------- drives ----------
async function loadDrives() {
  $("driveName").textContent = "Looking for USB drives…";
  $("driveMeta").textContent = "";
  try {
    drives = await invoke("list_drives");
  } catch (e) {
    drives = [];
    $("driveMeta").textContent = String(e);
  }
  const prev = $("drive").value;
  $("drive").innerHTML = drives
    .map((d, i) => `<option value="${i}">${esc(d.diskName)} (${esc(d.display)})</option>`)
    .join("");
  const keep = drives.findIndex((d) => `${d.letter}` === prev);
  if (keep >= 0) $("drive").value = String(keep);
  render();
  inspectDrive();
}
const drive = () => drives[+$("drive").value] ?? null;

// ---------- an existing Stowaway USB: check, repair, update ----------
let existing = null;
let inspectSeq = 0;
const OSNAME = { windows: "Windows", linux: "Linux", macos: "macOS" };
async function inspectDrive() {
  const d = drive();
  const seq = ++inspectSeq;
  existing = null;
  $("exist").hidden = true;
  if (!d) return;
  try {
    // First what is on the drive (instant), then what is newer online.
    let e = await invoke("inspect_usb", { letter: d.letter, online: false });
    if (seq !== inspectSeq) return;
    showExisting(e, true);
    if (e.complete) {
      e = await invoke("inspect_usb", { letter: d.letter, online: true });
      if (seq !== inspectSeq) return;
      showExisting(e, false);
    }
  } catch (err) {
    console.warn(err);
  }
}
function updateGoLabel() {
  const any = ["exLlama", "exAgent", "exApp"].some((id) => $(id).checked && !$(id + "L").hidden);
  $("exGo").textContent = any ? "Check, repair and update" : "Check and repair";
}
function showExisting(e, checking) {
  existing = e;
  $("exist").hidden = !e.found;
  if (!e.found) return;
  $("exOpts").hidden = $("exRow").hidden = !e.complete;
  if (!e.complete) {
    $("exTitle").textContent = "An unfinished Stowaway preparation is on this USB";
    $("exSub").textContent = "The last preparation stopped before the end. Prepare the USB again below to finish it.";
    return;
  }
  $("exTitle").textContent = "Stowaway is already on this USB";
  const [os, arch] = (e.target || "").split("-");
  const model = e.models?.[0];
  const when = (e.updated || e.created || "").slice(0, 10);
  $("exSub").innerHTML = [
    `${e.mode === "chat" ? "Chat mode" : "Agent mode"} · ${esc(OSNAME[os] || os)} ${esc(arch || "")} · llama.cpp ${esc(e.llamacpp)}`,
    model ? e.models.map((m) => `${esc(m.name)} (${gb(m.size)})`).join(" · ") : "No model recorded",
    `${e.updated ? "Updated" : "Prepared"} ${esc(when)} · ${e.fileCount} files recorded${e.app ? "" : " · the Stowaway program is missing"}`,
  ].join("<br>");
  const newLlama = !!e.latestLlama && e.latestLlama !== e.llamacpp;
  $("exLlamaT").innerHTML = checking
    ? "Update llama.cpp (looking for a newer build…)"
    : newLlama
      ? `Update llama.cpp: <span class="new">${esc(e.llamacpp)} → ${esc(e.latestLlama)}</span>`
      : e.latestLlama
        ? `llama.cpp ${esc(e.llamacpp)} is the newest build`
        : "Update llama.cpp (no internet: cannot check)";
  $("exLlama").checked = newLlama;
  $("exLlama").disabled = !newLlama;
  $("exAgentL").hidden = e.mode !== "agent";
  const newAgent = !!e.latestAgent && e.latestAgent !== e.agent;
  $("exAgentT").innerHTML = newAgent
    ? `Update the agent: <span class="new">${esc(e.agent || "?")} → ${esc(e.latestAgent)}</span>`
    : `Update the agent${e.agent ? ` (now ${esc(e.agent)})` : ""}`;
  $("exAgent").checked = newAgent && e.latestAgent !== "local-build";
  $("exAppL").hidden = e.app && !e.appDiffers;
  $("exAppT").innerHTML = e.app ? `Update the Stowaway program <span class="new">(this builder has a newer one)</span>` : "Put the Stowaway program back";
  $("exApp").checked = !$("exAppL").hidden;
  updateGoLabel();
}
["exLlama", "exAgent", "exApp"].forEach((id) => $(id).addEventListener("change", updateGoLabel));
$("exGo").onclick = async () => {
  const d = drive();
  if (!d || !existing?.complete || running) return;
  running = true;
  $("pTitle").textContent = "Checking the USB";
  $("pLabel").textContent = "Starting…";
  $("pDetail").textContent = "";
  $("pNums").textContent = "";
  $("pFill").style.width = "0%";
  $("pCancel").disabled = false;
  $("prog").classList.add("show");
  try {
    await invoke("maintain", {
      job: {
        drive: d,
        checkModel: $("exModel").checked,
        updateLlama: $("exLlama").checked,
        updateAgent: $("exAgent").checked && !$("exAgentL").hidden,
        updateApp: $("exApp").checked && !$("exAppL").hidden,
        llamaBuild: "latest",
        hfToken: $("aToken")?.value || null,
      },
    });
  } catch (e) {
    running = false;
    $("prog").classList.remove("show");
    await dialog.message(String(e), { title: "Stowaway Builder", kind: "error" });
  }
};
listen("maint-done", ({ payload: o }) => {
  running = false;
  $("prog").classList.remove("show");
  const os = (existing?.target || "windows").split("-")[0];
  const n = o.damaged.length;
  $("dTitle").textContent = o.done.length ? "Your USB is repaired and up to date" : "Your USB is in good shape";
  $("dText").textContent =
    `${o.checked} files checked in ${Math.round(o.seconds / 60) || 1} min. ` +
    (n ? `${n} ${n === 1 ? "file was" : "files were"} missing or damaged.` : "Nothing was damaged.");
  $("dProg").textContent = existing?.app || o.done.some((x) => /program/.test(x)) ? PROGRAM[os] : `Stowaway/${SCRIPT[os]}`;
  $("dNote").textContent = "";
  $("dNotes").innerHTML =
    o.done.map((x) => `<li class="ok"><span>${esc(x)}</span></li>`).join("") +
    (o.notes || []).map((x) => `<li class="warn"><span>${esc(x)}</span></li>`).join("");
  $("done").dataset.root = o.root;
  $("done").dataset.drive = o.root;
  $("done").classList.add("show");
  loadDrives();
});

// ---------- packages (real sizes) ----------
async function loadPackages() {
  const target = $("target").value, accel = $("accel").value, build = adv.aBuild;
  const key = [target, accel, mode, build].join("|");
  if (key === pkgKey) return;
  pkgKey = key;
  pkgs = null;
  render();
  try {
    const p = await invoke("packages", { target, accel, mode, build });
    if (pkgKey === key) pkgs = p;
  } catch (e) {
    if (pkgKey === key) pkgs = { error: String(e) };
  }
  render();
}

// ---------- model ----------
function showHits(list) {
  const ul = $("hits");
  ul.hidden = false;
  ul.innerHTML = list.length
    ? list
        .map(
          (h) => `<li tabindex="0" data-id="${esc(h.id)}"><b>${esc(h.id)}</b><small>${(h.downloads / 1000).toFixed(0)}k downloads${h.license ? " · " + esc(h.license) : ""}</small></li>`
        )
        .join("")
    : `<li class="msg">No GGUF models found. Try other words, or paste a Hugging Face link.</li>`;
  ul.querySelectorAll("li[data-id]").forEach((li) => {
    const pick = () => openRepo(li.dataset.id);
    li.onclick = pick;
    li.onkeydown = (e) => e.key === "Enter" && pick();
  });
}

function repoFromInput(q) {
  const m = q.match(/huggingface\.co\/([\w.-]+\/[\w.-]+)/i);
  if (m) return m[1];
  if (/^[\w.-]+\/[\w.-]+$/.test(q)) return q;
  return null;
}

async function find() {
  const q = $("link").value.trim();
  if (!q) return;
  const repo = repoFromInput(q);
  if (repo) return openRepo(repo);
  $("hits").hidden = false;
  $("hits").innerHTML = `<li class="msg">Searching Hugging Face…</li>`;
  try {
    showHits(await invoke("hf_search", { query: q }));
  } catch (e) {
    $("hits").innerHTML = `<li class="msg">${esc(e)}</li>`;
  }
}

async function openRepo(repo) {
  $("hits").hidden = false;
  $("hits").innerHTML = `<li class="msg">Reading ${esc(repo)}…</li>`;
  try {
    const i = await invoke("hf_files", { repo });
    if (!i.files.length) throw new Error("This repository has no single-file GGUF model.");
    $("hits").hidden = true;
    setModel(i);
  } catch (e) {
    $("hits").innerHTML = `<li class="msg">${esc(e.message ?? e)}</li>`;
  }
}

async function browse() {
  const path = await dialog.open({ multiple: false, directory: false, filters: [{ name: "GGUF model", extensions: ["gguf"] }] });
  if (!path) return;
  localPath = path;
  $("localPath").value = path;
  try {
    setModel(await invoke("local_model", { path }));
  } catch (e) {
    setModel(null);
    $("localPath").value = String(e);
  }
}

// A model was found (Hugging Face) or opened (from this computer): it joins the list.
function setModel(i) {
  if (i) {
    const key = (x) => `${x.info.repo || ""}|${x.localPath || ""}|${x.info.name}`;
    const pref = i.files.findIndex((f) => f.quant === "Q4_K_M");
    const item = { info: i, source, localPath: source === "local" ? localPath : "", q: pref >= 0 ? pref : 0 };
    if (!chosen.some((c) => key(c) === key(item))) chosen.push(item);
    adding = false;
    $("hits").hidden = true;
    $("link").value = "";
    $("localPath").value = "";
  }
  render();
}
const fileOf = (c) => c.info.files[c.q];
const modelFile = () => (chosen[0] ? fileOf(chosen[0]) : null);

function renderChosen() {
  const agent = mode === "agent";
  $("chosen").innerHTML = chosen
    .map((c, k) => {
      const i = c.info;
      const f = fileOf(c);
      const bits = [i.repo || "From this computer", i.architecture, i.base ? "Text completion model" : i.tools ? "Instruct model with tool use" : "Chat model"];
      let warn = "";
      if (i.base && agent) warn = "Base model: no tool use, so it can't work in agent mode. Pick an instruct model or switch to chat mode.";
      else if (i.base) warn = "Base model: continues your text instead of chatting.";
      else if (agent && !i.tools) warn = "This model's chat template has no tool calls, so the agent can't use it. Pick a model with tool use.";
      else if (i.gated) warn = "Gated model: accept its license on huggingface.co and add your access token in Advanced settings.";
      const quants = i.files.map((x, n) => `<option value="${n}" ${n === c.q ? "selected" : ""}>${esc(x.quant)} · ${gb(x.size)}</option>`).join("");
      const foot = chosen.length < 2 ? "" : k === 0
        ? `<div class="foot"><span class="def">Starts by default</span><span>Stowaway asks which model to start.</span></div>`
        : `<div class="foot"><button class="link" type="button" data-def="${k}">Make this the default</button></div>`;
      return `<div class="card">
        <div class="top">
          <div><div class="mname">${esc(i.name || f.name)}</div><div class="msub">${esc(bits.filter(Boolean).join(" · "))}</div></div>
          <span class="tag first">${esc(i.license ? i.license.toUpperCase().slice(0, 18) : "GGUF")}</span>
          <span class="tag ${i.tools ? "" : "no"}">${i.tools ? "Tool use" : "No tool use"}</span>
          <select data-q="${k}" aria-label="Model file" ${i.files.length < 2 ? "disabled" : ""}>${quants}</select>
          <button class="x" type="button" data-rm="${k}" title="Remove this model" aria-label="Remove this model">✕</button>
        </div>${foot}${warn ? `<div class="warn">⚠ ${esc(warn)}</div>` : ""}
      </div>`;
    })
    .join("");
  $("chosen").querySelectorAll("[data-q]").forEach((el) => (el.onchange = () => { chosen[+el.dataset.q].q = +el.value; render(); }));
  $("chosen").querySelectorAll("[data-rm]").forEach((el) => (el.onclick = () => { chosen.splice(+el.dataset.rm, 1); render(); }));
  $("chosen").querySelectorAll("[data-def]").forEach((el) => (el.onclick = () => { const [c] = chosen.splice(+el.dataset.def, 1); chosen.unshift(c); render(); }));
  $("picker").hidden = chosen.length > 0 && !adding;
  $("addMore").hidden = !chosen.length || adding;
  $("addMore").textContent = "+ Add another model";
}
$("addMore").onclick = () => { adding = true; render(); $("link").focus(); };

// ---------- render ----------
function render() {
  const d = drive();
  const target = $("target").value;
  const os = target.split("-")[0];
  const agent = mode === "agent";
  const formatting = $("format").checked;
  const f = modelFile();
  const files = chosen.map(fileOf);
  const msize = files.reduce((a, x) => a + x.size, 0);
  const biggest = files.reduce((a, x) => Math.max(a, x.size), 0);
  const webui = !agent && $("chatUi").value === "openwebui";
  const cudaOk = CUDA_TARGETS.includes(target);
  $("accel").querySelector('option[value="cuda"]').disabled = !cudaOk;
  if (!cudaOk && $("accel").value === "cuda") { $("accel").value = "auto"; loadPackages(); }
  $("uiRow").hidden = agent;

  document.querySelectorAll(".mode").forEach((m) => m.classList.toggle("on", m.dataset.mode === mode));
  $("modeHint").textContent = agent ? "You pick the work folder when you start the USB." : "The chat opens in the Stowaway program when you start the USB.";
  $("toolTip").hidden = !agent;
  const screenOpts = agent ? [["app", "Stowaway app · Agent"], ["terminal", "Terminal · Agent"]] : [["app", "Stowaway app · Chat"], ["browser", "Web browser · Chat"]];
  if ($("screen").dataset.mode !== mode) {
    $("screen").innerHTML = screenOpts.map(([v, t]) => `<option value="${v}">${t}</option>`).join("");
    $("screen").dataset.mode = mode;
  }

  renderChosen();

  // sizes
  const parts = [];
  chosen.forEach((c) => parts.push([`Model · ${c.info.name || fileOf(c).name} ${fileOf(c).quant}`, fileOf(c).size]));
  if (webui) parts.push(["Open WebUI (Python and its packages)", WEBUI_SIZE]);
  parts.push(["Stowaway program", APP_SIZE]);
  let pkgNote = "";
  if (pkgs && !pkgs.error) {
    if (agent && pkgs.agent) parts.push(["Agent", pkgs.agent.size * UNPACK.agent]);
    for (const a of pkgs.llama) {
      const kind = a.dest.split("/").pop();
      parts.push([`llama.cpp ${a.version} · ${kind}`, a.size * (kind.startsWith("cuda") ? UNPACK.cuda : UNPACK.llama)]);
    }
  } else if (pkgs?.error) {
    pkgNote = pkgs.error;
  } else {
    if (agent) parts.push(["Agent", 280e6]);
    parts.push(["llama.cpp", 110e6]);
  }
  parts.push(["Settings, start files, licenses", 1e6]);
  const total = parts.reduce((a, [, v]) => a + v, 0);
  const avail = d ? (formatting ? d.size : d.free) : 0;
  const fits = !!d && total <= avail;
  const after = avail - total;
  const fat32Block = !!f && !!d && !formatting && d.fs === "FAT32" && biggest > 4 * GiB - 1;
  const ctxK = Number(adv.aCtx) / 1024;
  const ramNeed = biggest + biggest * 0.03 * ctxK + 0.5 * GiB;
  const writeMin = Math.max(1, Math.round(total / (25 * 1024 * 1024) / 60));
  const warns = [];
  if (pkgNote) warns.push(["err", pkgNote]);
  if (f && d) {
    if (!fits) warns.push(["err", `Not enough space: the package needs ${gb(total)}, but only ${gb(avail)} is free on ${d.display}.` + (formatting ? "" : " Free up space or turn on Format USB.")]);
    if (fat32Block) warns.push(["err", `${d.display} uses FAT32, which can't store files larger than 4 GB. The largest model is ${gb(biggest)}. Turn on Format USB to switch to exFAT.`]);
    else if (!formatting && d.fs === "FAT32") warns.push(["warn", `${d.display} uses FAT32. This model fits, but larger models won't. exFAT is recommended.`]);
    else if (!formatting && d.fs && d.fs !== "exFAT" && d.fs !== "FAT32") warns.push(["warn", `${d.display} uses ${d.fs}, which macOS and Linux may only read. exFAT works everywhere.`]);
    if (fits && after < Math.max(GiB, d.size * 0.05)) warns.push(["warn", `Only ${gb(after)} will be left on the USB. Chats, logs and updates need some room.`]);
    warns.push(["info", `The computer you plug into needs about ${gb(ramNeed)} of free memory for ${chosen.length > 1 ? "the largest model" : "this model"} (${Math.round(ctxK)}K context). A graphics card takes part of it.`]);
    if (webui) warns.push(["info", "Open WebUI is downloaded and installed for the target system while the USB is prepared (about 1 GB to download). On each computer, the first start unpacks it there (about 2 GB, a minute or two); later starts are quick."]);
    if ($("accel").value === "cuda") warns.push(["info", "NVIDIA CUDA needs an NVIDIA graphics card with a driver from 2023 or newer. Other computers use Vulkan or the processor."]);
    warns.push(["info", `Writing takes about ${writeMin} min on a typical USB stick (25 MB/s). Faster sticks take less.`]);
    if (agent) warns.push(["info", "Without a graphics card the first agent answer can take a few minutes."]);
  }

  if (d) {
    $("driveName").textContent = d.diskName;
    $("driveMeta").textContent = `${d.display} · ${d.label || "No label"} · ${d.fs || "?"} · ${gb(d.size)} · ${gb(d.free)} free`;
    $("barFill").style.width = Math.max(2, Math.min(100, (total / d.size) * 100)) + "%";
    $("capText").textContent = `${gb(total)} / ${gb(d.size)}`;
  } else {
    $("driveName").textContent = "No USB drive found";
    $("driveMeta").textContent = "Plug in a USB stick, then refresh.";
    $("barFill").style.width = "0%";
    $("capText").textContent = "";
  }
  $("bar").classList.toggle("bad", !!d && !fits);
  $("capHint").classList.toggle("bad", !!f && !!d && !fits);
  $("capHint").textContent = !f ? "Space needed is calculated once you pick a model." : !d ? "" : fits ? `This package needs about ${gb(total)}.` : `Not enough space: needs ${gb(total)}, ${gb(avail)} available.`;

  $("pkgTitle").textContent = agent ? "AGENT PACKAGE" : "CHAT PACKAGE";
  const items = [[PROGRAM[os] + " (double-click to start)", ""]];
  if (agent) items.push(["Agent", ""]);
  items.push([pkgs?.llama?.[0] ? `llama.cpp ${pkgs.llama[0].version}` : "llama.cpp (newest build)", ""]);
  items.push([SCRIPT[os], ""]);
  if (webui) items.push(["Open WebUI", ""]);
  if (chosen.length) chosen.forEach((c, k) => items.push([`${c.info.name || fileOf(c).name} · ${fileOf(c).quant}${chosen.length > 1 && k === 0 ? " (default)" : ""}`, ""]));
  else items.push(["No model selected", "muted"]);
  $("files").innerHTML = items.map(([t, c]) => `<li class="${c}">${fileIcon}<span>${esc(t)}</span></li>`).join("");
  $("sum").hidden = !f;
  if (f) {
    $("sRows").innerHTML = parts.map(([n, v]) => `<div><span>${esc(n)}</span><span>${gb(v)}</span></div>`).join("");
    $("sTotal").textContent = gb(total);
    $("sAfter").textContent = fits ? gb(after) : "—";
  }
  const warnHtml = warns.map(([c, t]) => `<li class="${c}"><span>${esc(t)}</span></li>`).join("");
  $("warns").innerHTML = warnHtml;
  lastCalc = { d, parts, total, after, fits, warnHtml, formatting };

  $("permTitle").textContent = agent ? "AGENT PERMISSIONS" : "CHAT SETTINGS";
  document.querySelectorAll("[data-agent]").forEach((el) => (el.hidden = !agent));
  $("logLabel").textContent = agent ? "Session logs" : "Chat history";
  $("infoTitle").textContent = agent ? "Plug in. Pick a folder. Give it a task." : "Prepare once. Use offline.";
  $("infoText").textContent = agent ? "Stowaway starts the model and the agent, with a built-in web browser." : "Stowaway starts the model and opens the chat.";
  $("sideNote").textContent = agent ? "Required developer tools are checked on the target computer." : "The model runs on the hardware of the computer it's plugged into.";

  $("fmtRow").classList.toggle("danger", formatting);
  $("fmtNote").textContent = formatting && d ? `All data on ${d.display} will be erased.` : "Existing files are kept by default.";
  $("go").classList.toggle("danger", formatting);

  let status = "Ready to prepare", dot = "", ok = true;
  if (!d) { status = "Plug in a USB drive"; dot = "busy"; ok = false; }
  else if (!f) { status = "Pick a model to continue"; dot = "busy"; ok = false; }
  else if (agent && chosen.some((c) => c.info.base || !c.info.tools)) { status = chosen.length > 1 ? "A model can't run in agent mode: remove it" : "This model can't run in agent mode"; dot = "bad"; ok = false; }
  else if (pkgs?.error) { status = "Packages for this system could not be found"; dot = "bad"; ok = false; }
  else if (!pkgs) { status = "Looking up llama.cpp and agent packages…"; dot = "busy"; ok = false; }
  else if (!fits) { status = "Not enough space on the drive"; dot = "bad"; ok = false; }
  else if (fat32Block) { status = "The model is too large for FAT32"; dot = "bad"; ok = false; }
  else if (warns.some(([c]) => c === "warn")) { status = "Ready to prepare · check the warnings"; dot = "busy"; }
  $("status").textContent = status;
  $("dot").className = "dot " + dot;
  $("go").disabled = !ok;
}

// ---------- prepare ----------
function job() {
  const d = drive(), f = modelFile();
  return {
    drive: d,
    format: $("format").checked,
    label: adv.aLabel,
    target: $("target").value,
    accel: $("accel").value,
    mode,
    startScreen: $("screen").value,
    sessionLogs: $("hist").value,
    permEdit: $("pEdit").value,
    permShell: $("pShell").value,
    permWeb: $("pWeb").value,
    ctx: Number(adv.aCtx),
    ngl: adv.aNgl,
    port: Number(adv.aPort),
    onlyUsbModel: !adv.aOnline,
    llamaBuild: adv.aBuild,
    hfToken: adv.aToken || null,
    models: chosen.map((c) => {
      const f = fileOf(c);
      return {
        source: c.source,
        repo: c.info.repo ?? null,
        revision: c.info.revision ?? null,
        file: c.source === "hf" ? f.name : c.localPath,
        size: f.size,
        sha256: f.sha256 ?? null,
        name: c.info.name || f.name,
        license: c.info.license ?? null,
        tools: !!c.info.tools,
      };
    }),
    chatUi: $("chatUi").value,
  };
}

let running = false;
async function prepare() {
  running = true;
  $("pTitle").textContent = "Preparing the USB";
  $("pLabel").textContent = "Starting…";
  $("pDetail").textContent = "";
  $("pNums").textContent = "";
  $("pFill").style.width = "0%";
  $("pCancel").disabled = false;
  $("prog").classList.add("show");
  try {
    await invoke("prepare", { job: job() });
  } catch (e) {
    running = false;
    $("prog").classList.remove("show");
    await dialog.message(String(e), { title: "Stowaway Builder", kind: "error" });
  }
}

let speed = { t: 0, done: 0, rate: 0, step: "" };
listen("prep", ({ payload: s }) => {
  $("pLabel").textContent = s.label;
  $("pDetail").textContent = s.detail || "";
  const bar = $("pFill").parentElement;
  const known = s.total > 1;
  bar.classList.toggle("indet", !known && s.step !== "done");
  if (known) {
    $("pFill").style.width = ((s.done / s.total) * 100).toFixed(1) + "%";
    const now = performance.now();
    if (speed.step !== s.label) speed = { t: now, done: s.done, rate: 0, step: s.label };
    else if (now - speed.t > 1000) {
      const r = (s.done - speed.done) / ((now - speed.t) / 1000);
      speed = { t: now, done: s.done, rate: speed.rate ? speed.rate * 0.6 + r * 0.4 : r, step: s.label };
    }
    const left = speed.rate > 0 ? Math.round((s.total - s.done) / speed.rate) : 0;
    $("pNums").textContent = `${gb(s.done)} / ${gb(s.total)}` + (speed.rate > 0 ? ` · ${(speed.rate / 1048576).toFixed(1)} MB/s · ${left > 90 ? Math.round(left / 60) + " min" : left + " s"} left` : "");
  } else {
    $("pNums").textContent = "";
  }
});
listen("prep-done", ({ payload: o }) => {
  running = false;
  $("prog").classList.remove("show");
  const os = $("target").value.split("-")[0];
  $("dTitle").textContent = "Your USB is ready";
  $("dText").textContent = `Everything was written to ${o.root} and checked (${Math.round(o.seconds / 60) || 1} min).`;
  $("dProg").textContent = o.app ? PROGRAM[os] : `Stowaway/${SCRIPT[os]}`;
  $("dNote").textContent = mode === "agent" ? "Then pick a work folder and give the agent a task." : "The chat opens when the model is loaded.";
  $("dNotes").innerHTML = (o.notes || []).map((n) => `<li class="warn"><span>${esc(n)}</span></li>`).join("");
  $("done").dataset.root = o.root;
  $("done").dataset.drive = o.root;
  $("done").classList.add("show");
  loadDrives();
});
listen("prep-error", ({ payload: e }) => {
  running = false;
  $("prog").classList.remove("show");
  dialog.message(String(e), { title: "The USB was not finished", kind: "error" });
  loadDrives();
});
$("pCancel").onclick = () => {
  $("pCancel").disabled = true;
  $("pLabel").textContent = "Stopping…";
  invoke("cancel");
};
$("dOpen").onclick = () => invoke("open_path", { path: $("done").dataset.root });
$("dEject").onclick = async () => {
  const letter = $("done").dataset.drive;
  try {
    await invoke("eject", { letter });
    $("dText").textContent = "You can remove the USB drive now.";
    loadDrives();
  } catch (e) {
    $("dText").textContent = String(e);
  }
};
$("dClose").onclick = () => $("done").classList.remove("show");

function showSummary() {
  const c = lastCalc;
  $("sumTitle").textContent = `Write ${gb(c.total)} to ${c.d.display}?`;
  $("sumText").textContent = c.formatting
    ? `${c.d.diskName} will be erased and formatted as exFAT, then these files are written:`
    : `These files are added to ${c.d.diskName} in a Stowaway folder. Your existing files are kept.`;
  $("sumTable").innerHTML =
    c.parts.map(([n, v]) => `<tr><td>${esc(n)}</td><td>${gb(v)}</td></tr>`).join("") +
    `<tr class="t"><td>Total to write</td><td>${gb(c.total)}</td></tr>` +
    `<tr><td>Free on the USB afterwards</td><td>${gb(c.after)}</td></tr>`;
  $("sumWarns").innerHTML = c.warnHtml;
  $("sumOk").textContent = c.formatting ? "Continue" : `Write ${gb(c.total)}`;
  $("summary").classList.add("show");
}

// ---------- advanced settings ----------
const ADV_DEFAULTS = { aCtx: "16384", aNgl: "Auto", aPort: "18080", aLabel: "STOWAWAY", aToken: "", aBuild: "latest", aOnline: true };
const advFields = Object.keys(ADV_DEFAULTS);
let adv = { ...ADV_DEFAULTS };
try {
  const saved = JSON.parse(localStorage.getItem("stowaway.adv") || "{}");
  for (const k of advFields) if (k !== "aToken" && k in saved) adv[k] = saved[k];
} catch {}
const advLoad = (v) => advFields.forEach((k) => { const el = $(k); if (el.type === "checkbox") el.checked = v[k]; else el.value = v[k]; });
$("advBtn").onclick = () => { advLoad(adv); $("adv").classList.add("show"); };
$("aCancel").onclick = () => $("adv").classList.remove("show");
$("aReset").onclick = () => advLoad(ADV_DEFAULTS);
$("aSave").onclick = () => {
  const port = Number($("aPort").value);
  if (!Number.isInteger(port) || port < 1024 || port > 65535) { $("aPort").style.borderColor = "var(--danger)"; $("aPort").focus(); return; }
  $("aPort").style.borderColor = "";
  advFields.forEach((k) => { const el = $(k); adv[k] = el.type === "checkbox" ? el.checked : el.value; });
  try {
    const { aToken, ...keep } = adv;
    localStorage.setItem("stowaway.adv", JSON.stringify(keep));
  } catch {}
  $("adv").classList.remove("show");
  loadPackages();
  render();
};

// ---------- wiring ----------
document.querySelectorAll(".mode").forEach((m) => m.addEventListener("click", () => { mode = m.dataset.mode; loadPackages(); render(); }));
["drive", "format", "screen", "hist", "chatUi"].forEach((id) => $(id).addEventListener("change", render));
$("drive").addEventListener("change", inspectDrive);
["target", "accel"].forEach((id) => $(id).addEventListener("change", () => { loadPackages(); render(); }));
$("srcHf").onclick = () => { source = "hf"; $("srcHf").classList.add("on"); $("srcLocal").classList.remove("on"); $("hfBox").hidden = false; $("localBox").hidden = true; };
$("srcLocal").onclick = () => { source = "local"; $("hits").hidden = true; $("srcLocal").classList.add("on"); $("srcHf").classList.remove("on"); $("hfBox").hidden = true; $("localBox").hidden = false; };
$("fetch").onclick = find;
$("link").addEventListener("keydown", (e) => { if (e.key === "Enter") find(); });
$("browse").onclick = browse;
$("refresh").onclick = loadDrives;
$("go").onclick = showSummary;
$("sumCancel").onclick = () => $("summary").classList.remove("show");
$("sumOk").onclick = () => {
  $("summary").classList.remove("show");
  if ($("format").checked) {
    const d = drive();
    $("cText").textContent = `Everything on ${d.diskName} (${d.display}, ${gb(d.diskSize)}) will be erased and the drive formatted as exFAT. This can't be undone.`;
    $("cInput").value = "";
    $("cInput").placeholder = d.confirm;
  $("cLabel").textContent = d.device ? `Type ${d.confirm} (the disk's name) to confirm` : "Type the drive letter to confirm";
    $("cInput").style.borderColor = "";
    $("confirm").classList.add("show");
    $("cInput").focus();
  } else prepare();
};
$("cCancel").onclick = () => $("confirm").classList.remove("show");
$("cOk").onclick = () => {
  const d = drive();
  if ($("cInput").value.trim().toUpperCase().replace(":", "") !== d.confirm.toUpperCase()) { $("cInput").style.borderColor = "var(--danger)"; return; }
  $("confirm").classList.remove("show");
  prepare();
};
window.addEventListener("beforeunload", (e) => { if (running) e.preventDefault(); });

render();
loadDrives();
// The target system starts as the one the builder runs on.
invoke("own_target")
  .then((t) => {
    if ($("target").querySelector(`option[value="${t}"]`)) $("target").value = t;
  })
  .catch(() => {})
  .finally(() => {
    render();
    loadPackages();
  });
