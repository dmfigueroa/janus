const SEGMENTS = [
  { id: "demo", label: "Demo data" },
  { id: "worst", label: "Worst case" },
  { id: "empty", label: "Empty" },
  { id: "one", label: "One" },
  { id: "huge", label: "1,000+ rows" },
];

export function renderToggleSnippet(activeDataset) {
  const buttons = SEGMENTS.map(({ id, label }) => {
    const active = id === activeDataset;
    return `<button type="button" data-break-ui-dataset="${id}" aria-pressed="${active ? "true" : "false"}" style="border:0;margin:0;padding:4px 10px;border-radius:999px;font:500 12px/1.2 -apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;cursor:pointer;white-space:nowrap;background:${active ? "#ffffff" : "transparent"};color:${active ? "#111827" : "#4b5563"};box-shadow:${active ? "0 1px 2px rgba(0,0,0,0.14)" : "none"}">${label}</button>`;
  }).join("");

  return `
<div id="break-ui-toggle" role="group" aria-label="Dataset fixture switch" style="position:fixed;left:50%;bottom:4.75rem;transform:translateX(-50%);z-index:2147483647;display:inline-flex;align-items:center;gap:2px;padding:3px;border-radius:999px;background:#e5e7eb;border:1px solid #d1d5db;box-shadow:0 4px 16px rgba(0,0,0,0.18);max-width:calc(100vw - 16px);overflow-x:auto;direction:ltr;">
  ${buttons}
</div>
<script>
(() => {
  const bar = document.getElementById("break-ui-toggle");
  if (!bar) return;
  bar.addEventListener("click", (event) => {
    const button = event.target.closest("[data-break-ui-dataset]");
    if (!button) return;
    const next = button.getAttribute("data-break-ui-dataset");
    const url = new URL(window.location.href);
    url.searchParams.set("data", next);
    if (next === "empty" && (/^\\/watchlists\\/\\d+/.test(url.pathname) || /^\\/rotations\\/custom\\/\\d+/.test(url.pathname))) {
      url.pathname = url.pathname.startsWith("/rotations") ? "/rotations" : "/watchlists";
    }
    window.location.assign(url.toString());
  });
})();
</script>`;
}
