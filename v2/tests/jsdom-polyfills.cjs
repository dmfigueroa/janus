// jsdom shims shared by the v2 DOM suites. Each caller applies only the patches it needs.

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

module.exports = { patchCssEscape, patchHtmlDialogElement, patchXPathEvaluate };
