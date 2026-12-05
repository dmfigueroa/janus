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

function dialogModules(...rels) {
  const shared = [
    bind("requestElement", "static/request-element.js"),
    bind("showNotification", "static/notification.js"),
    bind("connectDialogSession", "static/dialog-session.js"),
  ].join("\n");
  return `${shared}\n${rels.map(source).join("\n")}`;
}

function evalDialogEntry(window, rel) {
  window.eval(`${bind("showNotification", "static/notification.js")}\n${source(rel)}`);
}

module.exports = { dialogModules, evalDialogEntry, source };
