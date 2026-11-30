// Procedural gremlin avatars. Every agent gets a deterministic pixel gremlin from its name.
// 12x12 grid, mirrored left to right. Pure SVG, colours come from CSS custom properties.
var Gremlin = (function () {
  function hash(str) {
    var h = 1779033703 ^ str.length;
    for (var i = 0; i < str.length; i++) {
      h = Math.imul(h ^ str.charCodeAt(i), 3432918353);
      h = (h << 13) | (h >>> 19);
    }
    return function () {
      h = Math.imul(h ^ (h >>> 16), 2246822507);
      h = Math.imul(h ^ (h >>> 13), 3266489909);
      return ((h ^= h >>> 16) >>> 0) / 4294967296;
    };
  }
  // Left half only (x 0..5, 5 is next to the centre line). Rows 0..11.
  var HEADS = [
    { rows: { 4: 2, 5: 1, 6: 1, 7: 1, 8: 1, 9: 1, 10: 2 } },
    { rows: { 4: 1, 5: 1, 6: 1, 7: 1, 8: 1, 9: 2, 10: 3 } },
    { rows: { 3: 3, 4: 2, 5: 1, 6: 1, 7: 1, 8: 1, 9: 1, 10: 2 } },
    { rows: { 4: 2, 5: 2, 6: 1, 7: 1, 8: 1, 9: 1, 10: 1 } },
  ];
  var EARS = [
    [[0, 2], [0, 3], [1, 3], [0, 4], [1, 4], [1, 5], [0, 5]],
    [[1, 0], [1, 1], [0, 1], [1, 2], [2, 2], [1, 3], [2, 3]],
    [[0, 5], [0, 6], [1, 6], [0, 7]],
    [[2, 1], [2, 2], [1, 2], [2, 3], [1, 3], [0, 3], [1, 4]],
    [[0, 3], [1, 3], [0, 4], [1, 4], [0, 5], [1, 5], [0, 6]],
  ];
  var EAR_INNER = [[[0, 4]], [[1, 2]], [[0, 6]], [[1, 3]], [[0, 4], [0, 5]]];
  var TOPS = [[], [[5, 3], [5, 2]], [[4, 3], [4, 2], [3, 1]], [[5, 3]], [[3, 3], [5, 3]]];
  var PALETTE = ["moss", "lime", "teal", "sky", "indigo", "violet", "rose", "rust", "amber", "slate"];

  function build(seed, mood) {
    var r = hash(String(seed));
    var pick = function (list) { return list[Math.floor(r() * list.length)]; };
    var head = pick(HEADS);
    var earIndex = Math.floor(r() * EARS.length);
    var top = pick(TOPS);
    var hue = pick(PALETTE);
    var eyeStyle = Math.floor(r() * 4);
    var mouthStyle = Math.floor(r() * 4);
    var px = {};
    var set = function (x, y, c) { if (x >= 0 && x < 6 && y >= 0 && y < 12) px[x + "," + y] = c; };
    Object.keys(head.rows).forEach(function (y) {
      for (var x = head.rows[y]; x < 6; x++) set(x, Number(y), "b");
    });
    EARS[earIndex].forEach(function (p) { set(p[0], p[1], "b"); });
    EAR_INNER[earIndex].forEach(function (p) { set(p[0], p[1], "s"); });
    top.forEach(function (p) { set(p[0], p[1], "s"); });
    var bottom = Math.max.apply(null, Object.keys(head.rows).map(Number));
    for (var x = head.rows[bottom]; x < 6; x++) set(x, bottom, "s");
    var ey = 6;
    if (mood === "asleep") {
      set(3, ey + 1, "k"); set(4, ey + 1, "k");
    } else if (eyeStyle === 0) {
      set(3, ey, "w"); set(3, ey + 1, "k");
    } else if (eyeStyle === 1) {
      set(3, ey, "w"); set(4, ey, "w"); set(4, ey + 1, "k"); set(3, ey + 1, "w");
    } else if (eyeStyle === 2) {
      set(4, ey, "w"); set(4, ey + 1, "k");
    } else {
      set(2, ey + 1, "w"); set(3, ey + 1, "k"); set(3, ey, "w");
    }
    if (mood === "alert") { set(3, ey - 1, "w"); }
    var my = 9;
    if (mouthStyle === 0) { set(4, my, "k"); set(5, my, "k"); }
    else if (mouthStyle === 1) { set(3, my, "k"); set(4, my, "w"); set(5, my, "k"); }
    else if (mouthStyle === 2) { set(5, my, "k"); set(4, my, "k"); set(3, my - 1, "k"); }
    else { set(4, my, "k"); set(5, my, "w"); }
    return { px: px, hue: hue };
  }

  function svg(seed, opts) {
    opts = opts || {};
    var g = build(seed, opts.mood);
    var rects = "";
    Object.keys(g.px).forEach(function (key) {
      var xy = key.split(",").map(Number);
      var cls = "g" + g.px[key];
      rects += '<rect class="' + cls + '" x="' + xy[0] + '" y="' + xy[1] + '" width="1.02" height="1.02"/>';
      rects += '<rect class="' + cls + '" x="' + (11 - xy[0]) + '" y="' + xy[1] + '" width="1.02" height="1.02"/>';
    });
    var size = opts.size || 24;
    return (
      '<span class="gremlin hue-' + (opts.hue || g.hue) + (opts.cls ? " " + opts.cls : "") + '" style="--s:' + size + 'px"' +
      (opts.label ? ' role="img" aria-label="' + opts.label + '"' : ' aria-hidden="true"') +
      '><svg viewBox="-1 0 14 13" shape-rendering="crispEdges">' + rects + "</svg></span>"
    );
  }
  return { svg: svg, hues: PALETTE };
})();
