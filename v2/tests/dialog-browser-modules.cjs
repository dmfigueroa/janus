const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");

function source(rel) {
  return fs
    .readFileSync(path.join(root, rel), "utf8")
    .replaceAll(/^export /gm, "")
    .replaceAll(/^import [\s\S]*?;\n/gm, "");
}

function bind(name, rel) {
  const body = source(rel);
  return `const ${name} = (() => {\n${body}\nreturn ${name};\n})();`;
}

function pageEvents() {
  return bind("createPageController", "static/page-events.js");
}

function dialogModules(...rels) {
  return [pageEvents(), ...["static/app.js", ...rels].map(source)].join("\n");
}

function evalDialogEntry(window, rel = "static/app.js") {
  window.eval(`${pageEvents()}\n${source(rel)}`);
}

module.exports = { dialogModules, evalDialogEntry, pageEvents, source };
