function dispatchDialogCommand(dialog, command, button) {
  if (command === "show-modal") dialog.showModal(button);
  else if (command === "request-close") dialog.requestClose();
  else if (command === "close") dialog.close();
}

function patchHtmlDialogElement(window) {
  const prototype = window.HTMLDialogElement?.prototype;
  if (!prototype) return;
  const invokers = new WeakMap();
  prototype.showModal = function showModal(invoker) {
    if (this.open) return;
    const focusTarget =
      invoker instanceof window.HTMLElement ? invoker : window.document.activeElement;
    if (focusTarget instanceof window.HTMLElement) invokers.set(this, focusTarget);
    this.open = true;
    this.setAttribute("open", "");
    this.querySelector("[autofocus]")?.focus();
  };
  prototype.close = function close() {
    if (!this.open) return;
    this.open = false;
    this.removeAttribute("open");
    const opener = invokers.get(this);
    invokers.delete(this);
    if (opener instanceof window.HTMLElement && opener.isConnected) opener.focus();
    this.dispatchEvent(new window.Event("close"));
  };
  prototype.requestClose = function requestClose() {
    const cancel = new window.Event("cancel", { cancelable: true });
    if (this.dispatchEvent(cancel)) this.close();
  };
  if (window.document.__invokerCommandsPatched) return;
  window.document.__invokerCommandsPatched = true;
  window.document.addEventListener("click", (event) => {
    const button =
      event.target instanceof window.Element
        ? event.target.closest("button[commandfor][command]")
        : null;
    if (!button || button.disabled) return;
    const dialog = window.document.getElementById(button.getAttribute("commandfor"));
    if (dialog instanceof window.HTMLDialogElement) {
      dispatchDialogCommand(dialog, button.getAttribute("command"), button);
    }
  });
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
