const VOID_TAGS = new Set(
  "area base br col embed hr img input link meta source track wbr".split(" "),
);
const REQUEST_ATTRIBUTE = /\bhx-(?:get|post|put|patch|delete)\s*=/;
const REFERENCE = 'v2/templates/rotations-list.html (hx-sync="#lineup-reorder:queue all")';

function attributeValue(attributes, name) {
  const match = attributes.match(new RegExp(`\\b${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`));
  if (!match) return null;
  return match[1] ?? match[2] ?? "";
}

function descriptor(tag, attributes) {
  const className = attributeValue(attributes, "class") ?? "";
  return {
    tag,
    id: attributeValue(attributes, "id") ?? "",
    classes: className.split(/\s+/).filter(Boolean),
  };
}

function matchesSelector(selector, ancestor) {
  if (selector.startsWith("#")) return ancestor.id === selector.slice(1);
  if (selector.startsWith(".")) return ancestor.classes.includes(selector.slice(1));
  if (/^[A-Za-z][\w:-]*$/.test(selector)) return ancestor.tag === selector.toLowerCase();
  return false;
}

function ancestorSelectors(target, dynamicTargets) {
  if (!target.includes("{{")) {
    return target
      .split(",")
      .map((part) => part.trim())
      .filter(Boolean);
  }
  if (!target.includes("target")) return [];
  return dynamicTargets;
}

function targetContainsRequest(target, ancestors, dynamicTargets) {
  return ancestorSelectors(target, dynamicTargets).some((selector) => {
    if (/^(?:find|next|previous)\b/.test(selector)) return false;
    const simple = selector.startsWith("closest ")
      ? selector.slice("closest ".length).trim()
      : selector;
    return ancestors.some((ancestor) => matchesSelector(simple, ancestor));
  });
}

function requestAction(attributes) {
  return (
    attributeValue(attributes, "hx-post") ??
    attributeValue(attributes, "hx-get") ??
    attributeValue(attributes, "hx-delete") ??
    "request"
  );
}

function missingSyncMessage(templateName, target, action) {
  return [
    `v2/templates/${templateName}: ${action} swaps ${target} from inside that target and has no hx-sync.`,
    "disableInheritance blocks inherited hx-sync, so set hx-sync on this request element.",
    `Reference pattern: ${REFERENCE}.`,
  ].join(" ");
}

function popTag(ancestors, tag) {
  const index = ancestors.findLastIndex((ancestor) => ancestor.tag === tag);
  if (index >= 0) ancestors.splice(index);
}

function noteRequest(state, attributes) {
  if (!REQUEST_ATTRIBUTE.test(attributes) || /\bhx-sync\s*=/.test(attributes)) return;
  const target = attributeValue(attributes, "hx-target");
  if (!target || !targetContainsRequest(target, state.ancestors, state.dynamicTargets)) return;
  state.violations.push(missingSyncMessage(state.templateName, target, requestAction(attributes)));
}

function noteOpenTag(state, raw, tag, attributes) {
  noteRequest(state, attributes);
  if (tag === "script" || tag === "style") {
    state.skipping = tag;
    return;
  }
  if (raw.endsWith("/>") || VOID_TAGS.has(tag)) return;
  state.ancestors.push(descriptor(tag, attributes));
}

function closingBracket(source, from) {
  let quote = "";
  for (let index = from; index < source.length; index += 1) {
    const character = source[index];
    if (quote) {
      if (character === quote) quote = "";
      continue;
    }
    if (character === '"' || character === "'") {
      quote = character;
      continue;
    }
    if (character === ">") return index;
  }
  return -1;
}

function nextTag(source, from) {
  const start = source.indexOf("<", from);
  if (start < 0) return null;
  if (source.startsWith("<!--", start)) {
    const end = source.indexOf("-->", start + 4);
    return { skipTo: end < 0 ? source.length : end + 3 };
  }
  if (source[start + 1] === "!" || source[start + 1] === "?") {
    const end = source.indexOf(">", start + 2);
    return { skipTo: end < 0 ? source.length : end + 1 };
  }
  const end = closingBracket(source, start + 1);
  if (end < 0) return null;
  return { raw: source.slice(start, end + 1), end: end + 1 };
}

function parseTag(raw) {
  const match = raw.match(/^<(\/?)([a-zA-Z][\w:-]*)/);
  if (!match) return null;
  const attributes = raw.slice(match[0].length, raw.endsWith("/>") ? -2 : -1);
  return { raw, slash: match[1], tag: match[2], attributes };
}

function visitTag(state, parsed) {
  if (!parsed) return;
  const { raw, slash, tag, attributes } = parsed;
  const name = tag.toLowerCase();
  if (state.skipping) {
    state.skipping = slash && name === state.skipping ? "" : state.skipping;
    return;
  }
  if (slash) {
    popTag(state.ancestors, name);
    return;
  }
  noteOpenTag(state, raw, name, attributes);
}

function scanMarkup(templateName, source, dynamicTargets) {
  const state = {
    templateName,
    dynamicTargets,
    ancestors: [],
    violations: [],
    skipping: "",
  };
  let cursor = 0;
  while (cursor < source.length) {
    const tag = nextTag(source, cursor);
    if (!tag) break;
    cursor = tag.end ?? tag.skipTo;
    if (tag.raw) visitTag(state, parseTag(tag.raw));
  }
  return [...new Set(state.violations)];
}

function expandIncludes(source, templatesByName, depth = 0) {
  if (depth > 4) return source;
  return source.replaceAll(/\{%\s*include\s+"([^"]+)"\s*%\}/g, (_, name) =>
    expandIncludes(templatesByName.get(name) ?? "", templatesByName, depth + 1),
  );
}

function includedTemplateNames(templatesByName) {
  const names = new Set();
  for (const source of templatesByName.values()) {
    for (const match of source.matchAll(/\{%\s*include\s+"([^"]+)"\s*%\}/g)) {
      names.add(match[1]);
    }
  }
  return names;
}

export function dynamicSwapTargetsFromSource(source) {
  return [...new Set([...source.matchAll(/"(#[A-Za-z][\w-]*)"/g)].map((match) => match[1]))];
}

export function checkContainedSwapSync(templatesByName, dynamicTargets = []) {
  const included = includedTemplateNames(templatesByName);
  return [...templatesByName.keys()].flatMap((templateName) => {
    if (included.has(templateName)) return [];
    const expanded = expandIncludes(templatesByName.get(templateName) ?? "", templatesByName);
    return scanMarkup(templateName, expanded, dynamicTargets);
  });
}
