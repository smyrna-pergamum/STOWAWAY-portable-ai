// Stowaway program UI. The Rust side starts llama.cpp and Stowaway Agent; this page shows them.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

let INFO = null; // info() from Rust
let agentMode = true;
let webuiMode = false; // chat in Open WebUI
let agentReady = false;
let modelReady = false;
let folder = null;
let session = null; // id
let sessions = []; // [{id, title}]
let models = []; // [{id, providerID, name, free}]
let pageCtx = null; // {url,title,text}
let attached = []; // [{name,path,kind,chars,cut,text}]
let polling = null;
let lastRender = "";
let tab = "work";

// ---------- theme (saved on the USB) ----------
const THEME = {
  order: ["system", "light", "dark"],
  label: { system: "System", light: "Light", dark: "Dark" },
  icon: {
    system: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>',
    light: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>',
    dark: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/></svg>',
  },
  mode: "system",
  apply() {
    if (this.mode === "system") document.documentElement.removeAttribute("data-theme");
    else document.documentElement.setAttribute("data-theme", this.mode);
    document.querySelectorAll(".theme-btn").forEach((b) => {
      b.innerHTML = this.icon[this.mode] + "<span>" + this.label[this.mode] + "</span>";
      b.title = "Theme: " + this.label[this.mode];
    });
    invoke("set_theme", { mode: this.mode }).catch(() => {});
  },
};
document.querySelector(".theme-btn").onclick = () => {
  THEME.mode = THEME.order[(THEME.order.indexOf(THEME.mode) + 1) % 3];
  THEME.apply();
  invoke("save_setting", { key: "theme", value: THEME.mode });
};

// ---------- small markdown ----------
function md(text) {
  const parts = String(text ?? "").split(/```/);
  return parts
    .map((p, i) => {
      if (i % 2) return `<pre><code>${esc(p.replace(/^[\w-]*\n/, ""))}</code></pre>`;
      return esc(p)
        .replace(/`([^`\n]+)`/g, "<code>$1</code>")
        .replace(/\*\*([^*\n]+)\*\*/g, "<b>$1</b>")
        .split(/\n{2,}/)
        .map((para) => (para.trim() ? `<p>${para.replace(/\n/g, "<br>")}</p>` : ""))
        .join("");
    })
    .join("");
}

// ---------- tabs and embedded views ----------
function bounds(el) {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, w: r.width, h: r.height };
}
async function showView(which, url) {
  const host = which === "chat" ? $("chatHost") : $("browserHost");
  if (which !== "chat" && url == null && tabOf(which)?.opened !== true) {
    url = tabOf(which)?.url;
  }
  if (tabOf(which)) tabOf(which).opened = true;
  try {
    await invoke("view_show", { which, url: url ?? null, b: bounds(host) });
  } catch (e) {
    host.querySelector(".placeholder").textContent = String(e);
  }
}
function hideViews() {
  invoke("view_hide", { which: "chat" });
  for (const t of btabs) invoke("view_hide", { which: t.id });
}
function setTab(t) {
  tab = t;
  document.querySelectorAll(".tab").forEach((x) => x.classList.toggle("on", x.dataset.tab === t));
  $("workPane").hidden = !(t === "work" && agentMode);
  $("chatPane").hidden = !(t === "work" && !agentMode);
  $("browserPane").hidden = t !== "browser";
  $("modelsPane").hidden = t !== "models";
  $("main").classList.toggle("nosidebar", !(agentMode && t === "work"));
  $("sidebar").hidden = !(agentMode && t === "work");
  hideViews();
  requestAnimationFrame(() => {
    if (t === "browser") showView(activeTab());
    if (t === "work" && !agentMode && modelReady) showView("chat");
  });
  if (t === "models") loadModelsPane();
}
document.querySelectorAll(".tab").forEach((x) => (x.onclick = () => setTab(x.dataset.tab)));
new ResizeObserver(() => {
  if (tab === "browser") showView(activeTab());
  if (tab === "work" && !agentMode && modelReady) showView("chat");
}).observe(document.body);

