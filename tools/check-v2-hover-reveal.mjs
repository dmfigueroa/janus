import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const v2StaticDirectory = fileURLToPath(new URL("../v2/static/", import.meta.url));
const repositoryRoot = fileURLToPath(new URL("../", import.meta.url));

/**
 * Selectors allowed to start at opacity 0 under fine-pointer hover media.
 * Past mistake: PR #443 hid `.card-rotation` (Watch/Skip) until hover even though
 * v1 `CardRotationActions` stays visible. v1 only hover-hides the overflow menu
 * trigger (`WatchlistCardMenu` md opacity), so keep that allowlist entry only.
 */
const ALLOWED_HOVER_OPACITY_ZERO_SELECTORS = new Set(["button.card-menu-trigger"]);

function stripComments(source) {
  return source.replace(/\/\*[\s\S]*?\*\//g, "");
}

function extractHoverMediaBodies(source) {
  const bodies = [];
  const mediaPattern = /@media\b[^{]*\{/g;
  for (const match of source.matchAll(mediaPattern)) {
    if (!/hover:\s*hover/.test(match[0])) continue;
    const bodyStart = match.index + match[0].length;
    let depth = 1;
    let index = bodyStart;
    while (index < source.length && depth > 0) {
      const character = source[index];
      if (character === "{") depth += 1;
      else if (character === "}") depth -= 1;
      index += 1;
    }
    bodies.push(source.slice(bodyStart, index - 1));
  }
  return bodies;
}

function selectorsWithOpacityZero(mediaBody) {
  const selectors = [];
  const rulePattern = /([^{}]+)\{([^{}]*)\}/g;
  for (const match of mediaBody.matchAll(rulePattern)) {
    const selectorList = match[1].trim();
    const declarations = match[2];
    if (!/(?:^|;)\s*opacity\s*:\s*0(?:\s*!important)?\s*(?:;|$)/m.test(declarations)) {
      continue;
    }
    for (const selector of selectorList.split(",")) {
      const trimmed = selector.trim().replace(/\s+/g, " ");
      if (trimmed) selectors.push(trimmed);
    }
  }
  return selectors;
}

export function checkHoverRevealSource(filePath, source) {
  const withoutComments = stripComments(source);
  const violations = [];
  for (const body of extractHoverMediaBodies(withoutComments)) {
    for (const selector of selectorsWithOpacityZero(body)) {
      if (ALLOWED_HOVER_OPACITY_ZERO_SELECTORS.has(selector)) continue;
      violations.push(
        `${filePath}: Do not hide \`${selector}\` with opacity:0 under @media (hover: hover). Keep controls visible like their v1 counterparts; only allowlisted selectors may hover-reveal (currently: ${[
          ...ALLOWED_HOVER_OPACITY_ZERO_SELECTORS,
        ].join(", ")}).`,
      );
    }
  }
  return violations;
}

async function listCssFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries
      .filter((entry) => entry.name !== "vendor")
      .map((entry) => {
        const entryPath = join(directory, entry.name);
        return entry.isDirectory() ? listCssFiles(entryPath) : [entryPath];
      }),
  );
  return nested.flat().filter((filePath) => filePath.endsWith(".css"));
}

async function runChecks() {
  const cssFiles = await listCssFiles(v2StaticDirectory);
  const violations = (
    await Promise.all(
      cssFiles.map(async (filePath) =>
        checkHoverRevealSource(
          relative(repositoryRoot, filePath),
          await readFile(filePath, "utf8"),
        ),
      ),
    )
  ).flat();
  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runChecks();
}
