class WatchlistBrowser extends HTMLElement {
  pendingRequests = new Set();
  controller = null;

  connectedCallback() {
    this.controller?.abort();
    this.controller = new AbortController();
    const { signal } = this.controller;
    this.addEventListener("htmx:beforeRequest", this.onBeforeRequest, { signal });
    this.addEventListener("htmx:afterRequest", this.onAfterRequest, { signal });
    this.addEventListener("htmx:abort", this.onAbort, { signal });
    this.addEventListener("htmx:sendAbort", this.onAbort, { signal });
    this.addEventListener("htmx:afterSwap", this.onAfterSwap, { signal });
    this.addEventListener("htmx:responseError", this.onRequestFailure, { signal });
    this.addEventListener("htmx:sendError", this.onRequestFailure, { signal });
  }

  disconnectedCallback() {
    this.controller?.abort();
    this.controller = null;
    this.pendingRequests.clear();
  }

  onBeforeRequest = (event) => {
    if (!this.owns(event)) return;
    if (event.detail?.xhr) this.pendingRequests.add(event.detail.xhr);
    this.browse?.setAttribute("aria-busy", "true");
    this.setStatus("");
  };

  onAfterRequest = (event) => {
    if (!this.owns(event)) return;
    this.finishRequest(event.detail?.xhr);
    if (event.detail?.successful) this.setStatus("");
  };

  onAbort = (event) => {
    if (!this.owns(event)) return;
    this.finishRequest(event.detail?.xhr);
  };

  onAfterSwap = (event) => {
    if (!this.owns(event)) return;
    if (event.detail?.requestConfig?.elt?.matches?.("[data-page-link]")) {
      this.browse?.querySelector(".browse-heading h2")?.focus();
    }
  };

  onRequestFailure = (event) => {
    if (!this.owns(event)) return;
    event.preventDefault();
    this.setStatus("Unable to load watchlists. Please try again.");
  };

  get browse() {
    return this.querySelector("#watchlist-browse");
  }

  finishRequest(xhr) {
    if (xhr) this.pendingRequests.delete(xhr);
    this.browse?.setAttribute("aria-busy", String(this.pendingRequests.size > 0));
  }

  owns(event) {
    const { xhr } = event.detail ?? {};
    if (xhr && this.pendingRequests.has(xhr)) return true;
    const requestElement = event.detail?.requestConfig?.elt ?? event.detail?.elt ?? event.target;
    return (
      requestElement instanceof Element &&
      this.contains(requestElement) &&
      !requestElement.closest(".watchlist-card")
    );
  }

  setStatus(message) {
    const status = this.querySelector("#browse-status");
    if (status) status.textContent = message;
  }
}

if (!customElements.get("watchlist-browser")) {
  customElements.define("watchlist-browser", WatchlistBrowser);
}