// ---------- browser (tabs) ----------
const HOME = "https://duckduckgo.com/";
let btabs = [{ id: "browser", url: HOME, title: "New tab" }];
let bActive = "browser";
let bNext = 2;
const activeTab = () => bActive;
const tabOf = (id) => btabs.find((t) => t.id === id);
function hostName(u) {
  try {
    return new URL(u).hostname.replace(/^www\./, "") || u;
  } catch {
    return u;
  }
}
function renderTabs() {
  $("btabs").innerHTML =
    btabs
      .map(
        (t) => `<div class="btab ${t.id === bActive ? "on" : ""}" role="tab" aria-selected="${t.id === bActive}" data-id="${t.id}" title="${esc(t.url)}">
          <span>${esc(t.title || hostName(t.url))}</span>
          <button type="button" data-close="${t.id}" title="Close tab" aria-label="Close tab">✕</button></div>`
      )
      .join("") + `<button class="add" id="bNew" type="button" title="New tab" aria-label="New tab">+</button>`;
  $("btabs").querySelectorAll(".btab").forEach((el) => (el.onclick = (e) => !e.target.closest("[data-close]") && switchTab(el.dataset.id)));
  $("btabs").querySelectorAll("[data-close]").forEach((el) => (el.onclick = () => closeTab(el.dataset.close)));
  $("bNew").onclick = () => newTab();
  const t = tabOf(bActive);
  if (t && document.activeElement !== $("url")) $("url").value = t.url;
}
function switchTab(id) {
  if (id === bActive) return;
  invoke("view_hide", { which: bActive });
  bActive = id;
  renderTabs();
  if (tab === "browser") showView(id);
}
function newTab(url) {
  const id = `browser-${bNext++}`;
  btabs.push({ id, url: url || HOME, title: url ? hostName(url) : "New tab" });
  invoke("view_hide", { which: bActive });
  bActive = id;
  renderTabs();
  if (tab !== "browser") setTab("browser");
  else showView(id, url || HOME);
  if (!url) {
    // A new page takes the keyboard; give it back to the address bar.
    setTimeout(async () => {
      await invoke("focus_main").catch(() => {});
      $("url").focus();
      $("url").select();
    }, 350);
  }
}
function closeTab(id) {
  const i = btabs.findIndex((t) => t.id === id);
  if (i < 0) return;
  invoke("view_close", { which: id });
  btabs.splice(i, 1);
  if (!btabs.length) {
    // The last tab closed: a fresh one takes its place.
    btabs.push({ id: `browser-${bNext++}`, url: HOME, title: "New tab" });
  }
  if (id === bActive) {
    bActive = btabs[Math.min(i, btabs.length - 1)].id;
    if (tab === "browser") showView(bActive, tabOf(bActive).url);
  }
  renderTabs();
}
renderTabs();
listen("view-title", ({ payload }) => {
  const t = tabOf(payload.which);
  if (t && payload.title) {
    t.title = payload.title;
    renderTabs();
  }
});
listen("view-new-tab", ({ payload }) => payload.url && newTab(payload.url));
document.addEventListener("keydown", (e) => {
  if (tab !== "browser" || !(e.ctrlKey || e.metaKey)) return;
  if (e.key === "t") { e.preventDefault(); newTab(); }
  if (e.key === "w") { e.preventDefault(); closeTab(bActive); }
});

