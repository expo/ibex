// Rows of a grid that go on with values from the element before: every answer has to be what one row after the other gives.
function sum(x) { var h = 0; for (var i = 0; i < x.length; i++) { var v = x[i]; h = (h * 31 + (typeof v === "number" ? (v !== v ? 7 : v * 1000 | 0) : v === undefined ? 5 : 9)) | 0; } return h; }
function solver(width, height, size) {
  var rowSize = size;
  function solve(x, x0, a, c, times) {
    var inv = 1 / c;
    for (var k = 0; k < times; k++) {
      for (var j = 1; j <= height; j++) {
        var lastRow = (j - 1) * rowSize, at = j * rowSize, nextRow = (j + 1) * rowSize, lastX = x[at];
        ++at;
        for (var i = 1; i <= width; i++) lastX = x[at] = (x0[at] + a * (lastX + x[++at] + x[++lastRow] + x[++nextRow])) * inv;
      }
    }
  }
  function solve2(x, x0, y, y0, a, c, times) {
    var inv = 1 / c;
    for (var k = 0; k < times; k++) for (var j = 1; j <= height; j++) {
      var lastRow = (j - 1) * rowSize, at = j * rowSize, nextRow = (j + 1) * rowSize, lastX = x[at], lastY = y[at];
      ++at;
      for (var i = 1; i <= width; i++) {
        lastX = x[at] = (x0[at] + a * (lastX + x[at] + x[lastRow] + x[nextRow])) * inv;
        lastY = y[at] = (y0[at] + a * (lastY + y[++at] + y[++lastRow] + y[++nextRow])) * inv;
      }
    }
  }
  return { solve: solve, solve2: solve2 };
}
// Rows that reach further back or on than the next one, and running sums.
function reach(x, y, w, h, s, back, on) {
  for (var j = 0; j < h; j++) { var at = 40 + j * s, a = at - back, b = at + on, t = 0.5; for (var i = 0; i < w; i++) { t = t * 0.5 + x[a] + y[b]; x[at] = t; at++; a++; b++; } }
}
function sums(x, w, h) { for (var j = 0; j < h; j++) { var t = 0, at = j * w; for (var i = 0; i < w; i++) { t = t + x[at]; x[at] = t; at = at + 1; } } }
// Each row starts from what the row before has written.
function seeded(x, w, h, s, k) { for (var j = 1; j <= h; j++) { var at = j * s, t = x[(j - 1) * s + k]; for (var i = 0; i < w; i++) { t = t * 0.25 + x[at]; x[at] = t; at++; } } }
function filled(n, seed) { var x = new Array(n), s = seed; for (var i = 0; i < n; i++) { s = (s * 1103515245 + 12345) & 0x7fffffff; x[i] = (s % 1000) / 8 + 0.125; } return x; }
function pushed(n, seed) { var x = [], s = seed; for (var i = 0; i < n; i++) { s = (s * 1103515245 + 12345) & 0x7fffffff; x.push((s % 1000) / 8 + 0.125); } return x; }
var last = typeof process !== "undefined" && process.env && process.env.MODE;
var makers = [filled, pushed];
for (var r = 0; r < 3; r++) for (var m = 0; m < 2; m++) {
  var make = makers[m];
  [[32, 32, 34], [33, 17, 35], [40, 8, 42], [16, 9, 50], [15, 30, 17], [64, 23, 66]].forEach(function (d) {
    var n = d[2] * (d[1] + 2), g = solver(d[0], d[1], d[2]);
    var x = make(n, 1), x0 = make(n, 2), y = make(n, 3), y0 = make(n, 4);
    g.solve(x, x0, 1, 4, 3); g.solve2(x, x0, y, y0, 0.5, 3, 2);
    // The same array for both.
    g.solve(y, y, 1, 5, 2); g.solve2(x, y, x, y0, 0.25, 2, 1); g.solve2(x, y, y, x, 0.25, 2, 1);
    console.log(m, d.join(), sum(x), sum(x0), sum(y), sum(y0), x[n >> 1], y[n >> 1]);
  });
  // Rows that lie on top of each other, or closer than they are wide.
  [[32, 20, 20, 0, 0], [32, 20, 1, 1, 0], [32, 20, 2, 3, 1], [24, 16, 30, 30, 29], [24, 16, 30, 29, 30], [24, 16, 30, 31, 31], [24, 24, 25, 24, 26], [24, 24, 24, 25, 23], [20, 33, 40, 40, 0], [20, 33, 19, 38, 19], [20, 33, 10, 30, 7]].forEach(function (d) {
    var n = 60 + d[1] * d[2] + d[0] + 60, x = make(n, 5), y = make(n, 6);
    reach(x, y, d[0], d[1], d[2], d[3], d[4]); reach(x, x, d[0], d[1], d[2], d[3], d[4]); reach(y, x, d[0], d[1], d[2], d[4], d[3]);
    console.log(d.join(), sum(x), sum(y));
  });
  var q = make(40 * 40, 7); sums(q, 40, 40); sums(q, 20, 80); console.log(sum(q));
}
// Things that never happened before: gaps, other values, NaN, -0, arrays that end too soon, sizes that are not whole.
function odd(change, name, w, h) {
  var n = 34 * 34, x = filled(n, 8), x0 = filled(n, 9), g = solver(w || 32, h || 32, 34);
  change(x, x0); g.solve(x, x0, 1, 4, 2); console.log(name, x.length, sum(x), sum(x0), x[600], x[601], x[1100]);
}
[0, 5, 23, 24, 29].forEach(function (k) { var x = filled(30 * 26, 10); seeded(x, 24, 25, 30, k); console.log("seeded", k, sum(x)); });
// Arrays that have something else than numbers in a few places from the start.
[undefined, null, "3", true, "x"].forEach(function (v) {
  for (var at = 0; at < 34 * 34; at += 97) { var x = filled(34 * 34, 8), x0 = filled(34 * 34, 9); x[at] = v; solver(32, 32, 34).solve(x, x0, 1, 4, 1); console.log(String(v), at, sum(x), x[at]); x0[at] = v; solver(32, 32, 34).solve2(x, x0, x0, x, 1, 4, 1); console.log(sum(x), sum(x0)); }
});
var ODD = 1;
if (ODD) {
odd(function (x) { x[600] = NaN; }, "NaN");
odd(function (x) { x[600] = -0; x[601] = -0; x[602] = 1 / 0; }, "zero and infinity");
odd(function (x) { delete x[600]; }, "gap");
odd(function (x) { x[700] = undefined; }, "undefined");
odd(function (x) { x[700] = null; }, "null");
odd(function (x) { x[700] = "3"; }, "text");
odd(function (x) { x[700] = true; }, "boolean");
odd(function (x) { x[34 * 20 + 1] = { valueOf: function () { return 2; } }; }, "object");
odd(function (x) { x.length = 900; }, "short");
odd(function (x, x0) { x0.length = 900; }, "short source");
odd(function (x) {}, "not whole", 31.5, 30.5);
odd(function (x) {}, "none", 32, 0);
odd(function (x) {}, "one", 1, 32);
odd(function (x) {}, "NaN size", NaN, 32);
odd(function (x) {}, "endless", 32, 1e3);
}
