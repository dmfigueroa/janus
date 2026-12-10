const postUrl = "/watchlists/41/items/101/watched?unwatched=false";
const requestAttributes = `hx-post="${postUrl}" hx-target=".timeline" hx-select=".timeline > *" hx-swap="innerHTML" hx-sync="closest .timeline:queue" hx-indicator="closest .timeline" hx-disabled-elt=".timeline .item-status, .timeline .item-quiet-watch, .queue-watch"`;

const states = {
  true: {
    next: "false",
    label: "Mark Opening unwatched",
    classes: "item-status is-watched",
    progress: "1/1 Watched",
    article: ' class="is-watched"',
  },
  false: {
    next: "true",
    label: "Mark Opening watched",
    classes: "item-status",
    progress: "0/1 Watched",
    article: "",
  },
};

function statusButton(watched) {
  const state = states[watched];
  return `<button type="button" class="${state.classes}" aria-pressed="${watched}" aria-label="${state.label}" ${requestAttributes} hx-vals='{"isWatched":${state.next},"updateWatchlistRecency":true}'>Watch</button>`;
}

function quietButton() {
  return `<button type="button" class="item-action-button item-quiet-watch" ${requestAttributes} hx-vals='{"isWatched":true,"updateWatchlistRecency":false}'>Mark watched without updating list</button>`;
}

function timeline(watched) {
  const state = states[watched];
  const quiet = watched ? "" : quietButton();
  return `<div class="timeline" hx-sync="this:queue"><article data-item-id="101"${state.article}><h3>Opening</h3>${quiet}${statusButton(watched)}</article></div>`;
}

function progress(label) {
  return `<div id="watchlist-progress" class="watchlist-progress">${label}</div>`;
}

function page(watched) {
  const recovery =
    '<span id="reorder-recovery" hidden hx-get="" hx-trigger="reconcile" hx-target=".timeline" hx-select=".timeline > *" hx-swap="innerHTML" hx-sync=".timeline:queue"></span>';
  const banner = '<p id="request-error" role="alert" hidden></p>';
  return `<main>${progress(states[watched].progress)}${recovery}${timeline(watched)}${banner}</main>`;
}

function fragment(watched) {
  const label = states[watched].progress;
  return `${timeline(watched)}<div id="watchlist-progress" class="watchlist-progress" hx-swap-oob="outerHTML">${label}</div>`;
}

module.exports = { fragment, page, postUrl };
