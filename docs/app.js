(function () {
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

  function updateMockClock() {
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, "0");
    const mm = String(now.getMinutes()).padStart(2, "0");
    const ss = String(now.getSeconds()).padStart(2, "0");
    if (mockTime) mockTime.textContent = `${hh}:${mm}`;
    if (mockSec) mockSec.textContent = `:${ss}`;
    if (mockDate) {
      mockDate.textContent = now.toLocaleDateString("pt-BR", {
        weekday: "long",
        day: "numeric",
        month: "short",
      });
    }
  }
  updateMockClock();
  setInterval(updateMockClock, 1000);

  // Detecta owner/repo quando hospedado no GitHub Pages (https://<owner>.github.io/<repo>/)
  function detectRepo() {
    const host = location.hostname || "";
    if (!host.endsWith(".github.io")) return null;
    const owner = host.slice(0, -".github.io".length);
    const parts = (location.pathname || "").split("/").filter(Boolean);
    const repo = parts[0] || "";
    if (!owner || !repo) return null;
    return `${owner}/${repo}`;
  }

  const DEFAULT_REPO = "fispo/notify.me";
  const repo = detectRepo() || DEFAULT_REPO;
  if (repo) {
    const repoUrl = `https://github.com/${repo}`;
    if (githubBtn) githubBtn.href = repoUrl;
    if (navGithub) navGithub.href = repoUrl;
    if (downloadBtn) downloadBtn.href = `${repoUrl}/releases/latest`;

    fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    })
      .then((res) => (res.ok ? res.json() : null))
      .then((data) => {
        if (!data || !data.tag_name) return;
        const asset = Array.isArray(data.assets)
          ? data.assets.find((a) => a && typeof a.name === "string" && a.name.toLowerCase().endsWith(".exe"))
          : null;
        if (versionBadge) {
          versionBadge.textContent = `${data.tag_name} · Rust nativo · Windows 10/11`;
        }
        if (asset && downloadBtn) {
          downloadBtn.href = asset.browser_download_url;
          const mb = (asset.size / (1024 * 1024)).toFixed(1).replace(".", ",");
          if (releaseMeta) {
            releaseMeta.textContent = `Download direto: ${asset.name} (${mb} MB) · 100% local via USB.`;
          }
        }
      })
      .catch(() => {});
  }
})();
