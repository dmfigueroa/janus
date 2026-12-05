// Build-derived service worker. Versions static assets and never caches pages.
const VERSION = "__PWA_VERSION__";
const PRECACHE_URLS = __PRECACHE_URLS__;
const CACHE_NAME = `janus-v2-${VERSION}`;
const CACHE_PREFIX = "janus-v2-";
const STATIC_PREFIX = "/v2/static/";

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE_NAME).then((cache) => cache.addAll(PRECACHE_URLS)));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) =>
        Promise.all(
          names
            .filter((name) => name.startsWith(CACHE_PREFIX) && name !== CACHE_NAME)
            .map((name) => caches.delete(name)),
        ),
      ),
  );
});

self.addEventListener("message", (event) => {
  if (event.data === "SKIP_WAITING") self.skipWaiting();
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (!url.pathname.startsWith(STATIC_PREFIX)) return;
  event.respondWith(caches.match(request).then((cached) => cached || fetch(request)));
});
