const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");

function source(rel) {
  return fs
    .readFileSync(path.join(root, rel), "utf8")
    .replaceAll(/^export /gm, "")
    .replaceAll(/^import [\s\S]*?;\n/gm, "");
}

function dialogModules(...rels) {
  return ["static/app.js", ...rels].map(source).join("\n");
}

function evalDialogEntry(window, rel = "static/app.js") {
  window.eval(source(rel));
}

module.exports = { dialogModules, evalDialogEntry, source };