function go() {
  let u = $("url").value.trim();
  if (!u) return;
  if (!/^[a-z]+:\/\//i.test(u)) u = /\s/.test(u) || !u.includes(".") ? "https://duckduckgo.com/?q=" + encodeURIComponent(u) : "https://" + u;
  $("url").value = u;
  const t = tabOf(bActive);
  if (t) t.url = u;
  showView(bActive, u);
}
$("url").addEventListener("keydown", (e) => e.key === "Enter" && go());
$("bBack").onclick = () => invoke("view_nav", { which: bActive, action: "back" });
$("bFwd").onclick = () => invoke("view_nav", { which: bActive, action: "forward" });
$("bReload").onclick = () => invoke("view_nav", { which: bActive, action: "reload" });
listen("view-url", ({ payload }) => {
  const t = tabOf(payload.which);
  if (!t || !payload.url) return;
  t.url = payload.url;
  if (payload.which === bActive && document.activeElement !== $("url")) $("url").value = payload.url;
  renderTabs();
});
$("toAgent").onclick = async () => {
  $("toAgent").disabled = true;
  try {
    pageCtx = await invoke("page_text", { which: bActive });
    $("pageChip").textContent = "Page: " + (pageCtx.title || pageCtx.url).slice(0, 60) + "  ✕";
    $("pageChip").hidden = false;
    setTab("work");
    $("prompt").focus();
  } catch (e) {
    await dialog.message(String(e), { title: "Stowaway", kind: "warning" });
  }
  $("toAgent").disabled = false;
};
$("pageChip").onclick = () => { pageCtx = null; $("pageChip").hidden = true; };

// ---------- attachments ----------
function renderFiles() {
  $("files").innerHTML = attached
    .map((f, i) => `<button class="chip file" data-i="${i}" title="${esc(f.path)}
${f.chars.toLocaleString()} characters${f.cut ? " (only the start is sent)" : ""}. Click to remove.">${esc(f.kind)}: ${esc(f.name.slice(0, 50))}  ✕</button>`)
    .join("");
}
$("files").onclick = (e) => {
  const b = e.target.closest("button[data-i]");
  if (b) { attached.splice(+b.dataset.i, 1); renderFiles(); }
};
async function attachFiles(paths) {
  const bad = [];
  for (const path of paths) {
    if (attached.some((f) => f.path === path)) continue;
    try { attached.push(await invoke("read_attachment", { path })); } catch (e) { bad.push(String(e)); }
  }
  renderFiles();
  if (bad.length) await dialog.message(bad.join("\n"), { title: "Some files were not attached", kind: "warning" });
  $("prompt").focus();
}
$("attach").onclick = async () => {
  const p = await dialog.open({
    multiple: true,
    title: "Attach files",
    filters: [
      { name: "Documents and text", extensions: ["pdf", "docx", "txt", "md", "csv", "json", "html", "htm", "xml", "log", "yaml", "yml", "ini", "toml", "py", "js", "ts", "rs", "java", "c", "cpp", "h", "cs", "go", "sql", "sh", "bat", "ps1"] },
      { name: "All files", extensions: ["*"] },
    ],
  });
  if (p) await attachFiles(Array.isArray(p) ? p : [p]);
};
listen("tauri://drag-drop", ({ payload }) => {
  if (tab === "work" && payload?.paths?.length) attachFiles(payload.paths);
});

// ---------- agent ----------
const api = (method, path, body) => invoke("agent", { method, path, body: body ?? null });
const loc = () => "location%5Bdirectory%5D=" + encodeURIComponent(folder);

async function pickFolder() {
  const p = await dialog.open({ directory: true, multiple: false, title: "Choose a work folder" });
  if (p) openFolder(p);
}
function openFolder(p) {
  folder = p;
  invoke("remember_folder", { path: p });
  const name = p.split(/[\\/]/).filter(Boolean).pop() || p;
  $("folderName").textContent = name;
  $("folderPath").textContent = p;
  $("welcome").hidden = true;
  session = null;
  sessions = [];
  renderSessions();
  renderConvo([]);
  if (INFO?.package?.startScreen === "terminal") {
    invoke("open_terminal", { folder: p }).catch((e) => dialog.message(String(e), { title: "Stowaway", kind: "error" }));
  }
  if (agentReady) loadSessions();
}
$("pick").onclick = pickFolder;
$("folderBox").onclick = showWelcome;

async function loadSessions() {
  try {
    const r = await api("GET", "/api/session?" + loc());
    const list = (r?.data ?? r ?? []).filter((s) => !s.location?.directory || s.location.directory === folder);
    sessions = list.slice(0, 15).map((s) => ({ id: s.id, title: s.title || "Untitled session" }));
  } catch {
    sessions = [];
  }
  renderSessions();
}
function renderSessions() {
  $("sessions").innerHTML = sessions.length
    ? sessions.map((s) => `<li class="click ${s.id === session ? "on" : ""}" data-id="${esc(s.id)}" title="${esc(s.title)}">${esc(s.title)}</li>`).join("")
    : `<li class="muted">No sessions yet</li>`;
  $("sessions").querySelectorAll("[data-id]").forEach((li) => (li.onclick = () => selectSession(li.dataset.id)));
}
async function selectSession(id) {
  session = id;
  renderSessions();
  lastRender = "";
  await refresh();
  startPolling();
}
$("newSession").onclick = () => {
  session = null;
  renderSessions();
  renderConvo([]);
  $("prompt").focus();
};

async function ensureSession(title) {
  if (session) return session;
  const s = await api("POST", "/api/session", { location: { directory: folder }, title: title.slice(0, 60) });
  session = s.id ?? s.data?.id;
  sessions.unshift({ id: session, title: title.slice(0, 60) });
  renderSessions();
  const pick = $("modelPick").value;
  if (pick && !pick.startsWith("local/")) await setSessionModel();
  return session;
}
async function setSessionModel() {
  if (!session || !$("modelPick").value) return;
  const [providerID, ...rest] = $("modelPick").value.split("/");
  try {
    await api("POST", `/api/session/${session}/model`, { model: { providerID, id: rest.join("/") } });
  } catch (e) {
    console.warn(e);
  }
}
$("modelPick").onchange = setSessionModel;

async function send() {
  const text = $("prompt").value.trim();
  if (!text || !agentReady || !folder) return;
  $("send").disabled = true;
  try {
    await ensureSession(text);
    let full = text;
    if (pageCtx) {
      full += `\n\n---\nContext: the user attached this web page.\nTitle: ${pageCtx.title}\nURL: ${pageCtx.url}\n\n${pageCtx.text}`;
      pageCtx = null;
      $("pageChip").hidden = true;
    }
    for (const f of attached) {
      full += `

---
Attached file: ${f.name} (${f.kind})
Path: ${f.path}
${f.cut ? `Only the first ${f.text.length} of ${f.chars} characters are shown here; read the file itself for the rest.
` : ""}
${f.text}`;
    }
    attached = [];
    renderFiles();
    await api("POST", `/api/session/${session}/prompt`, { text: full });
    $("prompt").value = "";
    busy = true;
    lastRender = "";
    await refresh();
    startPolling();
  } catch (e) {
    await dialog.message(String(e), { title: "The task was not sent", kind: "error" });
  }
  $("send").disabled = false;
}
$("send").onclick = send;
$("prompt").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    send();
  }
});
$("stopTask").onclick = () => session && api("POST", `/api/session/${session}/interrupt`).catch(() => {});

