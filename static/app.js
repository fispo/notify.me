/* Companion - espelho de notificacoes, midias/volume, acoes rapidas e launcher de programas */
const $ = (sel) => document.querySelector(sel);
const SVG_NS = "http://www.w3.org/2000/svg";
const DISMISSED_STORAGE_KEY = "companion_dismissed_keys";
const ONBOARDING_STORAGE_KEY = "companion_onboarding_done";
const MAX_DISMISSED_KEYS = 500;
const LOCK_CONFIRM_MS = 4000;
const STATS_POLL_MS = 10000;

const els = {
  appTitle: $("#appTitle"),
  feed: $("#feed"),
  feedToolbar: $("#feedToolbar"),
  notifSearch: $("#notifSearch"),
  notifSearchClear: $("#notifSearchClear"),
  restoreDismissedBtn: $("#restoreDismissedBtn"),
  subtitle: $("#subtitle"),
  live: $("#live"),
  liveText: $("#liveText"),
  lightbox: $("#lightbox"),
  lightboxImg: $("#lightboxImg"),
  installBar: $("#installBar"),
  installBtn: $("#installBtn"),
  installClose: $("#installClose"),
  // Estatisticas do PC
  statsBar: $("#statsBar"),
  statRam: $("#statRam"),
  statRamText: $("#statRamText"),
  statBat: $("#statBat"),
  statBatText: $("#statBatText"),
  statUptime: $("#statUptime"),
  statUptimeText: $("#statUptimeText"),
  // Midia
  mediaBtn: $("#mediaBtn"),
  mediaBackdrop: $("#mediaBackdrop"),
  mediaPanel: $("#mediaPanel"),
  mediaClose: $("#mediaClose"),
  mediaList: $("#mediaList"),
  volMute: $("#volMute"),
  volIcon: $("#volIcon"),
  volDown: $("#volDown"),
  volSlider: $("#volSlider"),
  volUp: $("#volUp"),
  volValue: $("#volValue"),
  // Acoes rapidas do PC
  actionsBtn: $("#actionsBtn"),
  actionsBackdrop: $("#actionsBackdrop"),
  actionsPanel: $("#actionsPanel"),
  actionsClose: $("#actionsClose"),
  actLock: $("#actLock"),
  actLockTitle: $("#actLockTitle"),
  actLockSub: $("#actLockSub"),
  actScreenOff: $("#actScreenOff"),
  actAdbConnect: $("#actAdbConnect"),
  // Menu de contexto (programas)
  menuBtn: $("#menuBtn"),
  contextMenu: $("#contextMenu"),
  programsRefresh: $("#programsRefresh"),
  programSearch: $("#programSearch"),
  programList: $("#programList"),
  // Relogio com capa da musica
  clockBtn: $("#clockBtn"),
  clockWidget: $("#clockWidget"),
  clockWidgetBg: $("#clockWidgetBg"),
  clockWidgetTime: $("#clockWidgetTime"),
  clockWidgetSec: $("#clockWidgetSec"),
  clockWidgetDate: $("#clockWidgetDate"),
  clockWidgetMedia: $("#clockWidgetMedia"),
  clockWidgetTitle: $("#clockWidgetTitle"),
  clockWidgetArtist: $("#clockWidgetArtist"),
  clockWidgetPrev: $("#clockWidgetPrev"),
  clockWidgetPlay: $("#clockWidgetPlay"),
  clockWidgetPlayIcon: $("#clockWidgetPlayIcon"),
  clockWidgetNext: $("#clockWidgetNext"),
  clockExpandBtn: $("#clockExpandBtn"),
  clockOverlay: $("#clockOverlay"),
  clockOverlayBg: $("#clockOverlayBg"),
  clockCloseBtn: $("#clockCloseBtn"),
  clockNotifBadge: $("#clockNotifBadge"),
  clockNotifCount: $("#clockNotifCount"),
  clockBigTime: $("#clockBigTime"),
  clockBigSec: $("#clockBigSec"),
  clockBigDate: $("#clockBigDate"),
  clockNowPlaying: $("#clockNowPlaying"),
  clockThumbWrap: $("#clockThumbWrap"),
  clockThumbImg: $("#clockThumbImg"),
  clockTrackTitle: $("#clockTrackTitle"),
  clockTrackArtist: $("#clockTrackArtist"),
  clockPrev: $("#clockPrev"),
  clockPlayPause: $("#clockPlayPause"),
  clockPlayIcon: $("#clockPlayIcon"),
  clockNext: $("#clockNext"),
  // Tema e papel de parede do Windows
  desktopBg: $("#desktopBg"),
  desktopWallpaperBg: $("#desktopWallpaperBg"),
  // Guia inicial (onboarding)
  helpBtn: $("#helpBtn"),
  onboardingOverlay: $("#onboardingOverlay"),
  onboardStepLabel: $("#onboardStepLabel"),
  onboardBody: $("#onboardBody"),
  onboardSkip: $("#onboardSkip"),
  onboardBack: $("#onboardBack"),
  onboardNext: $("#onboardNext"),
  onboardInstallBtn: $("#onboardInstallBtn"),
  // Toast
  toast: $("#toast"),
};

let eventSource = null;
let sseConnected = false;
let lastPayload = "";
let lastNotifState = { items: [], error: null };
let knownKeys = new Set();
let firstRender = true;
const cardCache = new Map(); // key -> { node, sig }
let dismissedKeys = loadDismissedKeys();

let mediaState = { count: 0, has_playing: false, sessions: [], volume: { level: null, muted: false, available: false }, error: null };
let isDraggingVol = false;
let volTimer = null;
let draggingAppPid = null;

let programsData = null;
let programsLoading = false;
let toastTimer = null;

let lockArmed = false;
let lockArmTimer = null;
let actionBusy = false;

let currentClockCoverUrl = "";
let currentClockSessionId = null;
let clockWakeLock = null;
let currentWallpaperUrl = "";

/* ------------------------------------------------------------------ */
/* utilidades e validadores de seguranca                               */
/* ------------------------------------------------------------------ */
function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

function svgEl(tag, attrs) {
  const node = document.createElementNS(SVG_NS, tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      node.setAttribute(k, String(v));
    }
  }
  return node;
}

function setSvgChildren(target, specs) {
  if (!target) return;
  const nodes = specs.map(([tag, attrs]) => svgEl(tag, attrs));
  target.replaceChildren(...nodes);
}

function createIconSvg(width, height, specs) {
  const svg = svgEl("svg", {
    viewBox: "0 0 24 24",
    width,
    height,
    fill: "currentColor",
    "aria-hidden": "true",
  });
  setSvgChildren(svg, specs);
  return svg;
}

function isFiniteNum(value) {
  return typeof value === "number" && Number.isFinite(value);
}

function clampNum(value, min, max) {
  return Math.min(max, Math.max(min, value));
}

function safeHexColor(color, fallback = "#6366f1") {
  if (typeof color === "string" && /^#[0-9a-fA-F]{3,8}$/.test(color.trim())) {
    return color.trim();
  }
  return fallback;
}

function isSafeLocalUrl(url, allowedPrefixes) {
  if (typeof url !== "string" || !url.length) return false;
  if (url.includes("\\") || /[\u0000-\u001f\u007f]/.test(url)) return false;
  if (url.startsWith("//")) return false;
  return allowedPrefixes.some((prefix) => url.startsWith(prefix));
}

function isSafeThumbUrl(url) {
  return isSafeLocalUrl(url, ["/api/media/thumb?"]);
}

function isSafeNotifImageUrl(url) {
  return isSafeLocalUrl(url, ["/api/image?"]);
}

function isSafeWallpaperUrl(url) {
  return isSafeLocalUrl(url, ["/api/theme/wallpaper?"]);
}

