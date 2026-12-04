const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");
const styles = [
  fs.readFileSync(path.join(root, "static/vendor/open-props.min.css"), "utf8"),
  fs.readFileSync(path.join(root, "static/app.css"), "utf8"),
].join("\n");

const backdrop =
  "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='9'/%3E";
const titles = [
  "Dune",
  "Dune: Part Three",
  "Dune: Part Two",
  "A title long enough that it must truncate on a single line",
  "Anatomy of a Fall",
  "Arrival",
];

function cardMarkup(title, index) {
  return `<form class="search-hit"><button type="button">
    <span class="search-poster"><span class="search-poster-empty">No poster</span></span>
    <span class="search-details">
      <span class="search-title">${title}</span>
      <span class="search-year">${2020 + index}</span>
    </span>
  </button></form>`;
}

function pageMarkup() {
  return `<!doctype html>
    <html lang="en">
      <head><meta charset="utf-8" /><style>${styles}</style></head>
      <body>
        <main id="search-screen" class="search-page">
          <header class="search-heading">
            <h1><span class="search-accent">Discover</span> <span class="search-muted">Everything</span></h1>
            <p class="search-lede">Find movies, shows, games, books, and comics.</p>
            <p class="search-notice">Anime and manga categories are deprecated while we revisit provider data quality.</p>
          </header>
          <form class="search-form">
            <div class="search-field"><input type="search" value="Dune" aria-label="Search media" /></div>
            <button type="button">Search</button>
          </form>
          <div class="search-tabs" role="tablist">
            <a role="tab" aria-selected="true" href="#">Movies</a>
            <a role="tab" href="#">TV</a>
            <a role="tab" href="#">Games</a>
          </div>
          <section id="search-results" class="search-results">
            <div id="search-grid" class="search-grid">${titles.map(cardMarkup).join("")}</div>
          </section>
        </main>
        <dialog id="search-dialog" class="dialog" closedby="any" aria-labelledby="search-dialog-title">
          <div class="search-detail">
            <img class="search-backdrop" alt="" src="${backdrop}" />
            <h2 id="search-dialog-title">Dune: Part Three</h2>
            <p class="search-meta"><span>2026</span> <span>movie</span> <span>N/A</span></p>
            <p>Nearly two decades after he seized control of the Imperium, Paul Atreides is now a ruthless Emperor.</p>
          </div>
        </dialog>
      </body>
    </html>`;
}

module.exports = { pageMarkup };