let busy = false;
let perms = [];
function startPolling() {
  if (polling) return;
  polling = setInterval(async () => {
    if (!session) return;
    await refresh();
    if (!busy && !perms.length) {
      clearInterval(polling);
      polling = null;
    }
  }, 1200);
}

async function refresh() {
  if (!session) return;
  try {
    const [m, p] = await Promise.all([
      // Newest 200 messages; shown oldest first.
      api("GET", `/api/session/${session}/message?order=desc&limit=200`),
      api("GET", `/api/session/${session}/permission`).catch(() => ({ data: [] })),
    ]);
    const msgs = [...(m?.data ?? m ?? [])].sort((a, b) => (a.time?.created ?? 0) - (b.time?.created ?? 0) || String(a.id).localeCompare(String(b.id)));
    perms = p?.data ?? p ?? [];
    const last = msgs[msgs.length - 1];
    busy = !!last && last.type !== "idle";
    renderConvo(msgs);
    loadChanged();
  } catch (e) {
    console.warn(e);
  }
}

function toolCard(part) {
  const st = part.state ?? {};
  const input = st.input ?? {};
  const name = part.name ?? "tool";
  const target = input.path ?? input.filePath ?? input.command ?? input.url ?? input.pattern ?? input.query ?? "";
  const status = { streaming: "preparing", running: "running", completed: "done", error: "failed" }[st.status] ?? st.status ?? "";
  const icon = { read: "\u{1F4C4}", edit: "✏️", write: "✏️", shell: "▶", bash: "▶", webfetch: "\u{1F310}", websearch: "\u{1F50E}", glob: "\u{1F50D}", grep: "\u{1F50D}" }[name] ?? "⚙";
  let body = "";
  if ((name === "edit" || name === "write") && (input.oldString != null || input.newString != null || input.content != null)) {
    const del = input.oldString ? String(input.oldString).split("\n").map((l) => `<div class="d">- ${esc(l)}</div>`).join("") : "";
    const add = String(input.newString ?? input.content ?? "").split("\n").slice(0, 80).map((l) => `<div class="a">+ ${esc(l)}</div>`).join("");
    body = `<div class="diff">${del}${add}</div>`;
  } else if (st.status === "completed" || st.status === "error") {
    const out = (st.content ?? []).map((c) => c.text ?? c.output ?? "").join("\n").trim() || st.error?.message || "";
    if (out && name !== "read") body = `<div class="out" hidden>${esc(out.slice(0, 6000))}</div>`;
  }
  return `<div class="tool"><div class="head">${icon} ${esc(name[0].toUpperCase() + name.slice(1))} <code>${esc(String(target).slice(0, 200))}</code><span class="st ${st.status === "error" ? "bad" : ""}">${esc(status)}</span></div>${body}</div>`;
}