function normText(str) {
  return (typeof str === "string" ? str : "")
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .trim();
}

function loadDismissedKeys() {
  try {
    const raw = sessionStorage.getItem(DISMISSED_STORAGE_KEY);
    if (!raw) return new Set();
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Set();
    const clean = parsed.filter((k) => typeof k === "string" && k.length > 0).slice(-MAX_DISMISSED_KEYS);
    return new Set(clean);
  } catch (_) {
    return new Set();
  }
}

function saveDismissedKeys() {
  try {
    const arr = [...dismissedKeys].slice(-MAX_DISMISSED_KEYS);
    dismissedKeys = new Set(arr);
    if (arr.length) {
      sessionStorage.setItem(DISMISSED_STORAGE_KEY, JSON.stringify(arr));
    } else {
      sessionStorage.removeItem(DISMISSED_STORAGE_KEY);
    }
  } catch (_) {}
}

function showToast(msg, isError = false) {
  if (!els.toast) return;
  clearTimeout(toastTimer);
  els.toast.textContent = String(msg || "");
  els.toast.classList.toggle("err", Boolean(isError));
  els.toast.hidden = false;
  toastTimer = setTimeout(() => {
    els.toast.hidden = true;
  }, isError ? 3400 : 2100);
}

function relTime(ts) {
  if (!ts) return "";
  const now = Date.now();
  const diff = now - ts;
  if (diff < 5000) return "agora";
  if (diff < 60000) return `há ${Math.floor(diff / 1000)} s`;
  if (diff < 3600000) return `há ${Math.floor(diff / 60000)} min`;
  const d = new Date(ts);
  const hm = d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  const today = new Date();
  if (d.toDateString() === today.toDateString()) return hm;
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (d.toDateString() === yesterday.toDateString()) return "ontem " + hm;
  return d.toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" }) + " " + hm;
}

function fullDate(ts) {
  if (!ts) return "";
  return new Date(ts).toLocaleString("pt-BR", {
    day: "2-digit", month: "2-digit", year: "numeric",
    hour: "2-digit", minute: "2-digit", second: "2-digit",
  });
}

