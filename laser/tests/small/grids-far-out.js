// A row that starts at a sum times a number. Doubles round where each part is small enough and the product isn't.
function rows(x, y, w, h, c, k, a0, a1, a2, a3, a4, a5, a6, a7, a8, b0, b1, b2, b3, b4, b5, b6, b7, b8) {
  for (var j = 0; j < h; j++) {
    var at = (j + a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7 + a8) * c - (j + b0 + b1 + b2 + b3 + b4 + b5 + b6 + b7 + b8) * k, t = 0.5;
    for (var i = 0; i < w; i++) { t = t * 0.5 + y[at]; x[at] = t; at++; }
  }
}
function made(n, by) { var x = new Array(n); for (var i = 0; i < n; i++) x[i] = i * by + 0.25; return x; }
[[33554430, 33554389, [33554389, 33554389, 33554389, 33554389, 33554389, 33554389, 33554389, 33554389, 33554390], [33554430, 33554430, 33554430, 33554430, 33554430, 33554430, 33554430, 33554430, 33554431]], [50, 9, [0, 0, 0, 0, 0, 0, 0, 0, 1], [0, 0, 0, 0, 0, 0, 0, 0, 1]]].forEach(function (d) {
  var x = made(1200, 0), y = made(1200, 1), a = d[2], b = d[3];
  for (var z = 0; z < 3; z++) rows(x, y, 24, 20, d[0], d[1], a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8]);
  console.log(x[40], x[41], x[42], x[81], x[82], x[83], x[122], x[123], x[124]);
});
// A place so far out that C has no whole number for it. Nothing is there.
function solver(width, height, rowSize) {
  function solve2(x, x0, y, y0, a, c, times) {
    var inv = 1 / c, far = 1e300;
    for (var k = 0; k < times; k++) for (var j = 1; j <= height; j++) {
      var lastRow = (j - 1) * rowSize, at = j * rowSize, nextRow = (j + far) * rowSize, lastX = x[at], lastY = y[at];
      ++at;
      for (var i = 1; i <= width; i++) {
        lastX = x[at] = (x0[at] + a * (lastX + x[at] + x[lastRow] + x[nextRow])) * inv;
        lastY = y[at] = (y0[at] + a * (lastY + y[++at] + y[++lastRow] + y[++nextRow])) * inv;
      }
    }
  }
  return solve2;
}
(function () {
  var solve = solver(20, 20, 22), x = made(600, 0), y = made(600, 0), p = made(600, 1), q = made(600, 2);
  solve(x, p, y, q, 0.1, 1.5, 4); console.log(x[30], y[31], x[450], x[590]);
})();
