function round(value) {
  return Math.round(value * 100) / 100;
}

function geometryOf(box) {
  return {
    left: round(box.left),
    right: round(box.right),
    top: round(box.top),
    bottom: round(box.bottom),
    width: round(box.width),
    height: round(box.height),
  };
}

module.exports = { geometryOf, round };
