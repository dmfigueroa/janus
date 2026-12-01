import { readdir, readFile } from "node:fs/promises";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const v2SourceDirectory = fileURLToPath(new URL("../v2/src/", import.meta.url));
const repositoryRoot = fileURLToPath(new URL("../", import.meta.url));

/**
 * Ceiling for short item rustdoc that restates a type or function.
 * Past mistakes: PR #443 / #440 agents added `/// Watch Now card action…`,
 * `/// Whether Watch Now may offer…`, `/// Positions captured…`, and similar
 * one-liners that `/no-comments` deleted. Architecture cannot ban comments;
 * clippy cannot tell narration from a real invariant. This ratchet fails when
 * a change adds more short restating docs. Lower the baseline when cleaning.
 *
 * Short comments that record a constraint (AGENTS.md) are exempt when they
 * carry a policy signal word or an explicit `Constraint:` prefix.
 */
export const NARRATION_BASELINE = 109;

const ITEM_PATTERN =
  /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:async\s+)?(?:struct|enum|type|fn|const|static)\b/;
const SECTION_PATTERN = /#\s*(Errors|Panics|Safety|Examples|Arguments|Returns)\b/;
const CONSTRAINT_SIGNAL =
  /^(?:Constraint:)|(?:^|\b)(?:v1|quirk|invariant|coexist(?:ence)?|sqlite|protocol|must|never|wins|htmx|idempotent|derived|ordering|coerce|envelope|compatib)/i;

function readDocBlock(lines, startIndex) {
  const block = [];
  let index = startIndex;
  while (index < lines.length && /^\s*\/\/\//.test(lines[index])) {
    block.push(lines[index]);
    index += 1;
  }
  return { block, nextIndex: index };
}

function skipAttributes(lines, startIndex) {
  let index = startIndex;
  while (index < lines.length && (/^\s*$/.test(lines[index]) || /^\s*#\[/.test(lines[index]))) {
    index += 1;
  }
  return index;
}

function proseFromBlock(block) {
  return block.map((line) => line.replace(/^\s*\/\/\/\s?/, "").trim()).filter(Boolean);
}

function isShortNarration(prose, nextLine) {
  const text = prose.join("\n");
  return (
    ITEM_PATTERN.test(nextLine) &&
    !SECTION_PATTERN.test(text) &&
    !CONSTRAINT_SIGNAL.test(text) &&
    prose.length > 0 &&
    prose.length <= 2
  );
}

export function findNarrationComments(filePath, source) {
  const lines = source.split(/\r?\n/);
  const hits = [];
  for (let index = 0; index < lines.length; index += 1) {
    if (!/^\s*\/\/\//.test(lines[index])) continue;
    const startLine = index + 1;
    const { block, nextIndex } = readDocBlock(lines, index);
    const itemIndex = skipAttributes(lines, nextIndex);
    const nextLine = (lines[itemIndex] ?? "").trim();
    const prose = proseFromBlock(block);
    if (isShortNarration(prose, nextLine)) {
      hits.push({
        filePath,
        line: startLine,
        text: prose.join(" "),
        item: nextLine.slice(0, 80),
      });
    }
    index = nextIndex - 1;
  }
  return hits;
}

export function checkNarrationRatchet(hits, baseline = NARRATION_BASELINE) {
  if (hits.length < baseline) {
    return [
      `v2/src rustdoc narration ratchet is ${hits.length} but baseline is ${baseline}. Lower NARRATION_BASELINE in tools/check-v2-rustdoc-narration.mjs so the ceiling keeps falling.`,
    ];
  }
  if (hits.length > baseline) {
    const samples = hits
      .slice(0, 5)
      .map((hit) => `${hit.filePath}:${hit.line}: ${hit.text}`)
      .join("\n");
    return [
      `v2/src rustdoc narration ratchet is ${hits.length} (baseline ${baseline}). Delete short /// comments that restate the next item; keep only constraints names and types cannot carry (v1 quirks, ordering invariants, coexistence), marked with those signals or a Constraint: prefix. Examples:\n${samples}`,
    ];
  }
  return [];
}

async function listRustFiles(directory) {
  const entries = await readdir(directory, { withFileTypes: true });
  const nested = await Promise.all(
    entries.map((entry) => {
      const entryPath = join(directory, entry.name);
      return entry.isDirectory() ? listRustFiles(entryPath) : [entryPath];
    }),
  );
  return nested.flat().filter((filePath) => filePath.endsWith(".rs"));
}

async function runChecks() {
  const rustFiles = await listRustFiles(v2SourceDirectory);
  const hits = (
    await Promise.all(
      rustFiles.map(async (filePath) =>
        findNarrationComments(relative(repositoryRoot, filePath), await readFile(filePath, "utf8")),
      ),
    )
  ).flat();
  const violations = checkNarrationRatchet(hits);
  if (violations.length > 0) {
    console.error(violations.join("\n"));
    process.exitCode = 1;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await runChecks();
}