function formatUptime(secs) {
  const total = Math.max(0, Math.floor(secs));
  const days = Math.floor(total / 86400);
  const hours = Math.floor((total % 86400) / 3600);
  const mins = Math.floor((total % 3600) / 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${mins}m`;
  if (mins > 0) return `${mins}m`;
  return `${total}s`;
}

function formatMb(mb) {
  if (!isFiniteNum(mb) || mb < 0) return "";
  if (mb >= 1024) return `${(mb / 1024).toFixed(1).replace(".", ",")} GB`;
  return `${Math.round(mb)} MB`;
}

async function postJson(url, body) {
  const res = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  let data = null;
  try {
    data = await res.json();
  } catch (_) {}
  if (!res.ok) {
    const errMsg = data && typeof data.error === "string" ? data.error : `Erro ${res.status}`;
    throw new Error(errMsg);
  }
  return data;
}

/* ------------------------------------------------------------------ */
/* estatisticas do sistema do PC (GET /api/system/stats)               */
/* ------------------------------------------------------------------ */
function renderSystemStats(data) {
  if (!els.statsBar || !data || typeof data !== "object") {
    if (els.statsBar) els.statsBar.hidden = true;
    return;
  }

  let anyVisible = false;

  if (els.statRam && els.statRamText && isFiniteNum(data.ram_percent)) {
    const pct = Math.round(clampNum(data.ram_percent, 0, 100));
    els.statRamText.textContent = `Memória ${pct}%`;
    els.statRam.classList.toggle("err", pct >= 90);
    els.statRam.classList.toggle("warn", pct >= 80 && pct < 90);
    if (isFiniteNum(data.ram_used_mb) && isFiniteNum(data.ram_total_mb) && data.ram_total_mb > 0) {
      els.statRam.title = `Memória em uso: ${formatMb(data.ram_used_mb)} / ${formatMb(data.ram_total_mb)}`;
    } else {
      els.statRam.title = `Memória em uso: ${pct}%`;
    }
    els.statRam.hidden = false;
    anyVisible = true;
  } else if (els.statRam) {
    els.statRam.hidden = true;
  }

  if (els.statBat && els.statBatText && isFiniteNum(data.battery_percent)) {
    const pct = Math.round(clampNum(data.battery_percent, 0, 100));
    const onAc = data.on_ac_power === true;
    const onBat = data.on_ac_power === false;
    els.statBatText.textContent = onAc ? `${pct}% ⚡` : `${pct}%`;
    els.statBat.classList.toggle("charging", onAc);
    els.statBat.classList.toggle("err", onBat && pct <= 15);
    els.statBat.classList.toggle("warn", onBat && pct > 15 && pct <= 25);
    els.statBat.title = onAc ? `Bateria: ${pct}% (na tomada)` : `Bateria: ${pct}%`;
    els.statBat.hidden = false;
    anyVisible = true;
  } else if (els.statBat) {
    els.statBat.hidden = true;
  }

  if (els.statUptime && els.statUptimeText && isFiniteNum(data.uptime_secs) && data.uptime_secs >= 0) {
    const label = formatUptime(data.uptime_secs);
    els.statUptimeText.textContent = label;
    els.statUptime.title = `Tempo ligado: ${label}`;
    els.statUptime.hidden = false;
    anyVisible = true;
  } else if (els.statUptime) {
    els.statUptime.hidden = true;
  }

  els.statsBar.hidden = !anyVisible;
}

async function fetchSystemStats() {
  if (!els.statsBar) return;
  try {
    const res = await fetch("/api/system/stats", { cache: "no-store" });
    if (!res.ok) {
      els.statsBar.hidden = true;
      return;
    }
    renderSystemStats(await res.json());
  } catch (_) {
    els.statsBar.hidden = true;
  }
}

/* ------------------------------------------------------------------ */
/* conexao ao vivo (SSE)                                               */
/* ------------------------------------------------------------------ */
function setLive(ok) {
  els.live.classList.toggle("ok", ok);
  els.live.classList.toggle("err", !ok);
  els.liveText.textContent = ok ? "ao vivo" : "reconectando";
}

function connect() {
  if (eventSource) {
    try { eventSource.close(); } catch (_) {}
    eventSource = null;
  }
  const es = new EventSource("/api/stream");
  eventSource = es;

  es.onopen = () => {
    sseConnected = true;
    setLive(true);
  };
  es.onerror = () => {
    sseConnected = false;
    setLive(false);
    if (es.readyState === EventSource.CLOSED) {
      setTimeout(() => {
        if (!sseConnected) connect();
      }, 2500);
    }
  };
  es.addEventListener("snapshot", (event) => {
    try {
      renderNotifications(JSON.parse(event.data));
      setLive(true);
    } catch (err) {
      console.error("snapshot invalido", err);
    }
  });
  es.addEventListener("media", (event) => {
    try {
      renderMedia(JSON.parse(event.data));
    } catch (err) {
      console.error("media invalido", err);
    }
  });
  es.addEventListener("theme", (event) => {
    try {
      applyTheme(JSON.parse(event.data));
    } catch (err) {
      console.error("theme invalido", err);
    }
  });
}

function applyTheme(theme) {
  if (!theme || typeof theme !== "object") return;
  const mode = theme.mode === "light" ? "light" : "dark";
  document.documentElement.dataset.theme = mode;

  if (typeof theme.accent === "string" && /^#[0-9a-fA-F]{6}$/.test(theme.accent)) {
    document.documentElement.style.setProperty("--accent", theme.accent);
  }

  const metaTheme = document.querySelector('meta[name="theme-color"]');
  if (metaTheme) {
    metaTheme.setAttribute("content", mode === "light" ? "#eef2f9" : "#0a0e1a");
  }

  const nextWp = isSafeWallpaperUrl(theme.wallpaper_url) ? theme.wallpaper_url : "";
  if (nextWp !== currentWallpaperUrl && els.desktopBg && els.desktopWallpaperBg) {
    currentWallpaperUrl = nextWp;
    if (!nextWp) {
      els.desktopBg.classList.remove("has-wallpaper");
      els.desktopWallpaperBg.removeAttribute("src");
    } else {
      const loader = new Image();
      loader.onload = () => {
        if (currentWallpaperUrl === nextWp) {
          els.desktopWallpaperBg.src = nextWp;
          els.desktopBg.classList.add("has-wallpaper");
        }
      };
      loader.onerror = () => {
        if (currentWallpaperUrl === nextWp) {
          els.desktopBg.classList.remove("has-wallpaper");
          els.desktopWallpaperBg.removeAttribute("src");
        }
      };
      loader.src = nextWp;
    }
  }
}

async function syncOnce() {
  try {
    const [nRes, mRes, tRes] = await Promise.all([
      fetch("/api/notifications", { cache: "no-store" }),
      fetch("/api/media", { cache: "no-store" }),
      fetch("/api/theme", { cache: "no-store" }),
    ]);
    if (nRes.ok) renderNotifications(await nRes.json());
    if (mRes.ok) renderMedia(await mRes.json());
    if (tRes.ok) applyTheme(await tRes.json());
    setLive(true);
  } catch (_) {
    setLive(false);
  }
}

async function loadTitle() {
  try {
    const res = await fetch("/api/health", { cache: "no-store" });
    if (!res.ok) return;
    const data = await res.json();
    if (data && typeof data.title === "string" && data.title.trim()) {
      document.title = data.title;
      if (els.appTitle) els.appTitle.textContent = data.title;
    }
  } catch (_) {}
}

/* ------------------------------------------------------------------ */
/* notificacoes (reconciliacao, busca e ocultar localmente)            */
/* ------------------------------------------------------------------ */
function emptyState(titleText, subText) {
  const wrap = el("div", "empty");
  const orb = el("div", "orb");
  orb.setAttribute("aria-hidden", "true");
  const face = svgEl("svg", { viewBox: "0 0 48 48", width: 46, height: 46 });
  setSvgChildren(face, [
    ["circle", { cx: "17.5", cy: "23", r: "3.2", fill: "currentColor" }],
    ["circle", { cx: "30.5", cy: "23", r: "3.2", fill: "currentColor" }],
    ["path", { d: "M18 31c3.4 2.4 8.6 2.4 12 0", stroke: "currentColor", "stroke-width": "2.2", "stroke-linecap": "round", fill: "none", opacity: "0.85" }],
  ]);
  orb.appendChild(face);
  wrap.append(
    orb,
    el("div", "e-title", titleText || "Tudo tranquilo por aqui"),
    el("div", "e-sub", subText || "Quando chegar uma notificação no PC, ela aparece nesta tela na hora.")
  );
  return wrap;
}

function dismissNotification(key) {
  if (typeof key !== "string" || !key) return;
  dismissedKeys.add(key);
  saveDismissedKeys();
  renderNotificationView(false);
}

function restoreDismissed() {
  dismissedKeys.clear();
  saveDismissedKeys();
  renderNotificationView(false);
  showToast("Notificações ocultas restauradas");
}

function matchesNotifFilter(item, query) {
  if (!query) return true;
  return (
    normText(item.app_name).includes(query) ||
    normText(item.title).includes(query) ||
    normText(item.body).includes(query)
  );
}

function makeCard(item, isNew) {
  const card = el("article", "card" + (isNew ? " new" : ""));
  card.dataset.key = item.key;

  const avatar = el("div", "avatar");
  avatar.style.setProperty("--c", safeHexColor(item.color));
  const appName = typeof item.app_name === "string" && item.app_name.trim() ? item.app_name : "App";
  const letter = appName.trim().charAt(0).toUpperCase() || "?";
  avatar.textContent = letter;
  if (isSafeNotifImageUrl(item.icon)) {
    const img = new Image();
    img.alt = "";
    img.src = item.icon;
    img.onload = () => {
      avatar.textContent = "";
      avatar.appendChild(img);
    };
    img.onerror = () => {};
  }

  const body = el("div", "body");
  const top = el("div", "top");
  top.appendChild(el("span", "app", appName));

  const topMeta = el("div", "top-meta");
  const time = el("span", "time", relTime(item.ts));
  time.dataset.ts = item.ts || "";
  time.title = fullDate(item.ts);
  topMeta.appendChild(time);

  const dismissBtn = el("button", "card-dismiss", "✕");
  dismissBtn.type = "button";
  dismissBtn.title = "Ocultar esta notificação";
  dismissBtn.setAttribute("aria-label", "Ocultar notificação");
  dismissBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    dismissNotification(item.key);
  });
  topMeta.appendChild(dismissBtn);

  top.appendChild(topMeta);
  body.appendChild(top);

  const title = typeof item.title === "string" ? item.title.trim() : "";
  const text = typeof item.body === "string" ? item.body.trim() : "";
  if (title && !(title === appName && text)) {
    body.appendChild(el("div", "title", title));
  }
  if (text) {
    body.appendChild(el("div", "text", text));
  }

  if (isSafeNotifImageUrl(item.preview)) {
    const img = new Image();
    img.className = "preview";
    img.loading = "lazy";
    img.alt = "";
    img.src = item.preview;
    img.addEventListener("click", () => openLightbox(item.preview));
    img.onerror = () => img.remove();
    body.appendChild(img);
  }

  card.appendChild(avatar);
  card.appendChild(body);
  return card;
}

function renderNotificationView(shouldScrollTop, newKeys = new Set()) {
  const items = lastNotifState.items;
  const err = lastNotifState.error;
  const rawQuery = els.notifSearch ? els.notifSearch.value : "";
  const query = normText(rawQuery);

  const nonDismissed = items.filter((item) => !dismissedKeys.has(item.key));
  const hiddenCount = items.length - nonDismissed.length;
  const visibleItems = nonDismissed.filter((item) => matchesNotifFilter(item, query));

  if (els.notifSearchClear) {
    els.notifSearchClear.hidden = rawQuery.length === 0;
  }
  if (els.restoreDismissedBtn) {
    els.restoreDismissedBtn.hidden = hiddenCount <= 0;
    els.restoreDismissedBtn.textContent =
      hiddenCount === 1 ? "Restaurar ocultas (1)" : `Restaurar ocultas (${hiddenCount})`;
  }
  if (els.feedToolbar) {
    els.feedToolbar.hidden = items.length === 0 && rawQuery.length === 0;
  }

  if (err && !items.length) {
    els.subtitle.textContent = "sem acesso às notificações do PC";
  } else if (!items.length) {
    els.subtitle.textContent = "nenhuma notificação no PC";
  } else if (hiddenCount > 0) {
    els.subtitle.textContent = `${nonDismissed.length} visíveis · ${hiddenCount} ${hiddenCount === 1 ? "oculta" : "ocultas"}`;
  } else {
    els.subtitle.textContent = `${items.length} ${items.length === 1 ? "notificação" : "notificações"} no PC`;
  }

  if (els.clockNotifBadge && els.clockNotifCount) {
    els.clockNotifBadge.hidden = items.length === 0;
    els.clockNotifCount.textContent = `${items.length} ${items.length === 1 ? "notificação" : "notificações"}`;
  }

  const feed = els.feed;
  const prevTop = feed.scrollTop;
  const frag = document.createDocumentFragment();

  if (err) {
    frag.appendChild(el("div", "banner", "Não consegui ler a central de notificações do Windows: " + String(err)));
  }

  if (!items.length) {
    if (!err) frag.appendChild(emptyState());
  } else if (!nonDismissed.length) {
    frag.appendChild(
      emptyState(
        "Todas as notificações estão ocultas",
        "Toque em \"Restaurar ocultas\" acima para exibi-las novamente."
      )
    );
  } else if (!visibleItems.length) {
    frag.appendChild(
      emptyState(
        "Nenhum resultado",
        "Nenhuma notificação corresponde ao filtro atual."
      )
    );
  } else {
    for (const item of visibleItems) {
      const sig = JSON.stringify(item);
      const cached = cardCache.get(item.key);
      if (cached && cached.sig === sig) {
        if (newKeys.has(item.key)) {
          cached.node.classList.add("new");
        } else {
          cached.node.classList.remove("new");
        }
        const timeEl = cached.node.querySelector(".time");
        if (timeEl && item.ts) timeEl.textContent = relTime(item.ts);
        frag.appendChild(cached.node);
      } else {
        const node = makeCard(item, newKeys.has(item.key));
        cardCache.set(item.key, { node, sig });
        frag.appendChild(node);
      }
    }
  }

  feed.replaceChildren(frag);
  feed.scrollTop = shouldScrollTop ? 0 : prevTop;
}

function renderNotifications(state) {
  if (!state || typeof state !== "object") return;
  const items = Array.isArray(state.items)
    ? state.items.filter((i) => i && typeof i === "object" && typeof i.key === "string" && i.key.length > 0)
    : [];
  const err = typeof state.error === "string" && state.error.trim() ? state.error : null;
  const key = JSON.stringify([state.count, err, items]);

  if (key === lastPayload) {
    refreshTimes();
    return;
  }
  lastPayload = key;
  lastNotifState = { items, error: err };

  const keys = items.map((i) => i.key);
  const keySet = new Set(keys);
  const newKeys = new Set(firstRender ? [] : keys.filter((k) => !knownKeys.has(k)));
  const removed = firstRender ? 0 : [...knownKeys].filter((k) => !keySet.has(k)).length;

  if (!items.length) {
    cardCache.clear();
  } else {
    for (const cachedKey of [...cardCache.keys()]) {
      if (!keySet.has(cachedKey)) cardCache.delete(cachedKey);
    }
  }

  const wasAtTop = els.feed.scrollTop < 24;
  renderNotificationView(wasAtTop || newKeys.size > 0, newKeys);

  const visibleNewCount = [...newKeys].filter((k) => !dismissedKeys.has(k)).length;
  if (visibleNewCount && navigator.vibrate) {
    try {
      navigator.vibrate(visibleNewCount === 1 ? 35 : [30, 45, 30]);
    } catch (_) {}
  }
  if (newKeys.size || removed) {
    console.log(`companion: +${newKeys.size} nova(s), -${removed} removida(s)`);
  }

  knownKeys = keySet;
  firstRender = false;
}

if (els.notifSearch) {
  els.notifSearch.addEventListener("input", () => renderNotificationView(true));
}
if (els.notifSearchClear) {
  els.notifSearchClear.addEventListener("click", () => {
    if (els.notifSearch) {
      els.notifSearch.value = "";
      els.notifSearch.focus();
    }
    renderNotificationView(true);
  });
}
if (els.restoreDismissedBtn) {
  els.restoreDismissedBtn.addEventListener("click", restoreDismissed);
}

function refreshTimes() {
  document.querySelectorAll(".time").forEach((node) => {
    const ts = Number(node.dataset.ts);
    if (ts) node.textContent = relTime(ts);
  });
}

/* ------------------------------------------------------------------ */
/* menu de midias e volume                                             */
/* ------------------------------------------------------------------ */
function setMediaOpen(open) {
  els.mediaPanel.hidden = !open;
  if (els.mediaBackdrop) els.mediaBackdrop.hidden = !open;
  els.mediaBtn.classList.toggle("active", open);
  els.mediaBtn.setAttribute("aria-expanded", String(open));
  if (open) {
    if (els.actionsPanel && !els.actionsPanel.hidden) setActionsOpen(false);
    closeContextMenu();
    renderMedia(mediaState);
    if (!mediaState.volume || mediaState.volume.level === null) {
      syncOnce();
    }
  }
}

els.mediaBtn.addEventListener("click", (ev) => {
  ev.stopPropagation();
  setMediaOpen(els.mediaPanel.hidden);
});
els.mediaClose.addEventListener("click", () => setMediaOpen(false));
if (els.mediaBackdrop) {
  els.mediaBackdrop.addEventListener("click", () => setMediaOpen(false));
}

function updateVolumeIcon(muted, level) {
  if (!els.volIcon) return;
  const base = ["polygon", { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }];
  if (muted || level === 0) {
    setSvgChildren(els.volIcon, [
      base,
      ["line", { x1: "23", y1: "9", x2: "17", y2: "15" }],
      ["line", { x1: "17", y1: "9", x2: "23", y2: "15" }],
    ]);
  } else if (level !== null && level < 50) {
    setSvgChildren(els.volIcon, [
      base,
      ["path", { d: "M15.54 8.46a5 5 0 0 1 0 7.07" }],
    ]);
  } else {
    setSvgChildren(els.volIcon, [
      base,
      ["path", { d: "M15.54 8.46a5 5 0 0 1 0 7.07" }],
      ["path", { d: "M19.07 4.93a10 10 0 0 1 0 14.14" }],
    ]);
  }
}

function makeMediaCard(sess) {
  const isPlaying = sess.status === "playing";
  const card = el("div", "media-card" + (isPlaying ? " playing" : ""));

  const main = el("div", "media-main");
  const cover = el("div", "media-cover");
  cover.style.setProperty("--c", safeHexColor(sess.color));
  const appLabel = typeof sess.app_name === "string" && sess.app_name.trim() ? sess.app_name : "Mídia";
  cover.textContent = appLabel.trim().charAt(0).toUpperCase() || "♪";
  if (isSafeThumbUrl(sess.thumbnail)) {
    const img = new Image();
    img.alt = "";
    img.src = sess.thumbnail;
    img.onload = () => {
      cover.textContent = "";
      cover.appendChild(img);
    };
    img.onerror = () => {};
  }

  const meta = el("div", "media-meta");
  const top = el("div", "media-top");
  top.appendChild(el("span", "media-app", appLabel));
  const statusLabel = {
    playing: "Tocando",
    paused: "Pausado",
    stopped: "Parado",
    opened: "Pronto",
    changing: "Trocando",
  }[sess.status] || (typeof sess.status === "string" ? sess.status : "");
  if (statusLabel) {
    top.appendChild(el("span", "media-status" + (isPlaying ? " playing" : ""), statusLabel));
  }
  meta.appendChild(top);
  meta.appendChild(el("div", "media-title", typeof sess.title === "string" && sess.title ? sess.title : "Sem título"));
  const sub = [sess.artist, sess.album].filter((v) => typeof v === "string" && v.trim()).join(" · ");
  if (sub) meta.appendChild(el("div", "media-artist", sub));

  main.appendChild(cover);
  main.appendChild(meta);
  card.appendChild(main);

  const controls = el("div", "media-controls");
  const prevBtn = el("button", "ctrl-btn");
  prevBtn.type = "button";
  prevBtn.title = "Faixa anterior";
  prevBtn.setAttribute("aria-label", "Faixa anterior");
  prevBtn.appendChild(createIconSvg(18, 18, [["path", { d: "M6 6h2v12H6zm3.5 6l8.5 6V6z" }]]));
  prevBtn.addEventListener("click", () => sendMediaAction(sess.id, "previous", prevBtn));

  const playBtn = el("button", "ctrl-btn primary");
  playBtn.type = "button";
  playBtn.title = isPlaying ? "Pausar" : "Reproduzir";
  playBtn.setAttribute("aria-label", isPlaying ? "Pausar" : "Reproduzir");
  playBtn.appendChild(createIconSvg(22, 22, [
    ["path", { d: isPlaying ? "M6 5h4v14H6zm8 0h4v14h-4z" : "M8 5v14l11-7z" }],
  ]));
  playBtn.addEventListener("click", () => sendMediaAction(sess.id, "play_pause", playBtn));

  const nextBtn = el("button", "ctrl-btn");
  nextBtn.type = "button";
  nextBtn.title = "Próxima faixa";
  nextBtn.setAttribute("aria-label", "Próxima faixa");
  nextBtn.appendChild(createIconSvg(18, 18, [["path", { d: "M6 18l8.5-6L6 6v12zM16 6v12h2V6h-2z" }]]));
  nextBtn.addEventListener("click", () => sendMediaAction(sess.id, "next", nextBtn));

  controls.append(prevBtn, playBtn, nextBtn);
  card.appendChild(controls);

  if (isFiniteNum(sess.audio_pid) && isFiniteNum(sess.app_volume)) {
    const appVol = Math.round(clampNum(sess.app_volume, 0, 100));
    const appRow = el("div", "app-vol-row");
    appRow.appendChild(el("span", "", "App"));
    const slider = el("input", "vol-slider");
    slider.type = "range";
    slider.min = "0";
    slider.max = "100";
    slider.step = "1";
    slider.value = String(appVol);
    slider.setAttribute("aria-label", `Volume de ${appLabel}`);
    const val = el("span", "app-vol-val", sess.app_muted ? "mudo" : `${appVol}%`);

    slider.addEventListener("pointerdown", (ev) => {
      ev.stopPropagation();
      draggingAppPid = sess.audio_pid;
    });
    slider.addEventListener("pointerup", () => { draggingAppPid = null; });
    slider.addEventListener("pointercancel", () => { draggingAppPid = null; });
    slider.addEventListener("input", () => {
      val.textContent = `${slider.value}%`;
      scheduleVolume("set", Number(slider.value), null, sess.audio_pid);
    });
    slider.addEventListener("change", () => {
      draggingAppPid = null;
      sendVolume({ action: "set", level: Number(slider.value), pid: sess.audio_pid });
    });

    appRow.append(slider, val);
    card.appendChild(appRow);
  }

  return card;
}

function renderMedia(state) {
  if (!state || typeof state !== "object") return;
  mediaState = state;

  updateClockCover(state);

  const hasPlaying = Boolean(state.has_playing);
  els.mediaBtn.classList.toggle("has-playing", hasPlaying);

  const vol = state.volume || {};
  const available = Boolean(vol.available) && isFiniteNum(vol.level);
  const volLevel = available ? Math.round(clampNum(vol.level, 0, 100)) : null;
  els.volSlider.disabled = !available;
  els.volMute.classList.toggle("muted", Boolean(vol.muted));
  updateVolumeIcon(Boolean(vol.muted), volLevel);

  if (!isDraggingVol) {
    if (available) {
      els.volSlider.value = String(volLevel);
      els.volValue.textContent = vol.muted ? "Mudo" : `${volLevel}%`;
    } else {
      els.volValue.textContent = vol.muted ? "Mudo" : "--%";
    }
  }

  if (els.mediaPanel.hidden) return;
  if (draggingAppPid !== null) return;

  const sessions = Array.isArray(state.sessions) ? state.sessions.filter((s) => s && typeof s === "object") : [];
  const frag = document.createDocumentFragment();
  if (!sessions.length) {
    const empty = el("div", "media-empty");
    if (typeof state.error === "string" && state.error.trim()) {
      empty.textContent = state.error;
    } else {
      empty.textContent = "Nenhuma mídia em reprodução no PC no momento. Você ainda pode ajustar o volume acima.";
    }
    frag.appendChild(empty);
  } else {
    for (const s of sessions) {
      frag.appendChild(makeMediaCard(s));
    }
  }
  els.mediaList.replaceChildren(frag);
}

async function sendMediaAction(id, action, btn) {
  if (btn) btn.disabled = true;
  try {
    const res = await postJson("/api/media/control", { id, action });
    if (res && res.state) renderMedia(res.state);
  } catch (err) {
    showToast(err.message || "Falha ao controlar mídia", true);
  } finally {
    if (btn) btn.disabled = false;
  }
}

async function sendVolume(payload) {
  try {
    const res = await postJson("/api/media/volume", payload);
    if (res && res.state) renderMedia(res.state);
  } catch (err) {
    showToast(err.message || "Falha ao ajustar volume", true);
  }
}

function scheduleVolume(action, level, delta = null, pid = null) {
  clearTimeout(volTimer);
  volTimer = setTimeout(() => {
    const body = { action };
    if (level !== null) body.level = level;
    if (delta !== null) body.delta = delta;
    if (pid !== null) body.pid = pid;
    sendVolume(body);
  }, 90);
}

els.volMute.addEventListener("click", () => sendVolume({ action: "toggle_mute" }));
els.volDown.addEventListener("click", () => sendVolume({ action: "step", delta: -5 }));
els.volUp.addEventListener("click", () => sendVolume({ action: "step", delta: 5 }));

els.volSlider.addEventListener("pointerdown", () => { isDraggingVol = true; });
els.volSlider.addEventListener("pointerup", () => { isDraggingVol = false; });
els.volSlider.addEventListener("pointercancel", () => { isDraggingVol = false; });
els.volSlider.addEventListener("input", () => {
  isDraggingVol = true;
  els.volValue.textContent = `${els.volSlider.value}%`;
  updateVolumeIcon(false, Number(els.volSlider.value));
  scheduleVolume("set", Number(els.volSlider.value));
});
els.volSlider.addEventListener("change", () => {
  isDraggingVol = false;
  clearTimeout(volTimer);
  sendVolume({ action: "set", level: Number(els.volSlider.value) });
});

/* ------------------------------------------------------------------ */
/* painel flutuante de acoes rapidas do PC                             */
/* ------------------------------------------------------------------ */
function resetLockConfirm() {
  clearTimeout(lockArmTimer);
  lockArmTimer = null;
  lockArmed = false;
  if (els.actLock) els.actLock.classList.remove("confirming");
  if (els.actLockTitle) els.actLockTitle.textContent = "Bloquear PC";
  if (els.actLockSub) els.actLockSub.textContent = "Bloqueia a sessão do Windows";
}

function setActionButtonsDisabled(disabled) {
  if (els.actLock) els.actLock.disabled = disabled;
  if (els.actScreenOff) els.actScreenOff.disabled = disabled;
  if (els.actAdbConnect) els.actAdbConnect.disabled = disabled;
}

function setActionsOpen(open) {
  if (!els.actionsPanel || !els.actionsBtn) return;
  els.actionsPanel.hidden = !open;
  if (els.actionsBackdrop) els.actionsBackdrop.hidden = !open;
  els.actionsBtn.classList.toggle("active", open);
  els.actionsBtn.setAttribute("aria-expanded", String(open));
  if (open) {
    if (!els.mediaPanel.hidden) setMediaOpen(false);
    closeContextMenu();
  } else {
    resetLockConfirm();
  }
}

async function runQuickAction(url, body, okFallback) {
  if (actionBusy) return;
  actionBusy = true;
  setActionButtonsDisabled(true);
  try {
    const res = await postJson(url, body);
    const msg = res && typeof res.message === "string" && res.message.trim() ? res.message : okFallback;
    showToast(msg);
  } catch (err) {
    showToast(err.message || "Falha ao executar ação", true);
  } finally {
    actionBusy = false;
    setActionButtonsDisabled(false);
  }
}

if (els.actionsBtn) {
  els.actionsBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    setActionsOpen(els.actionsPanel.hidden);
  });
}
if (els.actionsClose) {
  els.actionsClose.addEventListener("click", () => setActionsOpen(false));
}
if (els.actionsBackdrop) {
  els.actionsBackdrop.addEventListener("click", () => setActionsOpen(false));
}
if (els.actLock) {
  els.actLock.addEventListener("click", () => {
    if (actionBusy) return;
    if (!lockArmed) {
      lockArmed = true;
      els.actLock.classList.add("confirming");
      if (els.actLockTitle) els.actLockTitle.textContent = "Confirmar bloqueio?";
      if (els.actLockSub) els.actLockSub.textContent = "Toque novamente em até 4 s";
      clearTimeout(lockArmTimer);
      lockArmTimer = setTimeout(resetLockConfirm, LOCK_CONFIRM_MS);
      return;
    }
    resetLockConfirm();
    runQuickAction("/api/system/action", { action: "lock" }, "PC bloqueado");
  });
}
if (els.actScreenOff) {
  els.actScreenOff.addEventListener("click", () => {
    resetLockConfirm();
    runQuickAction("/api/system/action", { action: "screen_off" }, "Monitor desligado");
  });
}
if (els.actAdbConnect) {
  els.actAdbConnect.addEventListener("click", () => {
    resetLockConfirm();
    runQuickAction("/api/adb/connect", {}, "Celular conectado via USB");
  });
}

/* ------------------------------------------------------------------ */
/* menu de contexto: abrir programas no PC                             */
/* ------------------------------------------------------------------ */
async function loadPrograms(forceRefresh = false) {
  if (programsLoading) return;
  programsLoading = true;
  if (!programsData || forceRefresh) {
    els.programList.replaceChildren(el("div", "cm-empty", forceRefresh ? "Atualizando programas…" : "Carregando programas…"));
  }
  try {
    const res = await fetch(`/api/programs?refresh=${forceRefresh ? 1 : 0}`, { cache: "no-store" });
    if (!res.ok) throw new Error(`Erro ${res.status}`);
    programsData = await res.json();
    renderPrograms();
  } catch (err) {
    els.programList.replaceChildren(el("div", "cm-empty", "Não consegui carregar os programas: " + (err.message || err)));
  } finally {
    programsLoading = false;
  }
}

function makeProgramRow(item) {
  const row = el("div", "cm-item");
  row.setAttribute("role", "none");

  const launchBtn = el("button", "cm-launch");
  launchBtn.type = "button";
  launchBtn.setAttribute("role", "menuitem");

  const name = typeof item.name === "string" && item.name.trim() ? item.name : "Programa";
  const badge = el("span", "cm-badge", name.trim().charAt(0).toUpperCase() || "?");
  badge.style.setProperty("--c", safeHexColor(item.color));
  launchBtn.append(badge, el("span", "cm-name", name));
  launchBtn.addEventListener("click", () => launchProgram(item));

  const pinBtn = el("button", "cm-pin" + (item.pinned ? " pinned" : ""));
  pinBtn.type = "button";
  pinBtn.title = item.kind === "custom" ? "Programa personalizado" : (item.pinned ? "Remover dos favoritos" : "Fixar nos favoritos");
  pinBtn.setAttribute("aria-label", pinBtn.title);
  pinBtn.textContent = item.pinned ? "★" : "☆";
  if (item.kind === "custom") {
    pinBtn.disabled = true;
  } else {
    pinBtn.addEventListener("click", (ev) => {
      ev.stopPropagation();
      togglePin(item);
    });
  }

  row.append(launchBtn, pinBtn);
  return row;
}

function renderPrograms() {
  if (!programsData) return;
  const q = normText(els.programSearch.value);
  const all = Array.isArray(programsData.all) ? programsData.all.filter((p) => p && typeof p === "object") : [];
  const frag = document.createDocumentFragment();

  if (q) {
    const filtered = all.filter(
      (p) => normText(p.name).includes(q) || normText(p.category).includes(q)
    );
    if (!filtered.length) {
      frag.appendChild(el("div", "cm-empty", "Nenhum programa encontrado."));
    } else {
      for (const item of filtered.slice(0, 60)) {
        frag.appendChild(makeProgramRow(item));
      }
    }
  } else {
    const pinned = all.filter((p) => p.pinned);
    const others = all.filter((p) => !p.pinned);
    if (pinned.length) {
      frag.appendChild(el("div", "cm-section", "Favoritos"));
      for (const item of pinned) frag.appendChild(makeProgramRow(item));
      if (others.length) frag.appendChild(el("div", "cm-divider"));
    }
    if (others.length) {
      frag.appendChild(el("div", "cm-section", "Todos os programas"));
      for (const item of others) frag.appendChild(makeProgramRow(item));
    }
    if (!pinned.length && !others.length) {
      frag.appendChild(el("div", "cm-empty", "Nenhum programa encontrado no PC."));
    }
  }
  els.programList.replaceChildren(frag);
}

async function launchProgram(item) {
  closeContextMenu();
  const name = typeof item.name === "string" ? item.name : "programa";
  showToast(`Abrindo ${name}…`);
  try {
    const res = await postJson("/api/programs/launch", { id: item.id });
    if (res && res.ok) {
      showToast(`${typeof res.name === "string" ? res.name : name} iniciado no PC`);
    }
  } catch (err) {
    showToast(err.message || `Falha ao abrir ${name}`, true);
  }
}

async function togglePin(item) {
  try {
    const res = await postJson("/api/programs/pin", { id: item.id, pinned: !item.pinned });
    if (res && res.ok) {
      programsData = res;
      renderPrograms();
    }
  } catch (err) {
    showToast(err.message || "Falha ao atualizar favorito", true);
  }
}

function positionContextMenu(x, y) {
  const menu = els.contextMenu;
  menu.hidden = false;
  const pad = 8;
  const rect = menu.getBoundingClientRect();
  const maxLeft = Math.max(pad, window.innerWidth - rect.width - pad);
  const maxTop = Math.max(pad, window.innerHeight - rect.height - pad);
  const left = Math.min(Math.max(pad, x), maxLeft);
  const top = Math.min(Math.max(pad, y), maxTop);
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;
}

function openContextMenuAt(x, y) {
  if (!els.mediaPanel.hidden) setMediaOpen(false);
  if (els.actionsPanel && !els.actionsPanel.hidden) setActionsOpen(false);
  els.menuBtn.classList.add("active");
  els.menuBtn.setAttribute("aria-expanded", "true");
  positionContextMenu(x, y);
  if (!programsData) loadPrograms(false);
  else renderPrograms();
  setTimeout(() => {
    if (window.matchMedia("(pointer: fine)").matches && window.innerWidth >= 700) {
      els.programSearch.focus();
    }
  }, 20);
}

function closeContextMenu() {
  if (els.contextMenu.hidden) return;
  els.contextMenu.hidden = true;
  els.menuBtn.classList.remove("active");
  els.menuBtn.setAttribute("aria-expanded", "false");
}

els.menuBtn.addEventListener("click", (ev) => {
  ev.stopPropagation();
  if (!els.contextMenu.hidden) {
    closeContextMenu();
    return;
  }
  const r = els.menuBtn.getBoundingClientRect();
  openContextMenuAt(r.right - 320, r.bottom + 8);
});

els.programsRefresh.addEventListener("click", () => loadPrograms(true));
els.programSearch.addEventListener("input", () => renderPrograms());

// Clique direito no desktop abre o menu de contexto de programas
document.addEventListener("contextmenu", (ev) => {
  if (ev.target.closest("input, textarea, img.preview, #lightbox, #onboardingOverlay")) return;
  ev.preventDefault();
  openContextMenuAt(ev.clientX, ev.clientY);
});

document.addEventListener("click", (ev) => {
  if (!els.contextMenu.hidden && !ev.target.closest("#contextMenu") && !ev.target.closest("#menuBtn")) {
    closeContextMenu();
  }
});

/* ------------------------------------------------------------------ */
/* relogio com capa da musica em reproducao ao fundo                   */
/* ------------------------------------------------------------------ */
function getClockSession(state) {
  const sessions = state && Array.isArray(state.sessions) ? state.sessions : [];
  if (!sessions.length) return null;
  const playingWithCover = sessions.find((s) => s && s.status === "playing" && isSafeThumbUrl(s.thumbnail));
  if (playingWithCover) return playingWithCover;
  const playing = sessions.find((s) => s && s.status === "playing");
  if (playing) return playing;
  const current = sessions.find((s) => s && s.is_current);
  if (current) return current;
  const standby = sessions.find((s) => s && (s.status === "paused" || s.status === "opened" || s.status === "changing"));
  return standby || null;
}

function applyClockBgImage(container, imgEl, url) {
  if (!container || !imgEl) return;
  if (!url) {
    container.classList.remove("has-cover");
    imgEl.removeAttribute("src");
    return;
  }
  const loader = new Image();
  loader.onload = () => {
    if (currentClockCoverUrl === url) {
      imgEl.src = url;
      container.classList.add("has-cover");
    }
  };
  loader.onerror = () => {
    if (currentClockCoverUrl === url) {
      container.classList.remove("has-cover");
      imgEl.removeAttribute("src");
    }
  };
  loader.src = url;
}

function updateClockCover(state) {
  const active = getClockSession(state);
  currentClockSessionId = active ? active.id : null;

  const nextUrl = active && isSafeThumbUrl(active.thumbnail) ? active.thumbnail : "";
  if (nextUrl !== currentClockCoverUrl) {
    currentClockCoverUrl = nextUrl;
    applyClockBgImage(els.clockWidget, els.clockWidgetBg, nextUrl);
    applyClockBgImage(els.clockOverlay, els.clockOverlayBg, nextUrl);
  }

  const isPlaying = Boolean(active && active.status === "playing");
  const iconSpec = [["path", { d: isPlaying ? "M6 5h4v14H6zm8 0h4v14h-4z" : "M8 5v14l11-7z" }]];
  setSvgChildren(els.clockWidgetPlayIcon, iconSpec);
  setSvgChildren(els.clockPlayIcon, iconSpec);

  if (active) {
    const title = active.title || active.app_name || "Sem título";
    const sub = [active.artist, active.album].filter((v) => typeof v === "string" && v.trim()).join(" · ") || active.app_name || "";
    if (els.clockWidgetMedia) {
      if (els.clockWidgetTitle) els.clockWidgetTitle.textContent = title;
      if (els.clockWidgetArtist) els.clockWidgetArtist.textContent = sub;
      els.clockWidgetMedia.hidden = false;
    }
    if (els.clockNowPlaying) {
      els.clockTrackTitle.textContent = title;
      els.clockTrackArtist.textContent = sub;
      if (nextUrl && els.clockThumbWrap && els.clockThumbImg) {
        els.clockThumbImg.src = nextUrl;
        els.clockThumbWrap.hidden = false;
      } else if (els.clockThumbWrap) {
        els.clockThumbWrap.hidden = true;
        if (els.clockThumbImg) els.clockThumbImg.removeAttribute("src");
      }
      els.clockNowPlaying.hidden = false;
    }
  } else {
    if (els.clockWidgetMedia) els.clockWidgetMedia.hidden = true;
    if (els.clockNowPlaying) els.clockNowPlaying.hidden = true;
  }
}

function updateClockTime() {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, "0");
  const mm = String(now.getMinutes()).padStart(2, "0");
  const ss = String(now.getSeconds()).padStart(2, "0");
  const hm = `${hh}:${mm}`;
  const secText = `:${ss}`;
  const dateShort = now.toLocaleDateString("pt-BR", {
    weekday: "short",
    day: "numeric",
    month: "long",
  });
  const dateFull = now.toLocaleDateString("pt-BR", {
    weekday: "long",
    day: "numeric",
    month: "long",
  });

  if (els.clockWidgetTime) els.clockWidgetTime.textContent = hm;
  if (els.clockWidgetSec) els.clockWidgetSec.textContent = secText;
  if (els.clockWidgetDate) els.clockWidgetDate.textContent = dateShort;
  if (els.clockBigTime) els.clockBigTime.textContent = hm;
  if (els.clockBigSec) els.clockBigSec.textContent = secText;
  if (els.clockBigDate) els.clockBigDate.textContent = dateFull;
}

async function requestClockWakeLock() {
  if (!("wakeLock" in navigator) || clockWakeLock) return;
  try {
    clockWakeLock = await navigator.wakeLock.request("screen");
    clockWakeLock.addEventListener("release", () => {
      clockWakeLock = null;
    });
  } catch (_) {}
}

function releaseClockWakeLock() {
  if (!clockWakeLock) return;
  try {
    clockWakeLock.release();
  } catch (_) {}
  clockWakeLock = null;
}

function setClockOpen(open) {
  if (!els.clockOverlay) return;
  els.clockOverlay.hidden = !open;
  if (els.clockBtn) {
    els.clockBtn.classList.toggle("active", open);
    els.clockBtn.setAttribute("aria-expanded", String(open));
  }
  if (open) {
    if (!els.mediaPanel.hidden) setMediaOpen(false);
    if (els.actionsPanel && !els.actionsPanel.hidden) setActionsOpen(false);
    closeContextMenu();
    updateClockTime();
    updateClockCover(mediaState);
    requestClockWakeLock();
  } else {
    releaseClockWakeLock();
  }
}

if (els.clockBtn) {
  els.clockBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    setClockOpen(els.clockOverlay.hidden);
  });
}
if (els.clockWidget) {
  els.clockWidget.addEventListener("click", () => setClockOpen(true));
}
if (els.clockExpandBtn) {
  els.clockExpandBtn.addEventListener("click", (ev) => {
    ev.stopPropagation();
    setClockOpen(true);
  });
}
if (els.clockCloseBtn) {
  els.clockCloseBtn.addEventListener("click", () => setClockOpen(false));
}
if (els.clockNotifBadge) {
  els.clockNotifBadge.addEventListener("click", () => setClockOpen(false));
}
if (els.clockPrev) {
  els.clockPrev.addEventListener("click", () => sendMediaAction(currentClockSessionId, "previous", els.clockPrev));
}
if (els.clockPlayPause) {
  els.clockPlayPause.addEventListener("click", () => sendMediaAction(currentClockSessionId, "play_pause", els.clockPlayPause));
}
if (els.clockNext) {
  els.clockNext.addEventListener("click", () => sendMediaAction(currentClockSessionId, "next", els.clockNext));
}
if (els.clockWidgetPrev) {
  els.clockWidgetPrev.addEventListener("click", (ev) => {
    ev.stopPropagation();
    sendMediaAction(currentClockSessionId, "previous", els.clockWidgetPrev);
  });
}
if (els.clockWidgetPlay) {
  els.clockWidgetPlay.addEventListener("click", (ev) => {
    ev.stopPropagation();
    sendMediaAction(currentClockSessionId, "play_pause", els.clockWidgetPlay);
  });
}
if (els.clockWidgetNext) {
  els.clockWidgetNext.addEventListener("click", (ev) => {
    ev.stopPropagation();
    sendMediaAction(currentClockSessionId, "next", els.clockWidgetNext);
  });
}

/* ------------------------------------------------------------------ */
/* lightbox da imagem                                                  */
/* ------------------------------------------------------------------ */
function openLightbox(src) {
  if (!isSafeNotifImageUrl(src)) return;
  els.lightboxImg.src = src;
  els.lightbox.hidden = false;
}
function closeLightbox() {
  els.lightbox.hidden = true;
  els.lightboxImg.removeAttribute("src");
}
els.lightbox.addEventListener("click", closeLightbox);
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    if (els.onboardingOverlay && !els.onboardingOverlay.hidden) {
      closeOnboarding();
      return;
    }
    closeLightbox();
    closeContextMenu();
    if (els.clockOverlay && !els.clockOverlay.hidden) setClockOpen(false);
    if (!els.mediaPanel.hidden) setMediaOpen(false);
    if (els.actionsPanel && !els.actionsPanel.hidden) setActionsOpen(false);
  }
});

/* ------------------------------------------------------------------ */
/* guia inicial (onboarding) de 4 etapas                               */
/* ------------------------------------------------------------------ */
let onboardingStep = 0;
let onboardingOpener = null;
const onboardSteps = els.onboardingOverlay ? [...els.onboardingOverlay.querySelectorAll(".onboard-step")] : [];
const onboardDots = els.onboardingOverlay ? [...els.onboardingOverlay.querySelectorAll(".onboard-dot")] : [];

function markOnboardingDone() {
  try {
    localStorage.setItem(ONBOARDING_STORAGE_KEY, "1");
  } catch (_) {}
}

function shouldAutoOpenOnboarding() {
  if (new URLSearchParams(location.search).has("snapshot")) return false;
  try {
    return localStorage.getItem(ONBOARDING_STORAGE_KEY) !== "1";
  } catch (_) {
    return false;
  }
}

function syncOnboardingInstallBtn() {
  if (!els.onboardInstallBtn) return;
  const canInstall = Boolean(deferredInstall) && !isStandalone();
  els.onboardInstallBtn.hidden = !canInstall;
}

function renderOnboardingStep(index) {
  const total = onboardSteps.length;
  if (!total) return;
  onboardingStep = Math.max(0, Math.min(total - 1, index));

  onboardSteps.forEach((stepEl, i) => {
    stepEl.hidden = i !== onboardingStep;
  });
  onboardDots.forEach((dotEl, i) => {
    const active = i === onboardingStep;
    dotEl.classList.toggle("active", active);
    dotEl.setAttribute("aria-selected", String(active));
    if (active) dotEl.setAttribute("aria-current", "step");
    else dotEl.removeAttribute("aria-current");
  });

  if (els.onboardStepLabel) {
    els.onboardStepLabel.textContent = `Passo ${onboardingStep + 1} de ${total}`;
  }
  if (els.onboardBack) {
    els.onboardBack.hidden = onboardingStep === 0;
  }
  if (els.onboardNext) {
    els.onboardNext.textContent = onboardingStep === total - 1 ? "Começar a usar" : "Próximo";
  }
  if (els.onboardBody) {
    els.onboardBody.scrollTop = 0;
  }
  syncOnboardingInstallBtn();
}

function openOnboarding(opener = null) {
  if (!els.onboardingOverlay || !onboardSteps.length) return;
  onboardingOpener = opener;
  closeLightbox();
  closeContextMenu();
  if (els.mediaPanel && !els.mediaPanel.hidden) setMediaOpen(false);
  if (els.actionsPanel && !els.actionsPanel.hidden) setActionsOpen(false);
  if (els.clockOverlay && !els.clockOverlay.hidden) setClockOpen(false);

  renderOnboardingStep(0);
  els.onboardingOverlay.hidden = false;
  if (els.onboardNext) {
    els.onboardNext.focus();
  }
}

function closeOnboarding() {
  if (!els.onboardingOverlay || els.onboardingOverlay.hidden) return;
  els.onboardingOverlay.hidden = true;
  markOnboardingDone();
  if (onboardingOpener && typeof onboardingOpener.focus === "function") {
    onboardingOpener.focus();
  }
  onboardingOpener = null;
}

if (els.helpBtn) {
  els.helpBtn.addEventListener("click", () => openOnboarding(els.helpBtn));
}
if (els.onboardSkip) {
  els.onboardSkip.addEventListener("click", closeOnboarding);
}
if (els.onboardBack) {
  els.onboardBack.addEventListener("click", () => renderOnboardingStep(onboardingStep - 1));
}
if (els.onboardNext) {
  els.onboardNext.addEventListener("click", () => {
    if (onboardingStep >= onboardSteps.length - 1) {
      closeOnboarding();
    } else {
      renderOnboardingStep(onboardingStep + 1);
    }
  });
}
if (els.onboardingOverlay) {
  els.onboardingOverlay.addEventListener("click", (ev) => {
    if (ev.target === els.onboardingOverlay) closeOnboarding();
  });
}
onboardDots.forEach((dotEl) => {
  dotEl.addEventListener("click", () => {
    const idx = Number(dotEl.dataset.dot);
    if (Number.isInteger(idx)) renderOnboardingStep(idx);
  });
});

/* ------------------------------------------------------------------ */
/* PWA: instalar como app (sem barra do navegador)                     */
/* ------------------------------------------------------------------ */
let deferredInstall = null;

function isStandalone() {
  return (
    window.matchMedia("(display-mode: standalone)").matches ||
    window.matchMedia("(display-mode: fullscreen)").matches ||
    window.matchMedia("(display-mode: minimal-ui)").matches ||
    window.navigator.standalone === true
  );
}

async function promptInstallApp() {
  if (!deferredInstall) return;
  els.installBar.hidden = true;
  if (els.onboardInstallBtn) els.onboardInstallBtn.hidden = true;
  deferredInstall.prompt();
  try {
    const choice = await deferredInstall.userChoice;
    console.log("instalacao:", choice && choice.outcome);
  } catch (_) {}
  deferredInstall = null;
  syncOnboardingInstallBtn();
}

window.addEventListener("beforeinstallprompt", (event) => {
  event.preventDefault();
  deferredInstall = event;
  syncOnboardingInstallBtn();
  if (isStandalone()) return;
  let dismissed = false;
  try {
    dismissed = localStorage.getItem("companion_install_hidden") === "1";
  } catch (_) {}
  if (!dismissed) els.installBar.hidden = false;
});

window.addEventListener("appinstalled", () => {
  deferredInstall = null;
  els.installBar.hidden = true;
  syncOnboardingInstallBtn();
});

els.installBtn.addEventListener("click", promptInstallApp);
if (els.onboardInstallBtn) {
  els.onboardInstallBtn.addEventListener("click", promptInstallApp);
}

els.installClose.addEventListener("click", () => {
  els.installBar.hidden = true;
  try {
    localStorage.setItem("companion_install_hidden", "1");
  } catch (_) {}
});

if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("/sw.js").catch((err) => console.warn("service worker nao registrou:", err));
}

/* ------------------------------------------------------------------ */
/* inicio                                                              */
/* ------------------------------------------------------------------ */
if (isStandalone()) document.body.classList.add("standalone");
updateClockTime();
setInterval(updateClockTime, 1000);
setInterval(refreshTimes, 20000);
setInterval(() => {
  if (document.visibilityState === "visible") fetchSystemStats();
}, STATS_POLL_MS);

// Quando o celular volta da tela bloqueada / segundo plano, revalida SSE e estado
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") {
    updateClockTime();
    fetchSystemStats();
    if (els.clockOverlay && !els.clockOverlay.hidden) {
      requestClockWakeLock();
    }
    syncOnce();
    if (!eventSource || eventSource.readyState === EventSource.CLOSED) {
      connect();
    }
  }
});

// Fallback caso o SSE esteja caido
setInterval(() => {
  if (!sseConnected) syncOnce();
}, 4000);

loadTitle();
fetchSystemStats();
if (new URLSearchParams(location.search).has("snapshot")) {
  syncOnce();
} else {
  connect();
  if (shouldAutoOpenOnboarding()) openOnboarding(null);
}
