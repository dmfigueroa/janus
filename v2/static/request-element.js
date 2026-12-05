export function requestElement(event) {
  const element = event.detail?.elt || event.detail?.requestConfig?.elt;
  return element instanceof Element ? element : null;
}
