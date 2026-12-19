const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const { launchPinnedBrowser } = require("../tools/playwright-browser.cjs");
const { startServer, stopServer } = require("./layout-server.cjs");

function parseColor(value) {
  const rgb = value.match(/rgba?\((\d+(?:\.\d+)?),\s*(\d+(?:\.\d+)?),\s*(\d+(?:\.\d+)?)/);
  if (rgb) return [Number(rgb[1]) / 255, Number(rgb[2]) / 255, Number(rgb[3]) / 255];
  const srgb = value.match(/color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)/);
  if (srgb) return [Number(srgb[1]), Number(srgb[2]), Number(srgb[3])];
  throw new Error(`Unsupported computed color: ${value}`);
}

function relativeLuminance(channel) {
  return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
}

function contrastRatio(foreground, background) {
  const [fgR, fgG, fgB] = parseColor(foreground).map(relativeLuminance);
  const [bgR, bgG, bgB] = parseColor(background).map(relativeLuminance);
  const fgLuminance = 0.2126 * fgR + 0.7152 * fgG + 0.0722 * fgB;
  const bgLuminance = 0.2126 * bgR + 0.7152 * bgG + 0.0722 * bgB;
  return (Math.max(fgLuminance, bgLuminance) + 0.05) / (Math.min(fgLuminance, bgLuminance) + 0.05);
}

function middleY({ y, height }) {
  return y + height / 2;
}

function assertNear(actual, expected, tolerance, label) {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${label}: ${actual} vs ${expected}`);
}

function finishAnimations(locator) {
  return locator.evaluate((element) =>
    Promise.all(element.getAnimations({ subtree: true }).map((animation) => animation.finished)),
  );
}

async function readRowCenters(row) {
  const [summary, handle, menu, status, chevron] = await Promise.all([
    row.locator("summary.index-pick").boundingBox(),
    row.locator(".reorder-handle").boundingBox(),
    row.locator(".item-actions-trigger").boundingBox(),
    row.locator(".item-status").boundingBox(),
    row.locator(".index-chevron").boundingBox(),
  ]);
  return {
    summaryHeight: summary.height,
    summaryMid: middleY(summary),
    handleMid: middleY(handle),
    menuMid: middleY(menu),
    statusMid: middleY(status),
    chevronMid: middleY(chevron),
  };
}

async function assertStatusContrast(row, label) {
  const { borderColor, effectiveBackground } = await row.evaluate((element) => {
    const status = element.querySelector(".item-status");
    const rowBackground = getComputedStyle(element).backgroundColor;
    const isTransparent = rowBackground === "rgba(0, 0, 0, 0)" || rowBackground === "transparent";
    return {
      borderColor: getComputedStyle(status).borderColor,
      effectiveBackground: isTransparent
        ? getComputedStyle(document.body).backgroundColor
        : rowBackground,
    };
  });
  const ratio = contrastRatio(borderColor, effectiveBackground);
  assert.ok(
    ratio >= 3,
    `${label} watched button contrast ${ratio.toFixed(2)}:1 (${borderColor} on ${effectiveBackground}) must be >= 3:1`,
  );
}

async function assertTallRowAlignment(row) {
  const before = await readRowCenters(row);
  assert.ok(
    before.summaryHeight > 80,
    `Expected tall multi-line summary, got ${before.summaryHeight}`,
  );
  assertNear(before.handleMid, before.summaryMid, 1, "handle vertical center");
  assertNear(before.menuMid, before.summaryMid, 1, "menu vertical center");
  assertNear(before.statusMid, before.summaryMid, 1, "status vertical center");
  assertNear(before.chevronMid, before.summaryMid, 1, "chevron vertical center");

  const accordion = row.locator("details.index-accordion");
  await row.locator("summary.index-pick").click();
  await row.locator(".index-details").waitFor({ state: "visible" });
  await finishAnimations(accordion);

  const expanded = await readRowCenters(row);
  assertNear(expanded.handleMid, before.handleMid, 0.5, "handle stays stationary on expand");
  assertNear(expanded.menuMid, before.menuMid, 0.5, "menu stays stationary on expand");
  assertNear(expanded.statusMid, before.statusMid, 0.5, "status stays stationary on expand");
  assertNear(expanded.chevronMid, before.chevronMid, 0.5, "chevron stays stationary on expand");
}

for (const browserName of (process.env.PLAYWRIGHT_BROWSERS ?? "chromium").split(",")) {
  test(`${browserName}: Index watched toggle meets non-text contrast and centers vertically on tall rows`, async () => {
    const server = await startServer();
    let browser;
    try {
      browser = await launchPinnedBrowser(browserName);
      for (const colorScheme of ["dark", "light"]) {
        const context = await browser.newContext({
          serviceWorkers: "block",
          viewport: { width: 390, height: 844 },
          colorScheme,
          hasTouch: true,
        });
        try {
          const page = await context.newPage();
          await page.goto(`${server.baseURL}/watchlists/41?unwatched=true`);
          const upNextRow = page.locator('[data-item-id="101"]');
          const regularRow = page.locator('[data-item-id="103"]');
          await assertStatusContrast(upNextRow, `${colorScheme} up-next`);
          await assertStatusContrast(regularRow, `${colorScheme} regular`);
          await assertTallRowAlignment(upNextRow);
        } finally {
          await context.close();
        }
      }
    } finally {
      if (browser) await browser.close();
      await stopServer(server.child);
      fs.rmSync(server.temporaryDirectory, { recursive: true, force: true });
    }
  });
}
