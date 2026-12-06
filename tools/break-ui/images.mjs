export const IMAGE_ROUTES = {
  "/__break_ui/img/poster-ok.svg": {
    status: 200,
    contentType: "image/svg+xml",
    body: `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
      <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="#312e81"/><stop offset="100%" stop-color="#ec4899"/></linearGradient></defs>
      <rect width="400" height="600" fill="url(#g)"/>
      <circle cx="200" cy="240" r="88" fill="rgba(255,255,255,0.18)"/>
      <rect x="60" y="420" width="280" height="24" rx="12" fill="rgba(255,255,255,0.85)"/>
      <rect x="110" y="464" width="180" height="14" rx="7" fill="rgba(255,255,255,0.55)"/>
    </svg>`,
  },
  "/__break_ui/img/episode-ok.svg": {
    status: 200,
    contentType: "image/svg+xml",
    body: `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360">
      <rect width="640" height="360" fill="#1e293b"/>
      <polygon points="270,120 270,240 390,180" fill="#f472b6"/>
    </svg>`,
  },
  "/__break_ui/img/panorama.svg": {
    status: 200,
    contentType: "image/svg+xml",
    body: `<svg xmlns="http://www.w3.org/2000/svg" width="4000" height="200" viewBox="0 0 4000 200">
      <rect width="4000" height="200" fill="#0f766e"/>
      <rect x="0" y="0" width="1000" height="200" fill="#14b8a6"/>
      <rect x="3000" y="0" width="1000" height="200" fill="#f59e0b"/>
      <text x="2000" y="120" text-anchor="middle" font-family="sans-serif" font-size="72" fill="#ffffff">4000x200 PANORAMA</text>
    </svg>`,
  },
  "/__break_ui/img/tall.svg": {
    status: 200,
    contentType: "image/svg+xml",
    body: `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="4000" viewBox="0 0 200 4000">
      <rect width="200" height="4000" fill="#7c2d12"/>
      <rect x="0" y="0" width="200" height="800" fill="#ea580c"/>
      <rect x="0" y="3200" width="200" height="800" fill="#fde047"/>
      <text x="100" y="2000" text-anchor="middle" font-family="sans-serif" font-size="28" fill="#ffffff">200x4000</text>
    </svg>`,
  },
  "/__break_ui/img/dark-logo.svg": {
    status: 200,
    contentType: "image/svg+xml",
    body: `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
      <rect x="80" y="210" width="240" height="180" rx="24" fill="#141218"/>
      <text x="200" y="315" text-anchor="middle" font-family="sans-serif" font-size="42" font-weight="700" fill="#1f1b24">DARK LOGO</text>
    </svg>`,
  },
  "/__break_ui/img/404.jpg": {
    status: 404,
    contentType: "text/plain; charset=utf-8",
    body: "Not found",
  },
};