function permCard(p) {
  const what = { edit: "The agent wants to change a file", shell: "The agent wants to run a command", webfetch: "The agent wants to open a web page", websearch: "The agent wants to search the web", external_directory: "The agent wants to use a folder outside the work folder" }[p.action] ?? `The agent asks for permission: ${p.action}`;
  return `<div class="ask"><b>${esc(what)}</b><pre>${esc((p.resources ?? []).join("\n") || p.message || "")}</pre><div class="acts">
    <button class="primary sm" data-perm="${esc(p.id)}" data-d="once">Allow once</button>
    <button class="btn sm" data-perm="${esc(p.id)}" data-d="always">Always allow in this folder</button>
    <button class="btn sm danger-btn" data-perm="${esc(p.id)}" data-d="reject">Don't allow</button></div></div>`;
}

function renderConvo(msgs) {
  let html = "";
  for (const m of msgs) {
    if (m.type === "user") {
      const all = String(m.text ?? "");
      const t = all.split(/\n\n---\n(?:Context: the user attached this web page\.|Attached file: )/)[0];
      const files = [...all.matchAll(/\n\n---\nAttached file: (.+) \((\w+)\)\n/g)].map((x) => `<span class="chip file">${esc(x[2])}: ${esc(x[1])}</span>`);
      if (all.includes("\n\n---\nContext: the user attached this web page.")) files.unshift(`<span class="chip page">Web page</span>`);
      html += `<div class="msg-user">${esc(t)}${files.length ? `<div class="files" style="margin-top:6px">${files.join("")}</div>` : ""}</div>`;
    } else if (m.type === "assistant") {
      for (const c of m.content ?? []) {
        if (c.type === "text" && c.text?.trim()) html += `<div class="msg-ai">${md(c.text)}</div>`;
        else if (c.type === "tool") html += toolCard(c);
      }
    } else if (m.type === "shell") {
      html += `<div class="tool"><div class="head">▶ Run <code>${esc(m.command)}</code><span class="st">${esc(m.status)}</span></div></div>`;
    } else if (m.type === "idle" && m.outcome === "failed") {
      html += `<div class="msg-ai err">${esc(m.error?.message ?? "The task stopped with an error.")}</div>`;
    } else if (m.type === "idle" && m.outcome === "interrupted") {
      html += `<div class="msg-ai" style="color:var(--ink-3)">Stopped.</div>`;
    }
  }
  for (const p of perms) html += permCard(p);
  if (busy && !perms.length) html += `<div class="thinking"><span class="spin"></span>Working… <span id="slowNote"></span></div>`;
  if (!msgs.length && !busy) {
    html = folder
      ? `<div class="empty"><b>What should the agent do?</b>For example: “Explain this project”, “Find why the tests fail and fix it”, or “Add a README”. Without a graphics card the first answer can take a few minutes.</div>`
      : `<div class="empty"><b>No folder yet</b>Pick a work folder to start.</div>`;
  }
  if (html === lastRender) return;
  lastRender = html;
  const c = $("convo");
  const atBottom = c.scrollHeight - c.scrollTop - c.clientHeight < 80;
  c.innerHTML = html;
  if (atBottom) c.scrollTop = c.scrollHeight;
  c.querySelectorAll(".tool .head").forEach((h) => (h.onclick = () => { const o = h.parentElement.querySelector(".out"); if (o) o.hidden = !o.hidden; }));
  c.querySelectorAll("[data-perm]").forEach((b) => (b.onclick = async () => {
    b.closest(".ask").querySelectorAll("button").forEach((x) => (x.disabled = true));
    try {
      await api("POST", `/api/session/${session}/permission/${b.dataset.perm}/reply`, { decision: b.dataset.d });
    } catch (e) {
      dialog.message(String(e), { title: "Stowaway", kind: "error" });
    }
    lastRender = "";
    refresh();
    startPolling();
  }));
  $("stopTask").hidden = !busy;
}

