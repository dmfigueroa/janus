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
  const lazyDialog = source("static/lazy-dialog.js");
  const rest = rels.map(source).join("\n");
  return `const connectLazyDialog = (() => {\n${lazyDialog}\nreturn connectLazyDialog;\n})();\n${rest}`;
}

module.exports = { dialogModules };
