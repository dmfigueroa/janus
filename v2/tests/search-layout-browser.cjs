const { describe, test } = require("node:test");
const assert = require("node:assert/strict");
const { launchPinnedBrowser } = require("../../tools/playwright-browser.cjs");
const { pageMarkup } = require("./search-layout-markup.cjs");

function measure(page) {
  return page.evaluate(() => {
    const rect = (element) => {
      const box = element.getBoundingClientRect();
      return {
        x: box.x,
        y: box.y,
        top: box.top,
        bottom: box.bottom,
        left: box.left,
        right: box.right,
        width: box.width,
        height: box.height,
      };
    };
    const cards = Array.from(document.querySelectorAll(".search-hit .search-poster")).map(rect);
    const titles = Array.from(document.querySelectorAll(".search-title")).map(rect);
    const years = Array.from(document.querySelectorAll(".search-year")).map(rect);
    const heading = document.querySelector(".search-heading h1");
    const tabs = document.querySelector(".search-tabs");
    const dialog = document.querySelector("#search-dialog");
    const hero = document.querySelector("#search-dialog .search-backdrop");
    const notice = document.querySelector(".search-notice");
    const title = document.querySelector("#search-dialog h2");
    const meta = document.querySelector(".search-meta");
    const metaYear = document.querySelector(".search-meta-item span");
    const badge = document.querySelector(".search-meta-badge");
    const closeIcon = document.querySelector(".dialog-close svg");
    return {
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
      horizontalOverflow: document.documentElement.scrollWidth - window.innerWidth,
      headingFontSize: Number.parseFloat(getComputedStyle(heading).fontSize),
      headingLineHeight: Number.parseFloat(getComputedStyle(heading).lineHeight),
      notice: rect(notice),
      firstCard: cards[0],
      cards,
      tabsBottom: rect(tabs).bottom,
      titles,
      years,
      dialog: rect(dialog),
      hero: rect(hero),
      sheetTitle: rect(title),
      meta: rect(meta),
      metaYear: rect(metaYear),
      badge: rect(badge),
      closeIcon: rect(closeIcon),
    };
  });
}

function openDialog(page) {
  return page.evaluate(() => document.getElementById("search-dialog").showModal());
}

function distinctColumns(cards) {
  return [...new Set(cards.map((card) => Math.round(card.x)))];
}

function assertDetailInsets(geometry, metaOffset) {
  const label = (value) => JSON.stringify(value);
  assert.ok(
    Math.abs(geometry.titles[0].x - (geometry.firstCard.x + 4)) < 0.5,
    label(geometry.titles[0]),
  );
  assert.ok(
    Math.abs(geometry.metaYear.x - (geometry.dialog.x + metaOffset)) < 0.5,
    label(geometry.metaYear),
  );
  assert.ok(Math.abs(geometry.badge.height - 26) < 0.5, label(geometry.badge));
  assert.ok(
    Math.abs(geometry.closeIcon.top - geometry.dialog.top - 12) < 0.5,
    label(geometry.closeIcon),
  );
  assert.ok(
    Math.abs(geometry.dialog.right - geometry.closeIcon.right - 8) < 0.5,
    label(geometry.closeIcon),
  );
}

const browserNames = (process.env.PLAYWRIGHT_BROWSERS ?? "chromium")
  .split(",")
  .map((name) => name.trim())
  .filter(Boolean);

for (const browserName of browserNames) {
  describe(`${browserName}: search layout`, () => {
    test("desktop matches the v1 container, banner, five-column grid, and side sheet", async () => {
      const browser = await launchPinnedBrowser(browserName);
      try {
        const page = await browser.newPage({
          viewport: { width: 1280, height: 800 },
          reducedMotion: "reduce",
        });
        try {
          await page.setContent(pageMarkup(), { waitUntil: "load" });
          await openDialog(page);
          const geometry = await measure(page);
          assert.equal(geometry.horizontalOverflow, 0);
          assert.deepEqual([geometry.headingFontSize, geometry.headingLineHeight], [48, 30]);
          assert.ok(Math.abs(geometry.notice.width - 576) < 0.5, JSON.stringify(geometry.notice));
          assert.deepEqual(
            distinctColumns(geometry.cards).length,
            5,
            JSON.stringify(distinctColumns(geometry.cards)),
          );
          assert.ok(Math.abs(geometry.firstCard.x - 32) < 1, JSON.stringify(geometry.firstCard));
          const columnStep = geometry.cards[1].x - geometry.cards[0].x;
          assert.ok(
            Math.abs(columnStep - (geometry.cards[0].width + 16)) < 1,
            `column step ${columnStep}`,
          );
          assert.ok(
            Math.abs(geometry.cards[0].y - geometry.tabsBottom - 32) < 1,
            `grid offset ${geometry.cards[0].y - geometry.tabsBottom}`,
          );
          assert.ok(Math.abs(geometry.dialog.x - 608) < 0.5, JSON.stringify(geometry.dialog));
          assert.ok(Math.abs(geometry.dialog.width - 672) < 0.5, JSON.stringify(geometry.dialog));
          assert.ok(Math.abs(geometry.hero.height - 378) < 1, JSON.stringify(geometry.hero));
          assert.ok(
            Math.abs(geometry.sheetTitle.y - geometry.hero.bottom - 32) < 1,
            JSON.stringify(geometry.sheetTitle),
          );
          assertDetailInsets(geometry, 50);
        } finally {
          await page.close();
        }
      } finally {
        await browser.close();
      }
    });
    test("mobile keeps the two-column grid and a full-screen sheet", async () => {
      const browser = await launchPinnedBrowser(browserName);
      try {
        const page = await browser.newPage({
          viewport: { width: 390, height: 844 },
          reducedMotion: "reduce",
        });
        try {
          await page.setContent(pageMarkup(), { waitUntil: "load" });
          await openDialog(page);
          const geometry = await measure(page);
          assert.equal(geometry.horizontalOverflow, 0);
          assert.equal(geometry.headingFontSize, 30);
          assert.ok(Math.abs(geometry.notice.width - 358) < 0.5, JSON.stringify(geometry.notice));
          assert.equal(
            distinctColumns(geometry.cards).length,
            2,
            JSON.stringify(distinctColumns(geometry.cards)),
          );
          assert.ok(Math.abs(geometry.dialog.width - 390) < 0.5, JSON.stringify(geometry.dialog));
          assert.ok(Math.abs(geometry.dialog.height - 844) < 0.5, JSON.stringify(geometry.dialog));
          assert.ok(
            Math.abs(geometry.sheetTitle.x - 24) < 0.5,
            JSON.stringify(geometry.sheetTitle),
          );
          assertDetailInsets(geometry, 42);
        } finally {
          await page.close();
        }
      } finally {
        await browser.close();
      }
    });
    test("card titles truncate to one line and sit 2px above their year", async () => {
      const browser = await launchPinnedBrowser(browserName);
      try {
        const page = await browser.newPage({
          viewport: { width: 1280, height: 800 },
          reducedMotion: "reduce",
        });
        try {
          await page.setContent(pageMarkup(), { waitUntil: "load" });
          const geometry = await measure(page);
          const longTitle = geometry.titles[3];
          assert.ok(longTitle.height < 24, `long title wrapped to ${longTitle.height}px`);
          const gap = geometry.years[0].top - geometry.titles[0].bottom;
          assert.ok(Math.abs(gap - 2) < 0.5, `title-to-year gap ${gap}`);
        } finally {
          await page.close();
        }
      } finally {
        await browser.close();
      }
    });
  });
}