async function loadChanged() {
  if (!session) return;
  try {
    const r = await api("GET", `/api/session/${session}/diff`);
    const files = (r?.data ?? r ?? []).map((f) => f.file ?? f.path ?? f.filePath).filter(Boolean);
    $("changed").innerHTML = files.length
      ? files.map((f) => `<li class="click" data-path="${esc(f)}" title="Open ${esc(f)}">${esc(f.replace(folder, "").replace(/^[\\/]/, ""))} <span class="mod">M</span></li>`).join("")
      : `<li class="muted">Nothing changed yet</li>`;
  } catch {}
}

$("changed").onclick = async (e) => {
  const li = e.target.closest("li[data-path]");
  if (!li || !folder) return;
  try {
    const url = await invoke("open_file", { folder, path: li.dataset.path });
    if (url) newTab(url);
  } catch (err) {
    await dialog.message(String(err), { title: "Stowaway", kind: "warning" });
  }
};

// ---------- models and API keys ----------
const POPULAR = ["openai", "anthropic", "google", "openrouter", "groq", "mistral", "deepseek", "xai", "togetherai", "fireworks-ai", "cerebras", "huggingface"];
async function loadModels() {
  if (!agentReady) return;
  try {
    const r = await api("GET", "/api/model?" + (folder ? loc() : ""));
    models = (r?.data ?? []).map((m) => {
      const cost = Array.isArray(m.cost) ? m.cost : [];
      const free = cost.every((x) => !(x.input || x.output));
      return { id: m.id, providerID: m.providerID, name: m.name || m.id, free };
    });
  } catch {
    models = [];
  }
  const cur = $("modelPick").value;
  const local = models.filter((m) => m.providerID === "local");
  const online = models.filter((m) => m.providerID !== "local");
  const opt = (m) => `<option value="${esc(m.providerID + "/" + m.id)}">${esc(m.name)}${m.providerID !== "local" ? (m.free ? " · free" : " · " + m.providerID) : ""}</option>`;
  $("modelPick").innerHTML =
    `<optgroup label="On this USB (offline)">${local.map(opt).join("")}</optgroup>` +
    (online.length ? `<optgroup label="Online (needs internet)">${online.map(opt).join("")}</optgroup>` : "");
  if (cur && [...$("modelPick").options].some((o) => o.value === cur)) $("modelPick").value = cur;
}

async function loadModelsPane() {
  await loadModels();
  $("modelList").innerHTML = models.length
    ? models.map((m) => `<div><span class="nm">${esc(m.name)}</span><small>${esc(m.providerID === "local" ? "on this USB · offline" : m.providerID)}</small>${m.free ? '<span class="tag ok">free</span>' : ""}</div>`).join("")
    : `<div><span class="nm muted">${agentMode ? "The agent is starting…" : "Online models and API keys are used in Agent mode."}</span></div>`;
  const only = !!INFO?.package?.onlyUsbModel;
  $("onlyUsbNote").hidden = !only;
  $("keysBox").hidden = only || !agentMode;
  if (only || !agentReady) return;
  try {
    const r = await api("GET", "/api/integration");
    const list = (r?.data ?? []).filter((i) => i.methods?.some((m) => m.type === "key") && !["local", "ollama", "lmstudio"].includes(i.id));
    list.sort((a, b) => (POPULAR.indexOf(a.id) + 1 || 999) - (POPULAR.indexOf(b.id) + 1 || 999) || a.name.localeCompare(b.name));
    const sel = $("keyProvider").value;
    $("keyProvider").innerHTML =
      `<optgroup label="Popular">${list.filter((i) => POPULAR.includes(i.id)).map((i) => `<option value="${esc(i.id)}">${esc(i.name)}</option>`).join("")}</optgroup>` +
      `<optgroup label="All providers">${list.filter((i) => !POPULAR.includes(i.id)).map((i) => `<option value="${esc(i.id)}">${esc(i.name)}</option>`).join("")}</optgroup>`;
    if (sel) $("keyProvider").value = sel;
    const conn = list.filter((i) => (i.connections ?? []).length);
    $("connected").innerHTML = conn.length
      ? conn.map((i) => `<div><span class="nm">${esc(i.name)}</span><span class="tag ok">key saved</span></div>`).join("")
      : `<div><span class="nm muted">None yet</span></div>`;
  } catch (e) {
    $("keyMsg").textContent = String(e);
  }
}
$("keySave").onclick = async () => {
  const id = $("keyProvider").value, key = $("keyValue").value.trim();
  if (!id || !key) return;
  $("keySave").disabled = true;
  try {
    await api("POST", `/api/integration/${encodeURIComponent(id)}/connect/key`, { key });
    $("keyValue").value = "";
    $("keyMsg").textContent = "Saved. The provider's models now appear in the model list.";
    await loadModelsPane();
  } catch (e) {
    $("keyMsg").textContent = String(e);
  }
  $("keySave").disabled = false;
};

