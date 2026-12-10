const OPEN_TAG_PATTERN = /<[a-zA-Z][\w:-]*(?:\s+(?:[^>"']|"[^"]*"|'[^']*')*)?>/g;
const HX_TRIGGER_PATTERN = /\b(?:data-)?hx-trigger\s*=\s*(?:"([^"]*)"|'([^']*)')/;
const HX_GET_PATTERN = /\b(?:data-)?hx-get\s*=/;

function triggerHasOnceModifier(triggerValue) {
  const withoutFilters = triggerValue.replaceAll(/\[[^\]]*\]/g, "");
  return withoutFilters.split(",").some((part) => /\bonce\b/.test(part));
}

function onceTriggerValue(tag) {
  if (!HX_GET_PATTERN.test(tag)) return null;
  const match = tag.match(HX_TRIGGER_PATTERN);
  const value = match?.[1] ?? match?.[2] ?? "";
  return value && triggerHasOnceModifier(value) ? value : null;
}

export function checkLazyTriggerOnce(templateName, source) {
  return Array.from(source.matchAll(OPEN_TAG_PATTERN), ([tag]) => onceTriggerValue(tag))
    .filter(Boolean)
    .map(
      (value) =>
        `v2/templates/${templateName}: hx-trigger "${value}" on an hx-get element permanently disables retries after a transient failure. Replace the once modifier with a boolean DOM-state filter (for example toggle[this.open && !!this.querySelector('.section-loading')] or click[!document.getElementById('...').childElementCount]).`,
    );
}
