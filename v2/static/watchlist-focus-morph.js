function relativeRect(element, containerRect) {
  if (!element) return null;
  const rect = element.getBoundingClientRect();
  return {
    left: rect.left - containerRect.left,
    right: containerRect.right - rect.right,
    top: rect.top - containerRect.top,
    width: rect.width,
    height: rect.height,
    fontSize: Number.parseFloat(getComputedStyle(element).fontSize) || 16,
  };
}

export function captureFocusSnapshot(card, elements) {
  const cardRect = card.getBoundingClientRect();
  return {
    cardHeight: cardRect.height,
    poster: relativeRect(elements.poster, cardRect),
    label: relativeRect(elements.label, cardRect),
    title: relativeRect(elements.title, cardRect),
    parent: relativeRect(elements.parent, cardRect),
    action: relativeRect(elements.action, cardRect),
  };
}

function deltaHorizontal(from, to, isRtl) {
  return isRtl ? from.right - to.right : to.left - from.left;
}

function posterSpec(target, from, to, isRtl) {
  if (!target || !from || !to || from.width <= 0) return null;
  const endScale = to.width / from.width;
  const midScale = endScale + (1 - endScale) * 0.25;
  const deltaX = deltaHorizontal(from, to, isRtl);
  const deltaY = to.top - from.top;
  return {
    target,
    keyframes: [
      { transform: "none", offset: 0 },
      {
        transform: `translate(${deltaX * 0.5}px, ${deltaY * 0.3}px) scale(${midScale})`,
        offset: 0.5,
      },
      { transform: `translate(${deltaX}px, ${deltaY}px) scale(${endScale})`, offset: 1 },
    ],
  };
}

function labelSpec(target, from, to, isRtl) {
  if (!target || !from || !to || from.fontSize <= 0) return null;
  const endScale = to.fontSize / from.fontSize;
  const deltaX = deltaHorizontal(from, to, isRtl);
  const deltaY = to.top - from.top;
  return {
    target,
    keyframes: [
      { transform: "none", offset: 0 },
      { transform: `translate(${deltaX}px, ${deltaY * 0.5}px) scale(${endScale})`, offset: 0.45 },
      { transform: `translate(${deltaX}px, ${deltaY}px) scale(${endScale})`, offset: 1 },
    ],
  };
}

function actionSpec(target, from, to, isRtl, trim) {
  if (!target || !from || !to) return null;
  const deltaX = deltaHorizontal(from, to, isRtl);
  const deltaY = to.top - from.top;
  const midY = Math.max(deltaY, -trim * 0.45);
  return {
    target,
    keyframes: [
      { transform: "none", offset: 0 },
      { transform: `translate(${deltaX}px, ${midY}px)`, offset: 0.45 },
      { transform: `translate(${deltaX}px, ${deltaY}px)`, offset: 1 },
    ],
  };
}

function titleSpec(target, from, to, isRtl) {
  if (!target || !from || !to) return null;
  const scale = to.fontSize / from.fontSize;
  const deltaX = deltaHorizontal(from, to, isRtl);
  const deltaY = to.top - from.top;
  const extraHeight = Math.max(0, from.height - to.height / scale);
  const extraInline = Math.max(0, from.width - to.width / scale);
  const rightTrim = isRtl ? 0 : extraInline;
  const leftTrim = isRtl ? extraInline : 0;
  const bottomTrim = extraHeight > 2 ? extraHeight : 0;
  const fullClip = "inset(0 0 0 0)";
  const endClip = `inset(0 ${rightTrim}px ${bottomTrim}px ${leftTrim}px)`;
  return {
    target,
    keyframes: [
      { transform: "none", clipPath: fullClip, offset: 0 },
      {
        transform: `translate(${deltaX * 0.6}px, ${deltaY * 0.55}px) scale(${1 - (1 - scale) * 0.65})`,
        clipPath: fullClip,
        offset: 0.55,
      },
      {
        transform: `translate(${deltaX}px, ${deltaY}px) scale(${scale})`,
        clipPath: endClip,
        offset: 1,
      },
    ],
  };
}

function parentSpec(target, from, to, isRtl) {
  if (!target || !from || !to) return null;
  const deltaX = deltaHorizontal(from, to, isRtl);
  const deltaY = to.top - from.top;
  return {
    target,
    keyframes: [{ transform: "none" }, { transform: `translate(${deltaX}px, ${deltaY}px)` }],
  };
}

export function buildFocusMorphSpecs(host, card, elements, expanded, collapsed) {
  const isRtl = getComputedStyle(card).direction === "rtl";
  const trim = Math.max(0, expanded.cardHeight - collapsed.cardHeight);
  return [
    {
      target: card,
      keyframes: [
        { clipPath: "inset(0 0 0 0 round var(--radius-card))" },
        { clipPath: `inset(0 0 ${trim}px 0 round var(--radius-card))` },
      ],
    },
    {
      target: host,
      pseudoElement: "::before",
      keyframes: [
        { opacity: 0, offset: 0 },
        { opacity: 0, offset: 0.65 },
        { opacity: 1, offset: 1 },
      ],
    },
    posterSpec(elements.poster, expanded.poster, collapsed.poster, isRtl),
    labelSpec(elements.label, expanded.label, collapsed.label, isRtl),
    titleSpec(elements.title, expanded.title, collapsed.title, isRtl),
    parentSpec(elements.parent, expanded.parent, collapsed.parent, isRtl),
    actionSpec(elements.action, expanded.action, collapsed.action, isRtl, trim),
    ...elements.secondary.map((target) => ({
      target,
      keyframes: [
        { opacity: 1, offset: 0 },
        { opacity: 0, offset: 0.3 },
        { opacity: 0, offset: 1 },
      ],
    })),
  ].filter(Boolean);
}
