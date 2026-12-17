const postUrl = "/watchlists/41/items/101/watched?unwatched=false";

function requestAttributes(itemId, unwatched = false) {
  const url = `/watchlists/41/items/${itemId}/watched?unwatched=${unwatched}`;
  return `hx-post="${url}" hx-target=".timeline" hx-swap="none" hx-sync="closest .timeline:queue" hx-indicator="closest .timeline" hx-disabled-elt=".timeline .item-status, .timeline .item-quiet-watch, .queue-watch"`;
}

function statusButton(itemId, title, watched, unwatched = false) {
  const next = watched ? "false" : "true";
  const label = watched ? `Mark ${title} unwatched` : `Mark ${title} watched`;
  const classes = watched ? "item-status is-watched" : "item-status";
  return `<button type="button" class="${classes}" aria-pressed="${watched}" aria-label="${label}" ${requestAttributes(itemId, unwatched)} hx-vals='{"isWatched":${next},"updateWatchlistRecency":true}'>Watch</button>`;
}

function quietButton(itemId, unwatched = false) {
  return `<button type="button" class="item-action-button item-quiet-watch" ${requestAttributes(itemId, unwatched)} hx-vals='{"isWatched":true,"updateWatchlistRecency":false}'>Mark watched without updating list</button>`;
}

function article(itemId, title, watched, { oob = "", unwatched = false } = {}) {
  const classes = watched ? ' class="is-watched"' : "";
  const swapOob = oob ? ` hx-swap-oob="${oob}"` : "";
  const quiet = watched ? "" : quietButton(itemId, unwatched);
  return `<article data-item-id="${itemId}" id="timeline-item-${itemId}"${classes}${swapOob}><h3>${title}</h3>${quiet}${statusButton(itemId, title, watched, unwatched)}</article>`;
}

function watchedRun(ids, { oob = "", open = false, body = "" } = {}) {
  const first = ids[0];
  const swapOob = oob ? ` hx-swap-oob="${oob}"` : "";
  const openAttr = open ? " open" : "";
  const inner =
    body || `<p id="watched-run-loading-${first}" class="watched-run-loading">Loading…</p>`;
  return `<details class="watched-run" id="watched-run-${first}" data-watched-run-ids="${ids.join(",")}"${swapOob}${openAttr}><summary>${ids.length} watched</summary>${inner}</details>`;
}

function progress(label, oob = false) {
  const swapOob = oob ? ' hx-swap-oob="outerHTML"' : "";
  return `<div id="watchlist-progress" class="watchlist-progress"${swapOob}>${label}</div>`;
}

function pageWithTimeline(timelineInner, progressLabel = "0/1 Watched") {
  const recovery =
    '<span id="reorder-recovery" hidden hx-get="" hx-trigger="reconcile" hx-target=".timeline" hx-select=".timeline > *" hx-swap="innerHTML" hx-sync=".timeline:queue"></span>';
  const banner = '<p id="request-error" role="alert" hidden></p>';
  return `<main>${progress(progressLabel)}${recovery}<div class="timeline" hx-sync="this:queue">${timelineInner}</div>${banner}</main>`;
}

function page(watched) {
  const label = watched ? "1/2 Watched" : "0/2 Watched";
  const rows = `${article(101, "Opening", watched)}${article(102, "Sibling", false)}`;
  return pageWithTimeline(rows, label);
}

function fragment(watched) {
  const label = watched ? "1/2 Watched" : "0/2 Watched";
  return `${article(101, "Opening", watched, { oob: "outerHTML" })}${progress(label, true)}`;
}

const collapseAndMergeSteps = [
  `${watchedRun([101], { oob: "outerHTML:#timeline-item-101" })}${progress("1/4 Watched", true)}`,
  `<div id="timeline-item-102" hx-swap-oob="delete"></div>${watchedRun([101, 102], { oob: "outerHTML" })}${progress("2/4 Watched", true)}`,
  `${watchedRun([104], { oob: "outerHTML:#timeline-item-104" })}${progress("3/4 Watched", true)}`,
  `<div id="timeline-item-103" hx-swap-oob="delete"></div><div id="watched-run-104" hx-swap-oob="delete"></div>${watchedRun([101, 102, 103, 104], { oob: "outerHTML" })}${progress("4/4 Watched", true)}`,
];

const splitAndNextCases = [
  {
    initial: `${article(201, "First", false, { unwatched: true })}${watchedRun([202, 203])}`,
    clickSelector: "#timeline-item-201 .item-status",
    patch: `<div id="watched-run-202" hx-swap-oob="delete"></div>${watchedRun([201, 202, 203], { oob: "outerHTML:#timeline-item-201" })}`,
    expectedIds: ["watched-run-201"],
    expectedRunIds: { "watched-run-201": "201,202,203" },
  },
  {
    initial: watchedRun([301, 302, 303], {
      open: true,
      body: article(302, "Middle", true, { unwatched: true }),
    }),
    clickSelector: "#timeline-item-302 .item-status",
    patch: `${watchedRun([301], { oob: "outerHTML" })}<div hx-swap-oob="afterend:#watched-run-301">${article(302, "Middle", false, { unwatched: true })}${watchedRun([303])}</div>`,
    expectedIds: ["watched-run-301", "timeline-item-302", "watched-run-303"],
    expectedRunIds: { "watched-run-301": "301", "watched-run-303": "303" },
  },
  {
    initial: watchedRun([401, 402], {
      open: true,
      body: article(402, "End", true, { unwatched: true }),
    }),
    clickSelector: "#timeline-item-402 .item-status",
    patch: `${watchedRun([401], { oob: "outerHTML" })}<div hx-swap-oob="afterend:#watched-run-401">${article(402, "End", false, { unwatched: true })}</div>`,
    expectedIds: ["watched-run-401", "timeline-item-402"],
    expectedRunIds: { "watched-run-401": "401" },
  },
  {
    initial: watchedRun([501, 502], {
      open: true,
      body: article(501, "Start", true, { unwatched: true }),
    }),
    clickSelector: "#timeline-item-501 .item-status",
    patch: `${article(501, "Start", false, { oob: "outerHTML:#watched-run-501", unwatched: true })}<div hx-swap-oob="afterend:#timeline-item-501">${watchedRun([502])}</div>`,
    expectedIds: ["timeline-item-501", "watched-run-502"],
    expectedRunIds: { "watched-run-502": "502" },
  },
  {
    initial: watchedRun([601], {
      open: true,
      body: article(601, "Sole", true, { unwatched: true }),
    }),
    clickSelector: "#timeline-item-601 .item-status",
    patch: article(601, "Sole", false, { oob: "outerHTML:#watched-run-601", unwatched: true }),
    expectedIds: ["timeline-item-601"],
    expectedRunIds: {},
  },
];

module.exports = {
  article,
  collapseAndMergeSteps,
  fragment,
  page,
  pageWithTimeline,
  postUrl,
  progress,
  splitAndNextCases,
};
