"use strict";

/* Psiphon for Linux — Option 2 + Logs UI.
   Talks to the Rust backend via window.__TAURI__ (withGlobalTauri).
   In a plain browser it falls back to simulated core notices for preview. */

const REGIONS = [
  ["AT", "Austria", "🇦🇹"], ["AU", "Australia", "🇦🇺"], ["BE", "Belgium", "🇧🇪"],
  ["BR", "Brazil", "🇧🇷"], ["CA", "Canada", "🇨🇦"], ["CH", "Switzerland", "🇨🇭"],
  ["CZ", "Czechia", "🇨🇿"], ["DE", "Germany", "🇩🇪"], ["DK", "Denmark", "🇩🇰"],
  ["ES", "Spain", "🇪🇸"], ["FR", "France", "🇫🇷"], ["GB", "United Kingdom", "🇬🇧"],
  ["ID", "Indonesia", "🇮🇩"], ["IE", "Ireland", "🇮🇪"], ["IN", "India", "🇮🇳"],
  ["IT", "Italy", "🇮🇹"], ["JP", "Japan", "🇯🇵"], ["LT", "Lithuania", "🇱🇹"],
  ["NL", "Netherlands", "🇳🇱"], ["NO", "Norway", "🇳🇴"], ["PL", "Poland", "🇵🇱"],
  ["RO", "Romania", "🇷🇴"], ["RS", "Serbia", "🇷🇸"], ["SE", "Sweden", "🇸🇪"],
  ["SG", "Singapore", "🇸🇬"], ["US", "United States", "🇺🇸"],
];

const tauri = window.__TAURI__ || null;
const invoke = tauri ? tauri.core.invoke : null;
const listen = tauri ? tauri.event.listen : null;

const $ = (id) => document.getElementById(id);
const appEl = $("app");

const state = {
  status: "disconnected", // disconnected | connecting | connected
  region: localStorage.getItem("region") || "", // "" = Fastest Region
  pendingRegion: "",
  systemProxy: localStorage.getItem("systemProxy") !== "0",
  tunMode: localStorage.getItem("tunMode") === "1",
  connectedSince: null,
  actualRegion: "", // real egress country reported by the core
  bytes: { sent: 0, received: 0, lastSent: null, lastReceived: null, lastTime: null, speedUp: 0, speedDown: 0 },
  trafficStatsSeen: false,
  timer: null,
  simTimers: [],
};

function regionName(code) {
  if (!code) return "Fastest Region";
  const found = REGIONS.find(([c]) => c === code);
  return found ? found[1] : code;
}
function regionLabel(code) {
  const found = REGIONS.find(([c]) => c === code);
  return found ? `${found[2]} ${found[1]}` : code;
}
function renderActualRegion() {
  const code = state.actualRegion || state.region;
  $("stat-region").textContent = code ? regionLabel(code) : "Fastest Region";
  const line = $("connected-region");
  if (state.status === "connected" && code) {
    line.textContent = regionLabel(code);
    line.classList.remove("hidden");
  } else {
    line.classList.add("hidden");
  }
}

/* ---------- Logs ---------- */
const logView = $("log-view");
const logLines = [];
function isErrorLine(text) {
  // Routine core notices while trying servers are not errors: the core
  // attempts many servers and only needs one to succeed.
  if (/failed to make dial parameters|missing public key|failed to connect to|setSocketBPF/i.test(text)) {
    return false;
  }
  // Genuine failures are explicitly prefixed with ERROR by the backend
  // (helper non-zero exit, packet channel timeout, linkdown after
  // established, core exit). Helper stderr / non-zero exit also count.
  return /^ERROR\b/.test(text) ||
    /\[TUN\] stderr:/.test(text) ||
    /helper exit=(-?\d+)/.test(text) && !/helper exit=0\b/.test(text);
}
function logLine(text) {
  const time = new Date().toTimeString().slice(0, 8);
  const error = isErrorLine(text);
  const line = error
    ? `ERROR [${time}] ${text.replace(/^ERROR\s*/, "")}`
    : `[${time}] ${text}`;
  logLines.push(line);
  const span = document.createElement("span");
  if (error) span.className = "log-error";
  span.textContent = line + "\n";
  logView.appendChild(span);
  logView.scrollTop = logView.scrollHeight;
}

