const CACHE_NAME = "ywhisp-m0";
const ASSETS = [
  "/",
  "/index.html",
  "/main.js",
  "/audio-worklet.js",
  "/styles.css",
  "/manifest.webmanifest",
  "/icons/icon.svg",
];

const worker = self as unknown as ServiceWorkerGlobalScope;

worker.addEventListener("install", (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME).then((cache) => cache.addAll(ASSETS)),
  );
});

worker.addEventListener("activate", (event) => {
  event.waitUntil(worker.clients.claim());
});

worker.addEventListener("fetch", (event) => {
  if (event.request.method !== "GET") {
    return;
  }

  event.respondWith(
    caches.match(event.request).then((cached) => cached ?? fetch(event.request)),
  );
});
