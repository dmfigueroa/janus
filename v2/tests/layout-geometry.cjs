// Geometry for the v1 and v2 watchlist homes. Page scripts return raw rects.
// Rounding happens here, because page.evaluate cannot require this module.
const { geometryOf } = require("./geometry-readers.cjs");

function v1Layout(page) {
  return page
    .evaluate(() => {
      function rawRect(element) {
        const box = element.getBoundingClientRect();
        return {
          left: box.left,
          right: box.right,
          top: box.top,
          bottom: box.bottom,
          width: box.width,
          height: box.height,
        };
      }
      function footerItems() {
        const nav = document.querySelector('nav[aria-label="Primary navigation"]');
        if (!nav) return [];
        return [...nav.querySelectorAll("a")].map((item) => ({
          label: item.textContent.trim().replace(/\s+/g, " "),
          rect: rawRect(item),
        }));
      }
      function gridColumns() {
        const card = document.querySelector('[role="group"]');
        for (let node = card; node; node = node.parentElement) {
          if (getComputedStyle(node).display.includes("grid")) {
            return getComputedStyle(node).gridTemplateColumns.split(/\s+/).length;
          }
        }
        return 0;
      }
      function heading() {
        const node = [...document.querySelectorAll("h2")].find(
          (candidate) => candidate.textContent.trim() === "Watchlists",
        );
        if (!node) return null;
        return {
          text: node.textContent.trim(),
          visible: !!(node.offsetWidth || node.offsetHeight),
        };
      }
      const cards = [...document.querySelectorAll('[role="group"]')].map(rawRect);
      return {
        footerItems: footerItems(),
        columns: gridColumns(),
        cards,
        heading: heading(),
      };
    })
    .then((snapshot) => {
      const cards = snapshot.cards.map(geometryOf).filter((card) => card.width > 0);
      return {
        footer: {
          items: snapshot.footerItems.map((item) => ({
            label: item.label,
            ...geometryOf(item.rect),
          })),
        },
        grid: {
          columns: snapshot.columns,
          cardWidths: [...new Set(cards.map((card) => card.width))],
        },
        heading: snapshot.heading,
      };
    });
}

function v2Layout(page) {
  return page
    .evaluate(() => {
      function rawRect(element) {
        const box = element.getBoundingClientRect();
        return {
          left: box.left,
          right: box.right,
          top: box.top,
          bottom: box.bottom,
          width: box.width,
          height: box.height,
        };
      }
      function visibleGrid() {
        return [...document.querySelectorAll(".watchlist-grid")].find(
          (candidate) => candidate.getClientRects().length > 0,
        );
      }
      function footerItems() {
        const nav = document.querySelector(".bottom-nav");
        if (!nav) return [];
        return [...nav.querySelectorAll("a.nav-item")].map((item) => ({
          label: item.textContent.trim().replace(/\s+/g, " "),
          rect: rawRect(item),
        }));
      }
      function heading() {
        const node = document.querySelector(".browse-heading h2");
        if (!node) return null;
        return {
          text: node.textContent.trim(),
          visible: !!(node.offsetWidth || node.offsetHeight),
        };
      }
      const grid = visibleGrid();
      return {
        footerItems: footerItems(),
        columns: grid ? getComputedStyle(grid).gridTemplateColumns.split(/\s+/).length : 0,
        cards: grid ? [...grid.querySelectorAll(".watchlist-card")].map(rawRect) : [],
        heading: heading(),
      };
    })
    .then((snapshot) => {
      const cards = snapshot.cards.map(geometryOf).filter((card) => card.width > 0);
      return {
        footer: {
          items: snapshot.footerItems.map((item) => ({
            label: item.label,
            ...geometryOf(item.rect),
          })),
        },
        grid: {
          columns: snapshot.columns,
          cardCount: cards.length,
          cardWidths: [...new Set(cards.map((card) => card.width))],
        },
        heading: snapshot.heading,
      };
    });
}

module.exports = { v1Layout, v2Layout };