/* ---------- UI state ---------- */
function setStatus(status) {
  state.status = status;
  appEl.dataset.state = status;
  const headline = $("headline");
  const subline = $("subline");
  const connectBtn = $("btn-connect");
  const connectLabel = $("connect-label");
  $("logs-dot").classList.toggle("hidden", status === "disconnected");
  $("btn-stats").classList.toggle("hidden", status !== "connected");
  $("proxy-line").classList.toggle("hidden", status !== "connected");

  if (status === "disconnected") {
    headline.innerHTML = "Start your<br />connection";
    subline.textContent = "Tap Connect to join the Psiphon network.";
    connectLabel.textContent = "Connect";
    connectBtn.setAttribute("aria-label", "Connect");
    stopTimer();
  } else if (status === "connecting") {
    headline.textContent = "Connecting...";
    subline.textContent = "Please wait while we connect you.";
    connectLabel.textContent = "Disconnect";
    connectBtn.setAttribute("aria-label", "Disconnect");
  } else {
    headline.textContent = "You are connected";
    subline.textContent = "Your traffic is routed through Psiphon.";
    connectLabel.textContent = "Disconnect";
    connectBtn.setAttribute("aria-label", "Disconnect");
    if (!state.connectedSince) state.connectedSince = Date.now();
    startTimer();
  }
  renderActualRegion();
}

function startTimer() {
  stopTimer();
  const tick = () => {
    if (!state.connectedSince) return;
    const s = Math.floor((Date.now() - state.connectedSince) / 1000);
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const sec = s % 60;
    $("stat-duration").textContent =
      `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}`;
  };
  tick();
  state.timer = setInterval(tick, 1000);
}
function stopTimer() {
  if (state.timer) clearInterval(state.timer);
  state.timer = null;
  if (state.status === "disconnected") state.connectedSince = null;
}

/* ---------- Core notices ---------- */
const REGION_KEYS = ["egressRegion", "serverRegion", "connectedRegion", "region"];
function extractEgressRegion(type, data) {
  // Only trust region fields on tunnel-related notices, and never clientRegion
  // (that is the user's own location, not the egress country).
  const relevant = /tunnel/i.test(type) || REGION_KEYS.some((k) => k in (data || {}));
  if (!relevant || !data || typeof data !== "object") return "";
  const queue = [data];
  while (queue.length) {
    const obj = queue.shift();
    if (!obj || typeof obj !== "object") continue;
    for (const key of REGION_KEYS) {
      const v = obj[key];
      if (typeof v === "string" && REGIONS.some(([c]) => c === v.toUpperCase())) {
        return v.toUpperCase();
      }
    }
    for (const [k, v] of Object.entries(obj)) {
      if (k === "clientRegion") continue;
      if (v && typeof v === "object") queue.push(v);
    }
  }
  return "";
}

