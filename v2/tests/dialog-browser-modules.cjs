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
  const session = source("static/dialog-session.js");
  const rest = rels.map(source).join("\n");
  return `const connectDialogSession = (() => {\n${session}\nreturn connectDialogSession;\n})();\n${rest}`;
}

module.exports = { dialogModules };