// ---------- start-up ----------
function showWelcome() {
  if (!agentMode) return;
  const recent = (INFO?.settings?.recent ?? []).slice(0, 5);
  $("recent").hidden = !recent.length;
  $("recent").innerHTML = recent.map((p) => `<div data-p="${esc(p)}"><span>${esc(p.split(/[\\/]/).filter(Boolean).pop())}</span><small>${esc(p)}</small></div>`).join("");
  $("recent").querySelectorAll("[data-p]").forEach((d) => (d.onclick = () => openFolder(d.dataset.p)));
  $("welcome").hidden = false;
  updateChecks();
}
let tools = null;
function updateChecks() {
  const c = [];
  c.push(modelReady ? ["y", "Model loaded"] : ["w", "Model loading"]);
  c.push(agentReady ? ["y", "Agent ready"] : ["w", "Agent starting"]);
  if (tools) {
    c.push([tools.git ? "y" : "n", tools.git ? "Git found" : "No Git"]);
    c.push([tools.online ? "y" : "n", tools.online ? "Internet" : "Offline"]);
  }
  $("checks").innerHTML = c.map(([k, t]) => `<span class="${k}">${t}</span>`).join("");
}

listen("status", ({ payload: s }) => {
  if (s.phase === "error") {
    $("bootView").hidden = false;
    $("welcome").hidden = true;
    hideViews();
    $("bootBar").hidden = true;
    $("bootTitle").textContent = "Stowaway could not start";
    $("bootText").innerHTML = `<span class="error">${esc(s.text)}</span>`;
    // Only say the model stopped when it did (Open WebUI can fail while the model runs).
    if (!modelReady) {
      $("mDot").className = "dot bad";
      $("mStatus").textContent = "Model: stopped";
    }
    return;
  }
  if (s.phase === "model") {
    $("bootText").textContent = s.text;
    $("mStatus").textContent = "Model: " + s.text.replace(/….*$/, "…");
  }
  if (s.phase === "agent") $("aStatus").textContent = "Agent: starting…";
  if (s.phase === "webui") $("bootText").textContent = s.text;
  if (s.phase === "ready") {
    if (webuiMode) {
      $("bootView").hidden = true;
      if (tab === "work") showView("chat");
    }
    if (agentMode) {
      agentReady = true;
      $("aStatus").textContent = "Agent: ready";
      updateChecks();
      loadModels();
      if (folder) loadSessions();
    }
  }
});
listen("model-ready", ({ payload: m }) => {
  modelReady = true;
  $("mDot").className = "dot ok";
  // In chat mode the chat page shows the model's name; the status bar keeps to the essentials.
  $("mStatus").textContent = agentMode ? `Model: ${m.name} · ${m.backend}` : `Model ready · ${m.backend}`;
  $("mStatus").title = m.name;
  $("switchModel").hidden = (INFO?.package?.models?.length ?? 0) < 2;
  updateChecks();
  if (webuiMode) {
    // Open WebUI starts next; the chat shows when it is ready.
    $("bootTitle").textContent = "Starting Open WebUI";
    $("bootText").textContent = "Open WebUI starts after the model. This takes a minute or two from a USB stick.";
    return;
  }
  $("bootView").hidden = true;
  if (agentMode) {
    if (!folder) showWelcome();
  } else if (tab === "work") {
    showView("chat");
  }
});

