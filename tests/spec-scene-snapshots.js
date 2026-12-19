// AOT speculative regions: heap scene objects read through snapshots.
// @ref LLP 0033#5-scene-snapshots — mutations between and inside region invocations stay visible
var Class = { create: function() { return function() { this.initialize.apply(this, arguments); }; } };
var V = Class.create();
V.prototype = { initialize: function(x, y) { this.x = x; this.y = y; }, add: function(o) { return new V(this.x + o.x, this.y + o.y); } };
var S = Class.create();
S.prototype = { initialize: function(p, r) { this.pos = p; this.r = r; }, hit: function(v) { var d = this.pos.add(v); return d.x * d.x + d.y * d.y < this.r * this.r; } };
var T = Class.create();
T.prototype = { initialize: function(p, r) { this.pos = p; this.r = r; }, hit: function(v) { return this.pos.x + v.x > this.r; } };
function pick(list, v, skip) {
  var best = null, n = 0;
  for (var i = 0; i < list.length; i++) { var s = list[i]; if (s != skip && s.hit(v)) { best = s; n++; } }
  return best === null ? new V(n, -1) : best.pos;
}
function run(scene, k) {
  var acc = 0, last = null;
  for (var j = 0; j < 50; j++) {
    var p = pick(scene.items, new V(j * k, -j), last);
    acc += p.x * 3 + p.y;
    if (p === scene.items[0].pos) acc += 1000;
    last = scene.items[j % scene.items.length];
  }
  return acc;
}
function setup() { return { items: [new S(new V(1, 2), 5), new T(new V(-3, 1), 4), new S(new V(0, 0), 2)] }; }
var sc = setup(), out = [], q;
for (q = 0; q < 300; q++) out.push(run(sc, q % 7));
sc.items[1].pos.x = 50;
sc.items[2].pos = new V(2, 2);
for (q = 0; q < 300; q++) out.push(run(sc, q % 5));
var g0 = sc.items[0];
function poke(scene) { var t = 0; for (var i = 0; i < scene.items.length; i++) t += scene.items[i].r; g0.r = g0.r + 1; return t; }
var pk = 0;
for (q = 0; q < 200; q++) pk += poke(sc);
for (q = 0; q < 50; q++) out.push(run(sc, q % 3));
console.log(out.slice(0, 4).join(','), out.slice(300, 304).join(','), out.length, out.reduce(function(a, b) { return a + b; }, 0), pk, g0.r);
