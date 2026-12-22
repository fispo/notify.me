(function () {
  "use strict";

  const themeToggle = document.getElementById("themeToggle");
  const themeIcon = document.getElementById("themeIcon");
  const mockTime = document.getElementById("mockTime");
  const mockSec = document.getElementById("mockSec");
  const mockDate = document.getElementById("mockDate");
  const downloadBtn = document.getElementById("downloadBtn");
  const githubBtn = document.getElementById("githubBtn");
  const navGithub = document.getElementById("navGithub");
  const versionBadge = document.getElementById("versionBadge");
  const releaseMeta = document.getElementById("releaseMeta");

  function setTheme(mode) {
    const next = mode === "light" ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    if (themeIcon) themeIcon.textContent = next === "light" ? "☾" : "☀";
    try {
      localStorage.setItem("companion_lp_theme", next);
    } catch (_) {}
  }

  let savedTheme = null;
  try {
    savedTheme = localStorage.getItem("companion_lp_theme");
  } catch (_) {}
  const prefersLight = window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches;
  setTheme(savedTheme || (prefersLight ? "light" : "dark"));

  if (themeToggle) {
    themeToggle.addEventListener("click", () => {
      const current = document.documentElement.dataset.theme === "light" ? "light" : "dark";
      setTheme(current === "light" ? "dark" : "light");
    });
  }

  /* ---------- Relógio ao vivo (Hero + Telas de prévia) ---------- */
  const liveHhmmNodes = document.querySelectorAll(".live-hhmm");
  const liveSsNodes = document.querySelectorAll(".live-ss");
  const liveDateNodes = document.querySelectorAll(".live-date");

  function updateClocks() {
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, "0");
    const mm = String(now.getMinutes()).padStart(2, "0");
    const ss = String(now.getSeconds()).padStart(2, "0");
    const hhmm = hh + ":" + mm;
    const secStr = ":" + ss;
    const dateStr = now.toLocaleDateString("pt-BR", {
      weekday: "long",
      day: "numeric",
      month: "short",
    });

    if (mockTime) mockTime.textContent = hhmm;
    if (mockSec) mockSec.textContent = secStr;
    if (mockDate) mockDate.textContent = dateStr;

    liveHhmmNodes.forEach((el) => { el.textContent = hhmm; });
    liveSsNodes.forEach((el) => { el.textContent = secStr; });
    liveDateNodes.forEach((el) => { el.textContent = dateStr; });
  }
  updateClocks();
  setInterval(updateClocks, 1000);

  /* ---------- Utilitário seguro ---------- */
  function stripAccents(value) {
    return String(value || "")
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .toLowerCase();
  }

  /* ---------- Showcase interativo das 5 principais telas ---------- */
  const screenOrder = ["notificacoes", "standby", "midia", "launcher", "acoes"];
  const tabButtons = Array.from(document.querySelectorAll(".showcase-tab"));
  const panels = Array.from(document.querySelectorAll(".showcase-panel"));
  const prevScreenBtn = document.getElementById("prevScreenBtn");
  const nextScreenBtn = document.getElementById("nextScreenBtn");
  const screenCounter = document.getElementById("screenCounter");
  let activeScreenIndex = 0;

  function activateScreen(name, focusTab) {
    const idx = screenOrder.indexOf(name);
    if (idx === -1) return;
    activeScreenIndex = idx;

    tabButtons.forEach((btn) => {
      const isActive = btn.dataset.screen === name;
      btn.classList.toggle("active", isActive);
      btn.setAttribute("aria-selected", isActive ? "true" : "false");
      btn.tabIndex = isActive ? 0 : -1;
      if (isActive && focusTab) btn.focus();
    });

    panels.forEach((panel) => {
      const isActive = panel.id === "panel-" + name;
      panel.classList.toggle("active", isActive);
      panel.hidden = !isActive;
    });

    if (screenCounter) {
      screenCounter.textContent = (idx + 1) + " de " + screenOrder.length;
    }
  }

  tabButtons.forEach((btn) => {
    btn.addEventListener("click", () => {
      activateScreen(btn.dataset.screen, false);
    });
    btn.addEventListener("keydown", (event) => {
      let nextIdx = -1;
      if (event.key === "ArrowRight") nextIdx = (activeScreenIndex + 1) % screenOrder.length;
      else if (event.key === "ArrowLeft") nextIdx = (activeScreenIndex - 1 + screenOrder.length) % screenOrder.length;
      else if (event.key === "Home") nextIdx = 0;
      else if (event.key === "End") nextIdx = screenOrder.length - 1;
      if (nextIdx !== -1) {
        event.preventDefault();
        activateScreen(screenOrder[nextIdx], true);
      }
    });
  });

  if (prevScreenBtn) {
    prevScreenBtn.addEventListener("click", () => {
      const nextIdx = (activeScreenIndex - 1 + screenOrder.length) % screenOrder.length;
      activateScreen(screenOrder[nextIdx], false);
    });
  }

  if (nextScreenBtn) {
    nextScreenBtn.addEventListener("click", () => {
      const nextIdx = (activeScreenIndex + 1) % screenOrder.length;
      activateScreen(screenOrder[nextIdx], false);
    });
  }

  document.querySelectorAll("[data-goto-screen]").forEach((el) => {
    el.addEventListener("click", () => {
      activateScreen(el.dataset.gotoScreen, false);
    });
  });

  /* ---------- Tela 1: Notificações filtráveis e descartáveis ---------- */
  const demoNotifications = [
    {
      id: "wa",
      letter: "W",
      avatarClass: "mock-av-green",
      app: "WHATSAPP",
      time: "agora",
      title: "Ana",
      body: "Cheguei! Me avisa quando sair.",
    },
    {
      id: "out",
      letter: "O",
      avatarClass: "mock-av-blue",
      app: "OUTLOOK",
      time: "há 2 min",
      title: "Release v2.1.0 publicada",
      body: "CompanionSetup.exe pronto para download.",
    },
    {
      id: "dc",
      letter: "D",
      avatarClass: "mock-av-purple",
      app: "DISCORD",
      time: "há 6 min",
      title: "Mateus",
      body: "Commit passou nos testes!",
    },
  ];
  const dismissedIds = new Set();
  const demoNotifList = document.getElementById("demoNotifList");
  const demoNotifFilter = document.getElementById("demoNotifFilter");
  const demoNotifRestore = document.getElementById("demoNotifRestore");
  const demoNotifCount = document.getElementById("demoNotifCount");

  function renderDemoNotifications() {
    if (!demoNotifList) return;
    const query = stripAccents(demoNotifFilter ? demoNotifFilter.value.trim() : "");
    demoNotifList.textContent = "";

    const active = demoNotifications.filter((item) => !dismissedIds.has(item.id));
    const visible = query
      ? active.filter((item) => stripAccents(item.app + " " + item.title + " " + item.body).includes(query))
      : active;

    if (demoNotifCount) {
      demoNotifCount.textContent =
        active.length === 1 ? "1 notificação no PC" : active.length + " notificações no PC";
    }
    if (demoNotifRestore) {
      demoNotifRestore.hidden = dismissedIds.size === 0;
    }

    if (visible.length === 0) {
      const empty = document.createElement("div");
      empty.className = "mock-empty";
      empty.textContent = dismissedIds.size > 0 && active.length === 0
        ? "Todas as notificações foram ocultadas."
        : "Nenhuma notificação corresponde à busca.";
      demoNotifList.appendChild(empty);
      return;
    }

    visible.forEach((item) => {
      const card = document.createElement("div");
      card.className = "mock-card";

      const av = document.createElement("div");
      av.className = "mock-avatar " + item.avatarClass;
      av.setAttribute("aria-hidden", "true");
      av.textContent = item.letter;

      const body = document.createElement("div");
      body.className = "mock-body";

      const top = document.createElement("div");
      top.className = "mock-top";
      const appSpan = document.createElement("span");
      appSpan.textContent = item.app;
      const timeSpan = document.createElement("span");
      timeSpan.textContent = item.time;
      top.appendChild(appSpan);
      top.appendChild(timeSpan);

      const title = document.createElement("strong");
      title.textContent = item.title;

      const text = document.createElement("p");
      text.textContent = item.body;

      body.appendChild(top);
      body.appendChild(title);
      body.appendChild(text);

      const dismiss = document.createElement("button");
      dismiss.className = "mock-dismiss-btn";
      dismiss.type = "button";
      dismiss.title = "Ocultar notificação";
      dismiss.setAttribute("aria-label", "Ocultar notificação de " + item.title);
      dismiss.textContent = "✕";
      dismiss.addEventListener("click", () => {
        dismissedIds.add(item.id);
        renderDemoNotifications();
      });

      card.appendChild(av);
      card.appendChild(body);
      card.appendChild(dismiss);
      demoNotifList.appendChild(card);
    });
  }

  if (demoNotifFilter) {
    demoNotifFilter.addEventListener("input", renderDemoNotifications);
  }
  if (demoNotifRestore) {
    demoNotifRestore.addEventListener("click", () => {
      dismissedIds.clear();
      renderDemoNotifications();
    });
  }
  renderDemoNotifications();

  /* ---------- Tela 1 + Tela 2: Estado de reprodução / StandBy ---------- */
  const demoTracks = [
    { title: "Midnight City", artist: "M83 · Hurry Up, We're Dreaming", theme: "track-theme-0" },
    { title: "Resonance", artist: "HOME · Odyssey", theme: "track-theme-1" },
    { title: "Nightcall", artist: "Kavinsky · OutRun", theme: "track-theme-2" },
  ];
  let trackIdx = 0;
  let isPlaying = true;

  const standbyFrame = document.getElementById("standbyFrame");
  const standbyTrackTitle = document.getElementById("standbyTrackTitle");
  const standbyTrackArtist = document.getElementById("standbyTrackArtist");
  const standbyPrev = document.getElementById("standbyPrev");
  const standbyPlay = document.getElementById("standbyPlay");
  const standbyNext = document.getElementById("standbyNext");
  const demoWidgetTrack = document.getElementById("demoWidgetTrack");
  const demoWidgetArtist = document.getElementById("demoWidgetArtist");
  const demoWidgetPlay = document.getElementById("demoWidgetPlay");

  function renderPlayback() {
    const track = demoTracks[trackIdx];
    const icon = isPlaying ? "⏸" : "▶";
    if (standbyFrame) {
      demoTracks.forEach((t) => standbyFrame.classList.remove(t.theme));
      standbyFrame.classList.add(track.theme);
    }
    if (standbyTrackTitle) standbyTrackTitle.textContent = track.title;
    if (standbyTrackArtist) standbyTrackArtist.textContent = track.artist;
    if (standbyPlay) standbyPlay.textContent = icon;
    if (demoWidgetTrack) demoWidgetTrack.textContent = track.title;
    if (demoWidgetArtist) {
      demoWidgetArtist.textContent = track.artist.split(" · ")[0] + (isPlaying ? " · Tocando agora" : " · Pausado");
    }
    if (demoWidgetPlay) demoWidgetPlay.textContent = icon;
  }

  if (standbyPrev) {
    standbyPrev.addEventListener("click", () => {
      trackIdx = (trackIdx - 1 + demoTracks.length) % demoTracks.length;
      renderPlayback();
    });
  }
  if (standbyNext) {
    standbyNext.addEventListener("click", () => {
      trackIdx = (trackIdx + 1) % demoTracks.length;
      renderPlayback();
    });
  }
  if (standbyPlay) {
    standbyPlay.addEventListener("click", () => {
      isPlaying = !isPlaying;
      renderPlayback();
    });
  }
  if (demoWidgetPlay) {
    demoWidgetPlay.addEventListener("click", () => {
      isPlaying = !isPlaying;
      renderPlayback();
    });
  }
  renderPlayback();

  /* ---------- Tela 3: Mixer de Mídias & Volume ---------- */
  const demoMasterVol = document.getElementById("demoMasterVol");
  const demoMasterVal = document.getElementById("demoMasterVal");
  const demoMuteBtn = document.getElementById("demoMuteBtn");
  const demoVolDown = document.getElementById("demoVolDown");
  const demoVolUp = document.getElementById("demoVolUp");
  let masterMuted = false;

  function renderMasterVol() {
    if (!demoMasterVol || !demoMasterVal || !demoMuteBtn) return;
    const val = Number(demoMasterVol.value);
    demoMasterVal.textContent = masterMuted ? "0%" : val + "%";
    demoMuteBtn.textContent = masterMuted || val === 0 ? "🔇" : "🔊";
    demoMuteBtn.classList.toggle("muted", masterMuted || val === 0);
  }

  if (demoMasterVol) {
    demoMasterVol.addEventListener("input", () => {
      if (masterMuted && Number(demoMasterVol.value) > 0) masterMuted = false;
      renderMasterVol();
    });
  }
  if (demoMuteBtn) {
    demoMuteBtn.addEventListener("click", () => {
      masterMuted = !masterMuted;
      renderMasterVol();
    });
  }
  if (demoVolDown && demoMasterVol) {
    demoVolDown.addEventListener("click", () => {
      masterMuted = false;
      demoMasterVol.value = String(Math.max(0, Number(demoMasterVol.value) - 5));
      renderMasterVol();
    });
  }
  if (demoVolUp && demoMasterVol) {
    demoVolUp.addEventListener("click", () => {
      masterMuted = false;
      demoMasterVol.value = String(Math.min(100, Number(demoMasterVol.value) + 5));
      renderMasterVol();
    });
  }
  renderMasterVol();

  document.querySelectorAll("[data-app-vol]").forEach((slider) => {
    const id = slider.dataset.appVol;
    const label = document.querySelector('[data-app-val="' + id + '"]');
    slider.addEventListener("input", () => {
      if (label) label.textContent = slider.value + "%";
    });
  });

  document.querySelectorAll("[data-app-toggle]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const paused = btn.classList.toggle("paused");
      btn.textContent = paused ? "▶" : "⏸";
    });
  });

  /* ---------- Tela 4: Launcher de Programas (busca sem acentos + favoritos) ---------- */
  const demoPrograms = [
    { id: "vscode", name: "Visual Studio Code", letter: "V", color: "mock-av-blue", fav: true },
    { id: "chrome", name: "Google Chrome", letter: "C", color: "mock-av-amber", fav: true },
    { id: "spotify", name: "Spotify", letter: "S", color: "mock-av-green", fav: true },
    { id: "explorer", name: "Explorador de Arquivos", letter: "E", color: "mock-av-amber", fav: false },
    { id: "camera", name: "Câmera & Fotos", letter: "F", color: "mock-av-purple", fav: false },
    { id: "settings", name: "Configurações do Windows", letter: "W", color: "mock-av-blue", fav: false },
    { id: "terminal", name: "Terminal do Windows", letter: ">", color: "mock-av-green", fav: false },
  ];
  const demoLauncherSearch = document.getElementById("demoLauncherSearch");
  const demoLauncherList = document.getElementById("demoLauncherList");
  const demoLauncherToast = document.getElementById("demoLauncherToast");
  let launcherToastTimer = null;

  function showInlineToast(el, message, timerRef) {
    if (!el) return null;
    if (timerRef) clearTimeout(timerRef);
    el.textContent = message;
    el.hidden = false;
    return setTimeout(() => { el.hidden = true; }, 2200);
  }

  function appendLauncherGroup(title, items) {
    if (!demoLauncherList || items.length === 0) return;
    const heading = document.createElement("div");
    heading.className = "mock-launcher-group";
    heading.textContent = title;
    demoLauncherList.appendChild(heading);

    items.forEach((prog) => {
      const row = document.createElement("div");
      row.className = "mock-launcher-item";

      const launchBtn = document.createElement("button");
      launchBtn.className = "mock-launcher-launch";
      launchBtn.type = "button";

      const ico = document.createElement("span");
      ico.className = "mock-launcher-ico " + prog.color;
      ico.setAttribute("aria-hidden", "true");
      ico.textContent = prog.letter;

      const label = document.createElement("span");
      label.textContent = prog.name;

      launchBtn.appendChild(ico);
      launchBtn.appendChild(label);
      launchBtn.addEventListener("click", () => {
        launcherToastTimer = showInlineToast(
          demoLauncherToast,
          "Prévia: abrindo " + prog.name + " no PC…",
          launcherToastTimer
        );
      });

      const favBtn = document.createElement("button");
      favBtn.className = "mock-fav-btn" + (prog.fav ? " fav" : "");
      favBtn.type = "button";
      favBtn.title = prog.fav ? "Remover dos favoritos" : "Favoritar";
      favBtn.setAttribute("aria-label", (prog.fav ? "Remover dos favoritos " : "Favoritar ") + prog.name);
      favBtn.textContent = prog.fav ? "★" : "☆";
      favBtn.addEventListener("click", () => {
        prog.fav = !prog.fav;
        renderLauncher();
      });

      row.appendChild(launchBtn);
      row.appendChild(favBtn);
      demoLauncherList.appendChild(row);
    });
  }

  function renderLauncher() {
    if (!demoLauncherList) return;
    const query = stripAccents(demoLauncherSearch ? demoLauncherSearch.value.trim() : "");
    demoLauncherList.textContent = "";

    const filtered = query
      ? demoPrograms.filter((p) => stripAccents(p.name).includes(query))
      : demoPrograms;

    if (filtered.length === 0) {
      const empty = document.createElement("div");
      empty.className = "mock-empty";
      empty.textContent = "Nenhum programa encontrado.";
      demoLauncherList.appendChild(empty);
      return;
    }

    appendLauncherGroup("Favoritos", filtered.filter((p) => p.fav));
    appendLauncherGroup("Todos", filtered.filter((p) => !p.fav));
  }

  if (demoLauncherSearch) {
    demoLauncherSearch.addEventListener("input", renderLauncher);
  }
  renderLauncher();

  /* ---------- Tela 5: Ações Rápidas (confirmação em 2 toques) ---------- */
  const demoLockBtn = document.getElementById("demoLockBtn");
  const demoLockLabel = document.getElementById("demoLockLabel");
  const demoScreenBtn = document.getElementById("demoScreenBtn");
  const demoUsbBtn = document.getElementById("demoUsbBtn");
  const demoActionToast = document.getElementById("demoActionToast");
  let lockConfirmTimer = null;
  let actionToastTimer = null;
  let lockArmed = false;

  function resetLockConfirm() {
    lockArmed = false;
    if (lockConfirmTimer) {
      clearTimeout(lockConfirmTimer);
      lockConfirmTimer = null;
    }
    if (demoLockBtn) demoLockBtn.classList.remove("confirming");
    if (demoLockLabel) demoLockLabel.textContent = "Bloquear PC";
  }

  if (demoLockBtn) {
    demoLockBtn.addEventListener("click", () => {
      if (!lockArmed) {
        lockArmed = true;
        demoLockBtn.classList.add("confirming");
        if (demoLockLabel) demoLockLabel.textContent = "Confirmar bloqueio?";
        lockConfirmTimer = setTimeout(resetLockConfirm, 4000);
        return;
      }
      resetLockConfirm();
      actionToastTimer = showInlineToast(
        demoActionToast,
        "Prévia: estação bloqueada via LockWorkStation().",
        actionToastTimer
      );
    });
  }

  if (demoScreenBtn) {
    demoScreenBtn.addEventListener("click", () => {
      resetLockConfirm();
      actionToastTimer = showInlineToast(
        demoActionToast,
        "Prévia: sinal enviado para desligar o monitor.",
        actionToastTimer
      );
    });
  }

  if (demoUsbBtn) {
    demoUsbBtn.addEventListener("click", () => {
      resetLockConfirm();
      actionToastTimer = showInlineToast(
        demoActionToast,
        "Prévia: túnel USB (adb reverse) ativado.",
        actionToastTimer
      );
    });
  }

  /* ---------- GitHub release metadata ---------- */
  const SAFE_SLUG = /^[A-Za-z0-9_.-]+$/;
  const DEFAULT_REPO = "fispo/notify.me";

  function detectRepo() {
    const host = location.hostname || "";
    if (!host.endsWith(".github.io")) return null;
    const owner = host.slice(0, -".github.io".length);
    const parts = (location.pathname || "").split("/").filter(Boolean);
    const repo = parts[0] || "";
    if (!SAFE_SLUG.test(owner) || !SAFE_SLUG.test(repo)) return null;
    return owner + "/" + repo;
  }

  function isSafeGithubDownloadUrl(url) {
    return typeof url === "string" && url.startsWith("https://github.com/");
  }

  const repo = detectRepo() || DEFAULT_REPO;
  const repoUrl = "https://github.com/" + repo;
  if (githubBtn) githubBtn.href = repoUrl;
  if (navGithub) navGithub.href = repoUrl;
  if (downloadBtn) downloadBtn.href = repoUrl + "/releases/latest";

  fetch("https://api.github.com/repos/" + repo + "/releases/latest", {
    headers: { Accept: "application/vnd.github+json" },
  })
    .then((res) => (res.ok ? res.json() : null))
    .then((data) => {
      if (!data || typeof data.tag_name !== "string") return;
      const asset = Array.isArray(data.assets)
        ? data.assets.find(
            (a) =>
              a &&
              typeof a.name === "string" &&
              a.name.toLowerCase().endsWith(".exe") &&
              isSafeGithubDownloadUrl(a.browser_download_url) &&
              typeof a.size === "number" &&
              Number.isFinite(a.size)
          )
        : null;
      if (versionBadge) {
        versionBadge.textContent = data.tag_name + " · Rust nativo · Windows 10/11";
      }
      if (asset && downloadBtn) {
        downloadBtn.href = asset.browser_download_url;
        const mb = (asset.size / (1024 * 1024)).toFixed(1).replace(".", ",");
        if (releaseMeta) {
          releaseMeta.textContent =
            "Download direto: " + asset.name + " (" + mb + " MB) · 100% local via USB.";
        }
      }
    })
    .catch(() => {});
})();
