const fs = require("node:fs");
const path = require("node:path");

const staticDirectory = path.resolve(__dirname, "../static");

function patchHtmlDialogElement(window) {
  const prototype = window.HTMLDialogElement?.prototype;
  if (!prototype) return;
  prototype.showModal = function showModal() {
    this.open = true;
    this.setAttribute("open", "");
    this.querySelector("[autofocus]")?.focus();
  };
  prototype.close = function close() {
    this.open = false;
    this.removeAttribute("open");
    this.dispatchEvent(new window.Event("close"));
  };
  prototype.requestClose = function requestClose() {
    const cancel = new window.Event("cancel", { cancelable: true });
    if (this.dispatchEvent(cancel)) this.close();
  };
}

// jsdom's XPath evaluator requires a result type. Browsers default a missing type to 0.
function patchXPathEvaluate(window) {
  const evaluate = window.XPathExpression.prototype.evaluate;
  window.XPathExpression.prototype.evaluate = function (context, type, result) {
    return evaluate.call(this, context, type ?? 0, result);
  };
}

function patchCssEscape(window) {
  window.CSS ??= {};
  window.CSS.escape ??= (value) => value;
}

function installNotificationsModule(window) {
  if (window.__janusNotificationsLoaded) return;
  window.__janusNotificationsLoaded = true;
  const source = fs
    .readFileSync(path.join(staticDirectory, "notifications.js"), "utf8")
    .replaceAll(/^export /gm, "");
  window.eval(source);
}

function evalStaticModule(window, fileName) {
  const raw = fs.readFileSync(path.join(staticDirectory, fileName), "utf8");
  if (raw.includes('"@janus/notifications"')) installNotificationsModule(window);
  const source = raw.replaceAll(/^import\s[\s\S]*?;\r?\n/gm, "").replaceAll(/^export /gm, "");
  window.eval(source);
}

module.exports = {
  evalStaticModule,
  installNotificationsModule,
  patchCssEscape,
  patchHtmlDialogElement,
  patchXPathEvaluate,
};
