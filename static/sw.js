/* Companion - service worker: casca em cache, codigo e dados atualizados pela rede */
const CACHE = "companion-shell-v10";
const SHELL = [
  "/",
  "/static/style.css?v=9",
  "/static/app.js?v=9",
  "/manifest.webmanifest",
  "/static/icons/icon-192.png",
  "/static/icons/icon-512.png",
  "/static/icons/icon-maskable-512.png",
];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE)
      .then((cache) => cache.addAll(SHELL))
      .then(() => self.skipWaiting())
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (event) => {
  const req = event.request;
  if (req.method !== "GET") return;

  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  if (url.pathname.startsWith("/api/")) return; // dados sempre da rede

  // Navegacao e JS/CSS: rede primeiro, cache como reserva offline
  const isNetworkFirst =
    req.mode === "navigate" ||
    url.pathname === "/static/app.js" ||
    url.pathname === "/static/style.css";

  if (isNetworkFirst) {
    const cacheKey = req.mode === "navigate" ? "/" : req;
    event.respondWith(
      fetch(req)
        .then((res) => {
          if (res.ok) {
            const copy = res.clone();
            caches.open(CACHE).then((cache) => cache.put(cacheKey, copy)).catch(() => {});
          }
          return res;
        })
        .catch(() => caches.match(cacheKey))
    );
    return;
  }

  // Icones e manifesto: cache primeiro, atualizando em segundo plano
  event.respondWith(
    caches.match(req).then((hit) => {
      const network = fetch(req)
        .then((res) => {
          if (res.ok) {
            const copy = res.clone();
            caches.open(CACHE).then((cache) => cache.put(req, copy)).catch(() => {});
          }
          return res;
        })
        .catch(() => hit);
      return hit || network;
    })
  );
});
