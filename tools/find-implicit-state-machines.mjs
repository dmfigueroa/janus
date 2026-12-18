import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = fileURLToPath(new URL("../", import.meta.url));
const SEARCH_ROOTS = ["src", "static", "templates", "pwa"];
const SKIP_PREFIXES = ["static/vendor/"];

const RULES = [
  {
    id: "paired-merge-mode-bools",
    pattern: /\bmode_new:\s*bool\b|\bmode_existing:\s*bool\b/,
    message: "Merge destination is still a pair of inverted booleans.",
  },
  {
    id: "string-dialog-mode",
    pattern: /struct WatchlistForm \{[\s\S]*\bmode:\s*&'static str\b/,
    message: "Dialog mode is still a string instead of a named type.",
  },
  {
    id: "watch-now-option-plus-vec",
    pattern: /struct WatchNowView \{[\s\S]*stage:\s*Option</,
    message: "Watch Now view still reconstructs Empty/Stage/Picker from Option plus Vec.",
  },
  {
    id: "lineup-editor-is-edit-bool",
    pattern: /\bis_edit:\s*bool\b/,
    message: "Lineup editor create/edit is still a bool.",
  },
  {
    id: "browse-is-search-bool",
    pattern: /struct BrowseView \{[\s\S]*\bis_search:\s*bool\b/,
    message: "Browse home/search is still a bool instead of BrowseMode.",
  },
  {
    id: "card-surface-string",
    pattern: /struct BrowseCard \{[\s\S]*\bsurface:\s*&'static str\b/,
    message: "Card surface is still a string instead of WatchlistSurface.",
  },
  {
    id: "lineup-editor-surface-string",
    pattern: /struct LineupEditorView \{[\s\S]*\bsurface:\s*(String|&'static str)\b/,
    message: "Lineup editor surface is still a string instead of a named type.",
  },
  {
    id: "reorder-busy-dragging-flags",
    pattern: /this\.busy\s*=|this\.dragging\s*=/,
    message: "Watchlist reorder still stores busy and dragging as parallel flags.",
  },
  {
    id: "lineup-reorder-busy-flag",
    pattern: /#busy\s*=/,
    message: "Lineup reorder still stores busy as a boolean instead of a named phase.",
  },
  {
    id: "merge-selecting-without-phase",
    pattern: /class WatchlistMerge/,
    unless: /MERGE_PHASE/,
    message: "Merge selection toggles data-selecting without a named phase.",
  },
  {
    id: "live-sync-deferred-bool",
    pattern: /\brefreshWhileEditing\b/,
    message: "Live sync still holds deferred refresh in a boolean.",
  },
  {
    id: "live-sync-raw-delivery-string",
    pattern: /refreshDelivery\s*=\s*"(held|live)"/,
    message: "Live sync still assigns a raw delivery string instead of REFRESH_DELIVERY.",
  },
  {
    id: "pwa-reload-bool",
    pattern: /\breloadRequested\b/,
    message: "PWA update still uses reloadRequested instead of a named phase.",
  },
  {
    id: "sheet-swipe-dragging-bool",
    pattern: /dragging:\s*false|state\.dragging\s*=/,
    message: "Search sheet swipe still uses a dragging boolean instead of a named phase.",
  },
];

const REQUIRED = [
  {
    path: "src/features/watchlists/dialog.rs",
    pattern: /enum WatchlistDialogMode/,
    message: "WatchlistDialogMode is missing.",
  },
  {
    path: "src/features/watchlists/merge_web/present.rs",
    pattern: /enum MergeDestinationMode/,
    message: "MergeDestinationMode is missing.",
  },
  {
    path: "src/features/lineups/view.rs",
    pattern: /enum WatchNowView/,
    message: "WatchNowView is missing.",
  },
  {
    path: "src/features/watchlists/browse/mod.rs",
    pattern: /enum BrowseMode/,
    message: "BrowseMode is missing.",
  },
  {
    path: "src/features/watchlists/surface.rs",
    pattern: /enum WatchlistSurface/,
    message: "WatchlistSurface is missing.",
  },
  {
    path: "src/features/lineups/manage_view.rs",
    pattern: /enum LineupEditorSurface/,
    message: "LineupEditorSurface is missing.",
  },
  {
    path: "static/watchlist-merge.js",
    pattern: /const MERGE_PHASE/,
    message: "MERGE_PHASE is missing.",
  },
  {
    path: "static/watchlist-reorder.js",
    pattern: /const REORDER_PHASE/,
    message: "REORDER_PHASE is missing.",
  },
  {
    path: "static/lineups-manage.js",
    pattern: /const LINEUP_REORDER_PHASE/,
    message: "LINEUP_REORDER_PHASE is missing.",
  },
  {
    path: "static/live-sync.js",
    pattern: /const REFRESH_DELIVERY/,
    message: "REFRESH_DELIVERY is missing.",
  },
  { path: "static/pwa.js", pattern: /const UPDATE_PHASE/, message: "UPDATE_PHASE is missing." },
  {
    path: "static/search-sheet-swipe.js",
    pattern: /const SWIPE_PHASE/,
    message: "SWIPE_PHASE is missing.",
  },
];

function shouldScan(relativePath) {
  if (SKIP_PREFIXES.some((prefix) => relativePath.startsWith(prefix))) return false;
  return /\.(rs|js|html)$/.test(relativePath);
}

async function listFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries.map((entry) => {
      const path = join(directory, entry.name);
      return entry.isDirectory() ? listFiles(path) : [path];
    }),
  );
  return nested.flat();
}

export function findImplicitStateMachines(relativePath, source) {
  return RULES.filter((rule) => rule.pattern.test(source) && !rule.unless?.test(source)).map(
    (rule) => ({
      id: rule.id,
      path: relativePath,
      message: rule.message,
    }),
  );
}

export async function scanRepo(root = repoRoot) {
  const files = (
    await Promise.all(SEARCH_ROOTS.map((directory) => listFiles(join(root, directory))))
  ).flat();
  const findings = [];
  const sources = new Map();
  for (const filePath of files) {
    const relativePath = relative(root, filePath).replaceAll("\\", "/");
    if (!shouldScan(relativePath)) continue;
    const source = await readFile(filePath, "utf8");
    sources.set(relativePath, source);
    findings.push(...findImplicitStateMachines(relativePath, source));
  }
  for (const required of REQUIRED) {
    const source = sources.get(required.path);
    if (!source || !required.pattern.test(source)) {
      findings.push({
        id: `missing-${required.path}`,
        path: required.path,
        message: required.message,
      });
    }
  }
  return findings;
}

const isDirectRun = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (isDirectRun) {
  const findings = await scanRepo();
  if (findings.length === 0) {
    console.log("No implicit state-machine leftovers matched the finder.");
    process.exit(0);
  }
  for (const finding of findings) {
    console.log(`${finding.path}: ${finding.id}: ${finding.message}`);
  }
  process.exit(1);
}
