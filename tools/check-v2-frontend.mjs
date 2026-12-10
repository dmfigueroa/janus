import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import {
  checkContainedSwapSync,
  dynamicSwapTargetsFromSource,
} from "./check-v2-contained-sync.mjs";
import { checkLazyTriggerOnce } from "./check-v2-lazy-triggers.mjs";
import { checkListeners } from "./check-v2-listeners.mjs";

export { checkContainedSwapSync, checkLazyTriggerOnce, dynamicSwapTargetsFromSource };

const v2Directory = fileURLToPath(new URL("../v2/", import.meta.url));

const JS_RULES = [
  {
    pattern: /["']closedBy["']\s+in\b|HTMLDialogElement\.prototype\b/,
    message:
      'Use native <dialog closedby="any"> and commandfor/command="request-close" instead of JS dialog fallbacks.',
  },
  {
    pattern:
      /\.(?:set|remove)Attribute\(\s*["']hx-(?:get|post|put|patch|delete|trigger|target|swap)["']/,
    message:
      "Keep hx-get, hx-post, hx-put, hx-patch, hx-delete, hx-trigger, hx-target, and hx-swap static. HTMX captures them when it processes an element, so setAttribute/removeAttribute does not change the next request. Use a dedicated element with those attributes fixed, and pass changing values through hx-vals or form fields, which HTMX reads at request time.",
  },
  {
    pattern: /\bfetch\s*\(|\bhtmx\.ajax\s*\(|\bXMLHttpRequest\b/,
    message:
      "Use HTMX hx-* attributes for V2 browser HTTP requests instead of fetch, htmx.ajax, or XMLHttpRequest.",
  },
  {
    pattern: /\.(?:add|remove)EventListener\(\s*(?!["'\s])/,
    message:
      'Register DOM listeners explicitly 1-by-1 with string literals (addEventListener("event", handler, { signal })) instead of looping over listener tables.',
  },
  {
    pattern: /\.removeEventListener\s*\(/,
    message:
      "Tear down DOM listeners with AbortController { signal } and abort() instead of removeEventListener().",
  },
];

export function checkScriptSource(filePath, source) {
  const nameViolations = /(?:^|\/)[^/]+-(?:helpers|utils)\.js$/.test(filePath)
    ? [
        `${filePath}: Avoid grab-bag *-helpers.js or *-utils.js modules; name each V2 script after one cohesive responsibility.`,
      ]
    : [];
  const sourceViolations = JS_RULES.filter((rule) => rule.pattern.test(source)).map(
    (rule) => `${filePath}: ${rule.message}`,
  );
  return [...nameViolations, ...sourceViolations, ...checkListeners(filePath, source)];
}

export function checkLayoutHtmxConfig(layoutSource) {
  const violations = [];
  const metaMatch = layoutSource.match(/<meta\b[^>]*name=["']htmx-config["'][^>]*>/);
  const disablesInheritance = Boolean(
    metaMatch && /"disableInheritance"\s*:\s*true/.test(metaMatch[0]),
  );
  if (!disablesInheritance) {
    violations.push(
      'v2/templates/layout.html: Keep <meta name="htmx-config" content=\'{"disableInheritance":true}\' /> so container hx-* attributes never leak into nested controls.',
    );
  }
  const importMapIndex = layoutSource.search(/<script\b[^>]*type=["']importmap["']/);
  const firstModuleIndex = layoutSource.search(/<script\b[^>]*type=["']module["']/);
  if (importMapIndex >= 0 && firstModuleIndex >= 0 && firstModuleIndex < importMapIndex) {
    violations.push(
      'v2/templates/layout.html: Place <script type="importmap"> before every <script type="module"> so WebKit resolves @janus/* bare specifiers.',
    );
  }
  return violations;
}

function expandIncludes(source, templatesByName, depth = 0) {
  if (depth > 4) return source;
  return source.replaceAll(/\{%\s*include\s+"([^"]+)"\s*%\}/g, (_, includeName) =>
    expandIncludes(templatesByName.get(includeName) ?? "", templatesByName, depth + 1),
  );
}

function extractRefreshOobSelectors(pageSource) {
  const refreshMatch = pageSource.match(/<[^>]*\bid=["']watchlist-refresh["'][^>]*>/);
  if (!refreshMatch) return null;
  const oobMatch = refreshMatch[0].match(/\bhx-select-oob=["']([^"']+)["']/);
  return oobMatch
    ? oobMatch[1]
        .split(",")
        .map((selector) => selector.trim())
        .filter(Boolean)
    : [];
}

function extractPreRenderedDialogFormIds(markupOutsideMain) {
  const dialogs = Array.from(
    markupOutsideMain.matchAll(/<dialog\b[^>]*>([\s\S]*?)<\/dialog>/g),
    ([, body]) => body,
  );
  return dialogs.flatMap((dialogBody) =>
    Array.from(dialogBody.matchAll(/<form\b([^>]*)>([\s\S]*?)<\/form>/g))
      .filter(([, , body]) => body.trim().length > 0)
      .map(([, attributes]) => attributes.match(/\bid=["']([^"']+)["']/)?.[1])
      .filter(Boolean),
  );
}

const DISABLED_ELT_PATTERN = /\b(?:data-)?hx-disabled-elt\s*=\s*(["'])([^"']*)\1/g;

function disabledEltUsesFind(value) {
  return value.split(",").some((part) => {
    const token = part.trim();
    return token === "find" || token.startsWith("find ");
  });
}

function owningElementId(source, index) {
  const tagStart = source.lastIndexOf("<", index);
  const tagEnd = source.indexOf(">", index);
  if (tagStart < 0 || tagEnd < tagStart) return "";
  return source.slice(tagStart, tagEnd + 1).match(/\bid=["']([^"']+)["']/)?.[1] ?? "";
}

function disabledEltExample(elementId) {
  return elementId
    ? `"#${elementId} input, #${elementId} button"`
    : '"#form-id input, #form-id button"';
}

export function checkDisabledElt(templateName, source) {
  const violations = [];
  for (const match of source.matchAll(DISABLED_ELT_PATTERN)) {
    const value = match[2];
    if (!disabledEltUsesFind(value)) continue;
    const example = disabledEltExample(owningElementId(source, match.index ?? 0));
    violations.push(
      `v2/templates/${templateName}: hx-disabled-elt "${value}" disables only the first match of each find selector because vendored htmx resolves find with querySelector. Replace it with a CSS selector that matches every control, for example ${example}, or disable one wrapping <fieldset>.`,
    );
  }
  return violations;
}

export function checkRefreshOobCoverage(pageName, templatesByName) {
  const pageSource = templatesByName.get(pageName) ?? "";
  const oobSelectors = extractRefreshOobSelectors(pageSource);
  if (!oobSelectors) return [];
  const outsideMain = expandIncludes(
    pageSource.replace(/<main\b[\s\S]*?<\/main>/g, ""),
    templatesByName,
  );
  const missingIds = extractPreRenderedDialogFormIds(outsideMain).filter(
    (formId) => !oobSelectors.includes(`#${formId}`),
  );
  return missingIds.map(
    (formId) =>
      `v2/templates/${pageName}: Pre-rendered sibling dialog form #${formId} must be listed in #watchlist-refresh hx-select-oob (or loaded on demand as an empty <form id="${formId}"></form> shell).`,
  );
}

async function listFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries.map((entry) => {
      const entryPath = join(directory, entry.name);
      return entry.isDirectory() ? listFiles(entryPath) : [entryPath];
    }),
  );
  return nested.flat();
}

async function readDirectoryFiles(directory, filter) {
  const files = (await listFiles(directory)).filter(filter);
  return Promise.all(files.map(async (filePath) => [filePath, await readFile(filePath, "utf8")]));
}

async function runChecks() {
  const staticDirectory = join(v2Directory, "static");
  const templatesDirectory = join(v2Directory, "templates");
  const [scripts, templates, rustFiles] = await Promise.all([
    readDirectoryFiles(
      staticDirectory,
      (filePath) =>
        filePath.endsWith(".js") && !relative(staticDirectory, filePath).startsWith("vendor/"),
    ),
    readDirectoryFiles(templatesDirectory, () => true),
    readDirectoryFiles(join(v2Directory, "src"), (filePath) => filePath.endsWith(".rs")),
  ]);
  const templatesByName = new Map(
    templates.map(([filePath, source]) => [relative(templatesDirectory, filePath), source]),
  );
  const violations = [
    ...scripts.flatMap(([filePath, source]) =>
      checkScriptSource(relative(v2Directory, filePath), source),
    ),
    ...checkLayoutHtmxConfig(templatesByName.get("layout.html") ?? ""),
    ...Array.from(templatesByName.entries()).flatMap(([name, source]) => [
      ...checkRefreshOobCoverage(name, templatesByName),
      ...checkDisabledElt(name, source),
      ...checkLazyTriggerOnce(name, source),
    ]),
    ...checkContainedSwapSync(
      templatesByName,
      dynamicSwapTargetsFromSource(rustFiles.map(([, source]) => source).join("\n")),
    ),
  ];
  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runChecks();
}
