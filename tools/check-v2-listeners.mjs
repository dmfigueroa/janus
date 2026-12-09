const OPEN_DELIMITERS = new Set(["(", "{", "["]);
const CLOSE_DELIMITERS = new Set([")", "}", "]"]);

function skipQuoted(source, start) {
  const quote = source[start];
  let index = start + 1;
  while (index < source.length) {
    if (source[index] === "\\") {
      index += 2;
      continue;
    }
    if (source[index] === quote) return index + 1;
    index += 1;
  }
  return source.length;
}

function skipComment(source, start) {
  if (source[start + 1] === "/") {
    const newline = source.indexOf("\n", start + 2);
    return newline < 0 ? source.length : newline + 1;
  }
  if (source[start + 1] === "*") {
    const end = source.indexOf("*/", start + 2);
    return end < 0 ? source.length : end + 2;
  }
  return start;
}

function advanceToken(source, index) {
  const character = source[index];
  if (character === '"' || character === "'" || character === "`") {
    return skipQuoted(source, index);
  }
  if (character === "/") {
    const next = skipComment(source, index);
    if (next !== index) return next;
  }
  return index + 1;
}

function depthDelta(character) {
  if (OPEN_DELIMITERS.has(character)) return 1;
  if (CLOSE_DELIMITERS.has(character)) return -1;
  return 0;
}

function pushArgument(args, source, start, end) {
  const value = source.slice(start, end).trim();
  if (value.length > 0) args.push(value);
}

function parseCallArguments(source, openParenIndex) {
  const args = [];
  let depth = 1;
  let argStart = openParenIndex + 1;
  let index = openParenIndex + 1;

  while (index < source.length && depth > 0) {
    const next = advanceToken(source, index);
    if (next !== index + 1) {
      index = next;
      continue;
    }
    const character = source[index];
    depth += depthDelta(character);
    if ((depth === 1 && character === ",") || depth === 0) {
      pushArgument(args, source, argStart, index);
      argStart = index + 1;
    }
    index += 1;
  }
  return args;
}

function stripComments(source) {
  let output = "";
  let index = 0;
  while (index < source.length) {
    const character = source[index];
    if (character === '"' || character === "'" || character === "`") {
      const next = skipQuoted(source, index);
      output += source.slice(index, next);
      index = next;
      continue;
    }
    if (character === "/" && (source[index + 1] === "/" || source[index + 1] === "*")) {
      index = skipComment(source, index);
      output += " ";
      continue;
    }
    output += character;
    index += 1;
  }
  return output;
}

export function extractAddEventListenerCalls(source) {
  const cleaned = stripComments(source);
  const pattern = /([A-Za-z0-9_$.?]+)\.addEventListener\s*\(/g;
  return Array.from(cleaned.matchAll(pattern), (match) => {
    const openParen = (match.index ?? 0) + match[0].length - 1;
    return {
      target: match[1],
      args: parseCallArguments(cleaned, openParen),
    };
  });
}

function eventNameLiteral(firstArg) {
  const match = firstArg?.match(/^["']([^"']+)["']$/);
  return match ? match[1] : null;
}

function hasSignalOption(optionsArg) {
  if (!optionsArg || !optionsArg.startsWith("{") || !optionsArg.endsWith("}")) return false;
  return /(?:^|[{,\s])signal(?:\s*:|\s*[,}])/.test(optionsArg);
}

function isAbortOnceListener(args) {
  return eventNameLiteral(args[0]) === "abort" && /\bonce\s*:\s*true\b/.test(args[2] ?? "");
}

export function checkListenerSignals(filePath, source) {
  const calls = extractAddEventListenerCalls(source);
  return calls.flatMap(({ args }) => {
    const eventName = eventNameLiteral(args[0]);
    if (!eventName || isAbortOnceListener(args) || hasSignalOption(args[2])) return [];
    return [
      `${filePath}: addEventListener("${eventName}", ...) must pass an options object with { signal } from AbortController (or createPageController() from "@janus/page-events") so listeners tear down cleanly instead of leaking or using boolean capture flags.`,
    ];
  });
}

export function checkPageHideTeardown(filePath, source) {
  if (filePath === "static/page-events.js") return [];
  const calls = extractAddEventListenerCalls(source);
  return calls.flatMap(({ args }) => {
    if (eventNameLiteral(args[0]) !== "pagehide") return [];
    const aborts = /\.abort\s*\(/.test(args[1] ?? "");
    const once = /\bonce\s*:\s*true\b/.test(args[2] ?? "");
    if (!aborts && !once) return [];
    return [
      `${filePath}: Do not abort listeners or pass { once: true } on pagehide; back-forward cache restores keep the document alive without rerunning modules. Use createPageController() from "@janus/page-events" instead.`,
    ];
  });
}

export function checkListeners(filePath, source) {
  return [...checkListenerSignals(filePath, source), ...checkPageHideTeardown(filePath, source)];
}