function formatBytes(n) {
  if (!n || n < 1024) return `${Math.round(n || 0)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = n / 1024, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return `${v >= 100 ? Math.round(v) : v.toFixed(1)} ${units[i]}`;
}
function renderUsage() {
  $("stat-upload").textContent = formatBytes(state.bytes.sent);
  $("stat-download").textContent = formatBytes(state.bytes.received);
  $("stat-speed-up").textContent = `${formatBytes(state.bytes.speedUp)}/s`;
  $("stat-speed-down").textContent = `${formatBytes(state.bytes.speedDown)}/s`;
}
function handleBytesTransferred(data) {
  const sent = Number(data.sent ?? data.bytesSent ?? 0);
  const received = Number(data.received ?? data.bytesReceived ?? 0);
  const b = state.bytes;
  const now = Date.now();
  if (b.lastSent === null) {
    // First sample: values may be cumulative totals or a first delta.
    b.sent += sent; b.received += received;
  } else {
    // Cumulative counters grow; if a value resets/decreases it is a delta.
    const dSent = sent >= b.lastSent ? sent - b.lastSent : sent;
    const dReceived = received >= b.lastReceived ? received - b.lastReceived : received;
    b.sent += dSent; b.received += dReceived;
    const dt = (now - b.lastTime) / 1000;
    if (dt > 0) { b.speedUp = dSent / dt; b.speedDown = dReceived / dt; }
  }
  b.lastSent = sent; b.lastReceived = received; b.lastTime = now;
  renderUsage();
}
function resetUsage() {
  state.bytes = { sent: 0, received: 0, lastSent: null, lastReceived: null, lastTime: null, speedUp: 0, speedDown: 0 };
  state.trafficStatsSeen = false;
  renderUsage();
}
function handleNotice(payload) {
  if (!payload) return;
  const type = payload.noticeType || "Notice";
  const data = payload.data || {};
  if (type === "TunLog") {
    logLine(data.message || "");
    return;
  }
  logLine(`${type} ${JSON.stringify(data)}`);

  const foundRegion = extractEgressRegion(type, data);
  if (foundRegion && foundRegion !== state.actualRegion) {
    state.actualRegion = foundRegion;
    logLine(`Egress region: ${regionLabel(foundRegion)}`);
    renderActualRegion();
  }
  if (type === "BytesTransferred" && !state.trafficStatsSeen) {
    // Fallback only: backend traffic-stats is the primary source.
    handleBytesTransferred(data);
  }

  if (type === "Tunnels") {
    const count = typeof data.count === "number" ? data.count : 0;
    if (count >= 1 && state.status !== "connected") {
      setStatus("connected");
    } else if (count === 0 && state.status === "connected") {
      setStatus("connecting");
    }
  } else if (type === "AvailableEgressRegions" && Array.isArray(data.regions)) {
    logLine(`Available regions: ${data.regions.join(", ") || "(none yet)"}`);
  }
}

if (listen) {
  listen("core-notice", (event) => handleNotice(event.payload));
  listen("traffic-stats", (event) => {
    const d = event.payload || {};
    state.trafficStatsSeen = true;
    state.bytes.sent = Number(d.txBytes || 0);
    state.bytes.received = Number(d.rxBytes || 0);
    state.bytes.speedUp = Number(d.txSpeed || 0);
    state.bytes.speedDown = Number(d.rxSpeed || 0);
    renderUsage();
  });
  listen("core-exited", () => {
    logLine("ERROR Core process exited unexpectedly.");
    if (state.status !== "disconnected") setStatus("disconnected");
  });
}

/* ---------- Connect / disconnect ---------- */
async function connect() {
  if (state.status !== "disconnected") return;
  setStatus("connecting");
  logLine(`Starting core (region: ${regionName(state.region)}, TUN: ${state.tunMode ? "on" : "off"}, system proxy: ${state.systemProxy ? "on" : "off"})...`);
  state.actualRegion = "";
  resetUsage();
  renderActualRegion();

  if (invoke) {
    try {
      await invoke("connect", {
        region: state.region || null,
        systemProxy: state.systemProxy,
        tunMode: state.tunMode,
      });
    } catch (err) {
      logLine(`Error: ${err}`);
      setStatus("disconnected");
    }
  } else {
    simulateConnect();
  }
}

async function disconnect() {
  if (state.status === "disconnected") return;
  state.simTimers.forEach(clearTimeout);
  state.simTimers = [];
  logLine("Stopping core...");
  if (invoke) {
    try {
      await invoke("disconnect");
    } catch (err) {
      logLine(`Error: ${err}`);
    }
  }
  setStatus("disconnected");
  logLine("Disconnected.");
}

function simulateConnect() {
  const notices = [
    [300, "ListeningSocksProxyPort", { port: 11081 }],
    [350, "ListeningHttpProxyPort", { port: 18081 }],
    [900, "AvailableEgressRegions", { regions: REGIONS.map(([c]) => c) }],
    [1600, "EstablishingTunnel", { region: state.region || "DE" }],
    [2600, "Tunnels", { count: 1 }],
    [3600, "BytesTransferred", { sent: 48210, received: 391204 }],
    [5600, "BytesTransferred", { sent: 129480, received: 1048576 }],
  ];
  notices.forEach(([delay, noticeType, data]) => {
    state.simTimers.push(setTimeout(() => {
      if (state.status !== "disconnected") handleNotice({ noticeType, data });
    }, delay));
  });
}

/* ---------- Connect button ---------- */
$("btn-connect").addEventListener("click", () => {
  if (state.status === "disconnected") connect();
  else disconnect();
});

/* ---------- Sheets ---------- */
const backdrop = $("sheet-backdrop");
const sheets = ["sheet-region", "sheet-settings", "sheet-stats", "sheet-logs"];
function openSheet(id) {
  sheets.forEach((s) => $(s).classList.toggle("hidden", s !== id));
  backdrop.classList.remove("hidden");
}
function closeSheets() {
  sheets.forEach((s) => $(s).classList.add("hidden"));
  backdrop.classList.add("hidden");
}
backdrop.addEventListener("click", closeSheets);
document.querySelectorAll("[data-close]").forEach((btn) =>
  btn.addEventListener("click", closeSheets)
);
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeSheets();
});

$("btn-settings").addEventListener("click", () => openSheet("sheet-settings"));
$("btn-logs").addEventListener("click", () => openSheet("sheet-logs"));
$("btn-stats").addEventListener("click", () => openSheet("sheet-stats"));

/* ---------- Region sheet ---------- */
function renderRegions() {
  const list = $("region-list");
  list.innerHTML = "";
  const items = [["", "Fastest Region", "🌐"], ...REGIONS];
  items.forEach(([code, name, flag]) => {
    const btn = document.createElement("button");
    btn.className = "region-item" + (code === state.pendingRegion ? " selected" : "");
    btn.innerHTML = `<span class="flag">${flag}</span><span>${name}</span><span class="check">✓</span>`;
    btn.addEventListener("click", () => {
      state.pendingRegion = code;
      renderRegions();
    });
    list.appendChild(btn);
  });
}
$("region-pill").addEventListener("click", () => {
  state.pendingRegion = state.region;
  renderRegions();
  openSheet("sheet-region");
});
$("region-apply").addEventListener("click", () => {
  state.region = state.pendingRegion;
  localStorage.setItem("region", state.region);
  $("region-pill-label").textContent = regionName(state.region);
  renderActualRegion();
  closeSheets();
  logLine(`Region set to ${regionName(state.region)}${state.status !== "disconnected" ? " (applies on next connect)" : ""}.`);
});

/* ---------- Settings ---------- */
const proxyToggle = $("toggle-system-proxy");
function renderProxyToggle() {
  proxyToggle.classList.toggle("on", state.systemProxy);
  proxyToggle.setAttribute("aria-checked", String(state.systemProxy));
}
proxyToggle.addEventListener("click", () => {
  state.systemProxy = !state.systemProxy;
  localStorage.setItem("systemProxy", state.systemProxy ? "1" : "0");
  renderProxyToggle();
});

const tunToggle = $("toggle-tun");
function renderTunToggle() {
  tunToggle.classList.toggle("on", state.tunMode);
  tunToggle.setAttribute("aria-checked", String(state.tunMode));
}
tunToggle.addEventListener("click", () => {
  state.tunMode = !state.tunMode;
  localStorage.setItem("tunMode", state.tunMode ? "1" : "0");
  renderTunToggle();
  logLine(`TUN mode ${state.tunMode ? "on" : "off"} (applies on next connect).`);
});
$("btn-tun-cleanup").addEventListener("click", async () => {
  if (!invoke) return;
  logLine("[TUN] manual cleanup requested...");
  try {
    await invoke("tun_cleanup");
    $("btn-tun-cleanup").classList.add("hidden");
    logLine("[TUN] cleanup done.");
  } catch (e) {
    logLine(`[TUN] cleanup failed: ${e}`);
  }
});

/* ---------- Core import ---------- */
function renderCoreInfo(info) {
  if (!info) return;
  $("core-info").textContent =
    info.source === "imported"
      ? `Imported core: ${info.path}`
      : "Bundled official psiphon-tunnel-core";
  $("btn-reset-core").classList.toggle("hidden", info.source !== "imported");
}
if (invoke) {
  invoke("get_core_info").then(renderCoreInfo).catch(() => {});
}
$("btn-import-core").addEventListener("click", async () => {
  if (!tauri || !tauri.dialog) {
    logLine("Import core is only available in the desktop app.");
    return;
  }
  try {
    const selected = await tauri.dialog.open({
      title: "Select psiphon-tunnel-core binary",
      multiple: false,
      directory: false,
    });
    if (!selected) return;
    const info = await invoke("import_core", { path: selected });
    renderCoreInfo(info);
    logLine(`Core imported from ${selected}. Applies on next connect.`);
  } catch (e) {
    logLine(`Import core failed: ${e}`);
  }
});
$("btn-reset-core").addEventListener("click", async () => {
  if (!invoke) return;
  try {
    renderCoreInfo(await invoke("reset_core"));
    logLine("Back to bundled core. Applies on next connect.");
  } catch (e) {
    logLine(`Reset core failed: ${e}`);
  }
});

/* ---------- Logs actions ---------- */
$("logs-copy").addEventListener("click", async () => {
  const text = logLines.join("\n");
  try {
    await navigator.clipboard.writeText(text);
    logLine("Logs copied to clipboard.");
  } catch (_) {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
    logLine("Logs copied to clipboard.");
  }
});
$("logs-copy-errors").addEventListener("click", async () => {
  const text = logLines.filter((l) => l.startsWith("ERROR")).join("\n") || "(no errors)";
  try { await navigator.clipboard.writeText(text); } catch (_) {}
  logLine("Error lines copied to clipboard.");
});
$("logs-clear").addEventListener("click", () => {
  logLines.length = 0;
  logView.textContent = "";
});

/* ---------- Init ---------- */
$("region-pill-label").textContent = regionName(state.region);
renderActualRegion();
renderUsage();
renderProxyToggle();
renderTunToggle();
setStatus("disconnected");
logLine(tauri ? "Psiphon for Linux ready." : "Preview mode: simulated core notices (no Tauri backend).");

if (invoke) {
  invoke("tun_state_exists")
    .then((exists) => {
      if (exists) {
        logLine("[TUN] WARNING: leftover TUN state from a previous session. Use Settings -> Clean up leftover TUN state if internet is broken.");
        $("btn-tun-cleanup").classList.remove("hidden");
      }
    })
    .catch(() => {});
  invoke("get_status")
    .then((status) => {
      if (status && status.connected) setStatus("connected");
      else if (status && status.connecting) setStatus("connecting");
    })
    .catch(() => {});
}