// ---------- several models on one USB ----------
function showPicker() {
  const pkg = INFO.package;
  const free = INFO.freeMemory || 0;
  const last = INFO.settings?.model;
  const lastIdx = Math.max(0, pkg.models.findIndex((m) => m.file === last));
  const def = last ? lastIdx : Math.max(0, pkg.models.findIndex((m) => m.default));
  $("pickList").innerHTML = pkg.models
    .map((m, i) => {
      const need = (m.size || 0) * (1 + 0.03 * (pkg.server.ctx / 1024)) + 512 * 1048576;
      const tight = free && need > free;
      const note = [`${((m.size || 0) / 1073741824).toFixed(1)} GB`, m.tools ? "tool use" : "", i === def ? (last ? "used last time" : "default") : ""].filter(Boolean).join(" · ");
      return `<div data-i="${i}" class="${i === def ? "last" : ""}" tabindex="0"><b>${esc(m.name)}</b><small class="${tight ? "tight" : ""}">${esc(note)}${tight ? " · may not fit in free memory" : ""}</small></div>`;
    })
    .join("");
  $("pickList").querySelectorAll("[data-i]").forEach((d) => {
    const go = () => pickModel(+d.dataset.i);
    d.onclick = go;
    d.onkeydown = (e) => e.key === "Enter" && go();
  });
  hideViews();
  $("welcome").hidden = true;
  $("pickView").hidden = false;
}
let booted = false;
async function pickModel(i) {
  $("pickView").hidden = true;
  $("bootView").hidden = false;
  $("bootBar").hidden = false;
  $("bootTitle").textContent = "Starting Stowaway";
  $("bootText").textContent = "Loading the model…";
  if (!booted) {
    booted = true;
    await invoke("boot", { model: i });
    return;
  }
  modelReady = false;
  agentReady = false;
  $("mDot").className = "dot";
  $("mStatus").textContent = "Model: starting…";
  $("aStatus").textContent = agentMode ? "Agent: waiting for the model" : "";
  $("switchModel").hidden = true;
  try {
    await invoke("switch_model", { model: i });
  } catch (e) {
    await dialog.message(String(e), { title: "Stowaway", kind: "error" });
  }
}
$("switchModel").onclick = () => !agentBusy() && showPicker();
const agentBusy = () => {
  if (!busy) return false;
  dialog.message("The agent is still working. Stop the task first, then change the model.", { title: "Stowaway", kind: "info" });
  return true;
};

$("quit").onclick = () => invoke("quit");

(async function start() {
  INFO = await invoke("info");
  THEME.mode = INFO.settings?.theme ?? "system";
  THEME.apply();
  if (INFO.error) {
    $("bootBar").hidden = true;
    $("bootTitle").textContent = "Stowaway could not start";
    $("bootText").innerHTML = `<span class="error">${esc(INFO.error)}</span>`;
    $("mStatus").textContent = "Model: not started";
    $("mDot").className = "dot bad";
    return;
  }
  const pkg = INFO.package;
  agentMode = pkg.mode === "agent";
  webuiMode = !agentMode && pkg.chatUi === "openwebui";
  $("tabWork").textContent = agentMode ? "Agent" : "Chat";
  $("tabModels").hidden = !agentMode;
  $("logStatus").textContent = pkg.sessionLogs === "temp" ? "Logs: temporary session" : "Logs: saved on USB";
  $("aStatus").textContent = agentMode ? "Agent: waiting for the model" : "";
  const first = pkg.models.find((m) => m.file === INFO.settings?.model) ?? pkg.models.find((m) => m.default) ?? pkg.models[0];
  const need = (first?.size ?? 0) * (1 + 0.03 * (pkg.server.ctx / 1024)) + 512 * 1048576;
  if (pkg.models.length < 2 && INFO.freeMemory && need > INFO.freeMemory) {
    $("bootText").textContent = `This model needs about ${(need / 1073741824).toFixed(1)} GB of memory; this computer has ${(INFO.freeMemory / 1073741824).toFixed(1)} GB free. Close other programs if loading fails.`;
  }
  setTab("work");
  renderConvo([]);
  invoke("check_tools").then((t) => {
    tools = t;
    $("netStatus").textContent = t.online ? "Internet: connected" : "Internet: offline";
    $("offlineBar").hidden = !!t.online;
    updateChecks();
  });
  if (pkg.models.length > 1) {
    $("bootView").hidden = true;
    showPicker();
    return;
  }
  booted = true;
  await invoke("boot", { model: null });
})();
window.addEventListener("online", () => { $("offlineBar").hidden = true; $("netStatus").textContent = "Internet: connected"; });
window.addEventListener("offline", () => { $("offlineBar").hidden = false; $("netStatus").textContent = "Internet: offline"; });
