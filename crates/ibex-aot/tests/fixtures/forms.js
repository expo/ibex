function show() { console.log(Array.prototype.map.call(arguments, function (x) { return Object.is(x, -0) ? '-0' : String(x); }).join(' ')); }
function dump(a) { var s = []; for (var i = 0; i < a.length; i++) s.push(i in a ? (Object.is(a[i], -0) ? '-0' : String(a[i])) : 'hole'); return s.join(','); }
function words(a, b, n, x) {
  var xl = x & 0x3fff, xh = x >> 14, c = 0, i = 0, j = 0;
  while (--n >= 0) {
    var l = a[i] & 0x3fff, h = a[i++] >> 14, m = xh * l + h * xl;
    l = xl * l + ((m & 0x3fff) << 14) + b[j] + c;
    c = (l >> 28) + (m >> 14) + xh * h;
    b[j++] = l & 0xfffffff;
  }
  return c;
}
function run(a, b, n, x) { var r; try { r = words(a, b, n, x); } catch (e) { r = e.name; } show('words', r, dump(b)); }
run([1, 2, 3, 268435455], [5, 6, 7, 268435455], 4, 268435455);
run([1.5, 2, -3, 4e9], [5, 6.25, 7, 8], 4, -12345678);
run([1, , 3, 4], [5, 6, , 8], 4, 99999);
run([1, '7', 3, 4], [5, 6, 'x', 8], 4, 99999);
run([1, 2, 3, 4], [1, 2], 4, 99999);
run([0, 0, 0], [-0, 0, -0], 3, -1);
run([1, { valueOf: function () { show('valueOf'); return 3; } }, 5], [1, 2, 3], 3, 77);
var frozen = Object.freeze([1, 2, 3]); run([1, 2, 3], frozen, 3, 5);
var acc = [1, 2, 3]; Object.defineProperty(acc, 1, { get: function () { show('get'); return 9; }, set: function (v) { show('set', v); } });
run([1, 2, 3], acc, 3, 5);
function sign(a, n) { var r = []; for (var i = 0; i < n; i++) { r[i] = a[i] * -1 + a[i] * 0; } return r; }
var s = sign([0, 1, -1, 2.5, NaN, Infinity], 6); show('sign', dump(s));
function negzero(n) { var out = [1, 1, 1, 1, 1]; for (var i = 0; i < n; i++) { var k = i * -1; out[i] = k; } return out; }
show('negzero', dump(negzero(5)));
function negcarry(n) { var t = 7, u = 0; for (var i = -3; i < n; i++) { t = i * 0; u += 1 / t; } return t; }
show('negcarry', negcarry(0), negcarry(1), negcarry(-5));
function modulo(a, n, m) { var o = [9, 9, 9, 9, 9, 9]; for (var i = 0; i < n; i++) o[i] = a[i] % m; return o; }
show('mod', dump(modulo([5, -5, 0, -0, 4.5, -3], 6, 3)), dump(modulo([5, -5, 0, 1, 2, 3], 6, 0)), dump(modulo([5, -5, 0, 1, 2, 3], 6, -2)));
function modindex(n, m) { var t = [0, 0, 0, 0], h = -7; for (var i = 0; i < n; i++) { h = (h * 31 + i) % 1000; t[((h % m) + m) % m] += h; } return t.join() + '/' + h; }
show('modindex', modindex(40, 4));
function big(n) { var x = 1, y = 3; for (var i = 0; i < n; i++) { x = x * 3 + i; y = (y * 1103515245 + 12345) & 0x7fffffff; } return x + ',' + y; }
show('big', big(10), big(60), big(300));
function cursor(a, b, w, h) {
  for (var j = 1; j <= h; j++) { var p = j * w, q = (j - 1) * w; for (var i = 1; i <= w; i++) { b[p] = a[++q] - a[p] * 0.5; ++p; } }
}
var A = [], B = []; for (var i = 0; i < 60; i++) { A.push(i * 1.25); B.push(0.5); }
cursor(A, B, 5, 4); show('cursor', dump(B)); cursor(A, A, 5, 4); show('alias', dump(A)); cursor(A, B, 5, 40); show('over', dump(B));
cursor(A, B, -2, 3); show('negw', dump(B)); cursor(A, B, 2.5, 3); show('fracw', dump(B));
function swap(a, n) { var t; for (var i = 0, j = n - 1; i < j; i++, j--) { t = a[i]; a[i] = a[j]; a[j] = t; } return a; }
show('swap', dump(swap([1, 'b', { toString: function () { return 'obj'; } }, 4.5, null], 5)), dump(swap([1, 2, , 4], 4)));
function nested(n, m) { var s = 0; for (var i = 0; i < n; i++) for (var j = 0; j < m; j++) { if ((i ^ j) & 1) s += i * j; else if (j > i) s -= j; else continue; if (s > 1e6) break; } return s; }
show('nested', nested(30, 30), nested(300, 200), nested(0, 5), nested(-1, 5));
function outer() {
  var w = 4, h = 3, c = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16], last;
  function go(d) { for (var j = 0; j < h; j++) for (var i = 0; i < w; i++) { last = c[j * w + i]; d[j * w + i] = last * 2; } }
  var d = new Array(12).fill(0); go(d); show('cells', dump(d), last);
  w = 4.5; go(d); show('cells2', dump(d)); w = undefined; go(d); show('cells3', dump(d)); w = '3'; go(d); show('cells4', dump(d), last);
}
outer();
function bitsy(a, n) { var h = 0; for (var i = 0; i < n; i++) { h = ((h << 5) - h + (a[i] | 0)) >>> 0; h ^= h >>> 7; h = ~h; h = h >>> (i & 31); } return h; }
show('bits', bitsy([1.9, -1.9, 4294967296.5, NaN, 'q', 1e300, -0, 5, 6], 9), bitsy([], 40));
function f64a(n) { var f = new Float64Array(n), t = [1, 2, 3]; for (var i = 0; i < n; i++) { f[i] = i / 3; if (i > 0) f[i] -= f[i - 1] * t[i % 3]; } return Array.prototype.join.call(f); }
show('f64', f64a(8));
function eq(a, n, k) { var c = 0; for (var i = 0; i < n; i++) { if (a[i] === k) c++; if (a[i] !== a[0]) c += 10; } return c; }
show('eq', eq([1, 'a', 'b' + 'c', 'bc', null, undefined, true], 7, 'bc'), eq([0, -0, 0, NaN], 4, 0), eq([0, -0, NaN, NaN], 4, NaN), eq([true, false, 1], 3, true));
function props(o, n) { var s = 0; for (var i = 0; i < n; i++) { s += o.x * i + o.y; if (i == 5) s += o.z; } return s; }
var P = { x: 2, y: 0.5, z: 7 }; show('props', props(P, 3), props(P, 20), props({ y: 1, x: 3, z: 1 }, 20), props({ x: 1, get y() { return 4; }, z: 2 }, 9), props({ x: 1 }, 9));
function grow(a, n) { for (var i = 0; i < n; i++) a[i] = i * 2; return a; } show('grow', dump(grow([], 6)), dump(grow([5, , 7], 6)));
function down(a, n) { while (--n >= 0) a[n] = 0; return a; } show('down', dump(down([], 5)), dump(down([1, 2, 3, 4], 4)));
Array.prototype[2] = 'proto'; show('holes', dump(sign([1, 2, , 4], 4))); delete Array.prototype[2];
function fin(n) { var s = 0, i = 2147483640; for (; i < n; i++) s = i; return s + i; } show('wide', fin(2147483660));
function down2(n) { var s = 0, i = -2147483640; for (; i > n; i--) s = i; return s + i; } show('wide2', down2(-2147483660));
function bools(a, n) { var r = [9, 9, 9, 9, 9, 9]; for (var i = 0; i < n; i++) r[i] = a[i] < 3; return dump(r); } show('bools', bools([1, 2, 3, 4], 4));
function boolkey(a, n) { var s = 0; for (var i = 0; i < n; i++) { var k = i > 2; s += a[k]; } return s; } var bk = [1, 2, 3]; bk['true'] = 50; bk['false'] = 7; show('boolkey', boolkey(bk, 6));
function boolinc(n) { var t = 0, b = false; for (var i = 0; i < n; i++) { b = i > 1; var old = b++; t += old === true ? 100 : old; } return t + ':' + b; } show('boolinc', boolinc(5));
function boolprop(o, n) { for (var i = 0; i < n; i++) o.p = i > 1; return o.p; } show('boolprop', boolprop({ p: 3 }, 4));
function early(a, n) { for (var i = 0; i < n; i++) if (a[i] > 2) return i; return -1; } show('early', early([1, 2, 3], 3), early([1, 2], 2));
function rows(m, n) { var s = 0, prev = m[0]; for (var i = 0; i < n; i++) { var row = m[i]; for (var j = 0; j < row.length; j++) s = s * 3 + row[j] - prev[j]; prev = row; } return s; }
show('rows', rows([[1, 2, 3], [4, 5, 6], [7, 8, 9.5], [1, 1, 1]], 4), rows([[1, 2], 'xy', [3, 4]], 3), rows([[1], [2], [3]], 3));
function append(a, b, n) { for (var i = 0; i < n; i++) { a[a.length] = i * 1.5; b[b.length] = b[i] + a.length; } return dump(a) + '/' + dump(b); }
var ap = [1, 2, 3]; show('append', append([], [1], 9), append(ap, ap, 7), append([1, 'x'], [2, 3], 40)); ap = [1, 2]; ap.foo = 1; show('append', append(ap, [0.5], 12), ap.foo);
Array.prototype[3] = 'p'; show('append proto', dump(down([], 5)), append([1, 2], [1], 4)); delete Array.prototype[3];
var sealed = Object.preventExtensions([1, 2]); try { append(sealed, [1], 3); } catch (e) { show(e.name); } show(dump(sealed));
function kinds(a, b, n) { var s = 0; for (var k = 0; k < 3; k++) for (var i = 0; i < n; i++) { s += a[i] * b[i]; b[i] = s; } return s + '/' + dump(b); }
show('kinds', kinds([1.5, 2, 3], [4, 5.5, 6], 3), kinds([1, 2, 3], [4.5, 5, 6], 3), kinds([1, 2, 3], [4, 5, 6], 3), kinds([1.5, 2], [1, 2], 2));
function fills(n) { var r = [], t = [0.5]; for (var i = n; --i >= 0;) r[i] = 0; for (var i = 0; i < n; i++) r[i] += i / 4; for (var i = 0; i < 2 * n; i++) t[i] = i; return dump(r) + '/' + t.length; }
show('fills', fills(6), fills(300).length);
function spin(n) { var i = 0; while (i++ < n); do { i -= 2; } while (i > 0); return i; } show('spin', spin(9), spin(0), spin(-3));
function bottom(a, n) { var s = 0; while (--n >= 0) { if (a[n] > 2) s += a[n]; else a[n] = s; } return s + '/' + n + '/' + dump(a); } show('bottom', bottom([1, 2, 3, 4], 4), bottom([1.5, 9, 'x', 4], 4), bottom([], 3), bottom([5, 6], 0));
function inner(a, b, n) { var t = 0; for (var j = 0; j < 4; j++) { for (var i = 1; i < n; i++) b[i] = a[i - 1] + a[i + 1]; t += b[j] > 3 ? b[j] : 1; } return t + '/' + dump(b); } show('inner', inner([1, 2, 3, 4, 5, 6], [0.5, 0, 0, 0, 0, 0], 5), inner([1, 2, 3], [1, 2, 3], 5));

(function () {
function Num(a) { this.array = a; this.t = a.length; this.k = 0; }
Num.prototype.am = function am(i, x, w, j, c, n) {
  var a = this.array, b = w.array, xl = x & 0x3fff, xh = x >> 14;
  while (--n >= 0) {
    var l = a[i] & 0x3fff, h = a[i++] >> 14, m = xh * l + h * xl;
    l = xl * l + ((m & 0x3fff) << 14) + b[j] + c;
    c = (l >> 28) + (m >> 14) + xh * h;
    b[j++] = l & 0xfffffff;
  }
  return c;
};
function square(x, r) {
  for (var i = 0; i < x.t - 1; ++i) {
    var c = x.am(i, x.array[i], r, 2 * i, 0, 1);
    if ((r.array[i + x.t] += x.am(i + 1, 2 * x.array[i], r, 2 * i + 1, c, x.t - i - 1)) >= 0x10000000) {
      r.array[i + x.t] -= 0x10000000; r.array[i + x.t + 1] = 1;
    }
  }
  return dump(r.array);
}
function fill(n, f) { var a = []; for (var i = 0; i < n; i++) a.push(f(i)); return a; }
function zeros(n) { return fill(n, function () { return 0; }); }
function big(i) { return (i * 123456789 + 987654321) & 0xfffffff; }
for (var rep = 0; rep < 3; rep++) show('square', square(new Num(fill(12, big)), new Num(zeros(26))));
show('square frac', square(new Num(fill(12, function (i) { return big(i) + 0.5; })), new Num(zeros(26))));
show('square str', square(new Num(fill(12, function (i) { return i == 5 ? '77' : big(i); })), new Num(zeros(26))));
show('square hole', square(new Num([1, 2, , 4, 5, 6, , 8]), new Num([0, 0, 0, 0, 0, , 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])));
var old = Num.prototype.am, traced = 0, probe = new Num(fill(9, big));
Num.prototype.am = function (i, x, w, j, c, n) { traced++; return old.call(this, i, x, w, j, c, n); };
show('replaced', square(probe, new Num(zeros(20))), traced); Num.prototype.am = old;
var evil = fill(9, big); Object.defineProperty(evil, 4, { get: function () { Num.prototype.am = function () { traced++; return 1; }; return 3; }, configurable: true });
show('in the middle', square(new Num(evil), new Num(zeros(20))), traced); Num.prototype.am = old;
show('restored', square(probe, new Num(zeros(20))), traced);
probe.am = function () { return 2; }; show('own', square(probe, new Num(zeros(20))));
function step(o, d) { o.k = o.k + d; o.n++; return o.k; }
function walk(o, n, d) { var s = 0; for (var i = 0; i < n; i++) s += step(o, d); return s; }
function Obj() { this.k = 1; this.n = 0; }
var o = new Obj(); show('put', walk(o, 30, 3), o.k, o.n, walk(o, 30, 0.5), o.k, o.n, walk(o, 9, '!'), o.k, o.n);
var o2 = new Obj(); Object.freeze(o2); try { show('frozen', walk(o2, 30, 1)); } catch (e) { show(e.name); } show('frozen', o2.k, o2.n);
var o3 = { _k: 1, get k() { return this._k; }, set k(v) { this._k = v * 2; }, n: 0 }; show('accessor', walk(o3, 10, 1), o3.k, o3.n);
o = new Obj(); o.k = 268435400; show('range', walk(o, 60, 7), o.k, o.n);
function thrower(a, i) { a[i] = a[i] + 1; return a[i].x.y; }
function tryit(a) { var s = 0; for (var i = 0; i < 5; i++) s += thrower(a, i); return s; }
try { show(tryit([1, 2, 3, 4, 5])); } catch (e) { show(e.name); }
var partial = [1, 2, 3, 4, 5]; try { tryit(partial); } catch (e) { show('partial', dump(partial)); }
function neg(a, b) { return a * b; }
function signs(n) { var r = []; for (var i = 0; i < n; i++) r[i] = 1; for (var i = 0; i < n; i++) r[i] = 1 / neg(i - 2, 0); return dump(r); }
show('signs', signs(6));
function missing(a, b) { return b === undefined ? a : a + b; }
function few(n) { var s = 0; for (var i = 0; i < n; i++) s += missing(i) + missing(i, 1) + missing(i, 1, 2); return s; }
show('args', few(40));
function nothing(a, i) { a[i] = i; }
function none(n) { var a = zeros(n), s = ''; for (var i = 0; i < n; i++) s = nothing(a, i); return dump(a) + s; }
show('none', none(8));
function pick(a, i) { if (i % 3 == 0) return a[i]; if (i % 3 == 1) return i * 0.5; return 'x'; }
function mixed(a, n) { var r = fill(n, function () { return 'q'; }); for (var i = 0; i < n; i++) { var v = pick(a, i); if (v === 'x') r[0] = i; } return dump(r); }
show('mixed', mixed(fill(20, big), 20));
function deep(n, a) { if (n > 0) return deep(n - 1, a) + 1; var s = 0; for (var i = 0; i < 20; i++) s += get(a, i % 4); return s; }
function get(a, i) { return a[i]; }
show('deep', deep(50, [1, 2, 3, 4]));
(function () {
  var w = 3, table = [5, 6, 7, 8], unset;
  function at(i) { return table[i & w] * w; }
  function sum(n) { var s = 0; for (var i = 0; i < n; i++) s += at(i); return s; }
  show('captured', sum(30)); w = 1; show('captured', sum(30)); w = 0.5; show('captured', sum(5)); table = 'abcd'; show('captured', sum(5)); w = unset; show('captured', sum(5));
})();
function long(a, n) { var h = 0; for (var i = 0; i < n; i++) { h = (h * 31 + a[i & 7]) | 0; a[i & 7] = h & 255; } return h; }
function longs(a, n) { var s = 0; for (var i = 0; i < n; i++) s = (s + long(a, 9000)) | 0; return s; }
show('slices', longs([1, 2, 3, 4, 5, 6, 7, 8], 12));
function Box2(a) { this.a = a; this.in = { b: [4, 5, 6], k: 2 }; this.f = 1; }
Box2.prototype.k = 3;
Box2.prototype.at = function at(i) { this.f = this.f + 1; return this.a[i]; };
function reads(o, p, n) { var s = 0; for (var i = 0; i < n; i++) { p.a[i] = o.a[i] + o.in.b[i % 3] * o.k + o.in.k; s += o.a[i]; } return s + ':' + dump(p.a); }
var ra = new Box2([1, 2, 3, 4]), rb = new Box2([9, 8, 7, 6]); show('reads', reads(ra, rb, 4), reads(ra, ra, 4));
Object.freeze(ra.a); try { show(reads(rb, ra, 4)); } catch (e) { show(e.name); } show('frozen', reads(ra, rb, 4), reads(ra, rb, 6));
function same(o, n) { for (var i = 0; i < n; i++) { var r = o.a, w = o.a; w[i] = r[i] + 1; } return dump(o.a); } try { show(same(ra, 4)); } catch (e) { show(e.name); } show('same', same(rb, 4));
function writer(o, n) { var s = 0; for (var i = 0; i < n; i++) { s += o.f; s += o.at(i & 3); s += o.f * 100; } return s; } show('writer', writer(rb, 9), rb.f);
function chain(o, n) { var s = 0; for (var i = 0; i < n; i++) { if (i == 3) o.in = { b: [1], k: i }; s += o.in.k; } return s; } show('chain', chain(rb, 6));
(function () { var t = [1, 2, 3, 4], u = t; function go(n) { for (var i = 0; i < n; i++) { t[i] = t[i] + u[(i + 1) & 3]; } return dump(t); } show('cells', go(4), go(4)); t = Object.freeze([1, 2]); try { show(go(2)); } catch (e) { show(e.name); } t = [1, 2]; u = 'str'; show(go(2)); })();
})();
function f(node, n) { var s = 0; for (var k = 0; k < n; k++) { var row = node.data; for (var j = 0; j < 8; j++) { s += row[j]; if (j === 3) row = node.other; } } return s; }
var node = { data: [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5], other: [1, 2, 3, 4, 5, 6, 7, 8, 'pad'] }; var t = 0; for (var r = 0; r < 2000; r++) t += f(node, 50); show('switch', t, f(node, 1));
function g(a, b, n) { var s = 0; for (var k = 0; k < n; k++) { for (var j = 0; j < 6; j++) { s += a[j] * 2; if (j === 2) a = b; } a = k & 1 ? b : [0.25, 1.25, 2.25, 3.25, 4.25, 5.25]; } return s; }
var dd = [0.5, 1.5, 2.5, 3.5, 4.5, 5.5], ii = [1, 2, 3, 4, 5, 6]; t = 0; for (var r = 0; r < 500; r++) t += g(dd, ii, 9); show('swap', t, g(ii, dd, 3));
function h(a, n) { var s = 0; for (var k = 0; k < n; k++) { for (var j = 0; j < 6; j++) { if (j === 4 && k === 3) a[1] = 'x'; s += a[j] | 0; } } return s; }
t = 0; for (var r = 0; r < 300; r++) t += h([0.5, 1.5, 2.5, 3.5, 4.5, 5.5], 6); show('kind', t);
function p(a, b, n) { for (var k = 0; k < n; k++) { for (var j = 0; j < 4; j++) { b[j] = a[j] + 0.5; if (k === 2 && j === 1) b.push(1); } } return b.join(); }
show('push', p([1.5, 2.5, 3.5, 4.5], [0.5, 0.5, 0.5, 0.5], 5), p([1, 2, 3, 4], [1, 2, 3, 4], 5));
function c(h, n) { var s = 0; for (var k = 0; k < n; k++) { var rows = h.rows; for (var j = 0; j < rows.length; j++) { var r = rows[j]; for (var i = 0; i < r.length; i++) s += r[i] | 0; } } return s; }
show('rows', c({ rows: [[0.5, 1.5], [1, 2, 3], [2.5, 'q'], []] }, 30), c({ rows: [new Float64Array([1, 2]), [3.5]] }, 30));
(function () {
function T(name, f) { try { show(name, f()); } catch (e) { show(name, "threw", e.name, e.message); } }

function twin(rows, n) { var s = 0; for (var j = 0; j < 3; j++) { var row = rows[j & 0]; for (var i = 0; i < n + 0; i++) { s += row[i & 1]; row = rows[i & 3]; } } return s; }
T("twin", function () { return twin([[1.5, 2.5], [1, 2], [3.5, 4.5], [7, 8]], 40); });
function twinw(rows, n) { for (var j = 0; j < 3; j++) { var row = rows[j & 0]; for (var i = 0; i < n + 0; i++) { row[i & 1] = i * 0.5; row = rows[i & 3]; } } return rows.map(function (r) { return dump(r); }).join("/"); }
T("twinw", function () { return twinw([[1.5, 2.5], [1, 2], [3.5, 4.5], [7, 8]], 40); });
function twinc(rows, n) { var s = 0; for (var j = 0; j < 3; j++) { var row = rows[j & 0], i = n; while (--i >= 0) { s += row[i & 1]; if (i < 20) row = rows[1]; } } return s; }
T("twinc", function () { return twinc([[1.5, 2.5], [1, 2]], 40); });
function twins(rows, n) { var s = ""; for (var j = 0; j < 3; j++) { var row = rows[j & 0]; for (var i = 0; i < n + 0; i++) { s += row[i & 1]; row[i & 1] = i + 0.25; row = rows[(i + 1) & 3]; } } return s + rows.map(function (r) { return dump(r); }).join("/"); }
T("twins", function () { return twins([[1.5, 2.5], ["a", {}], [3.5, 4.5], [7, 8, 9, 10, 11, 12]], 12); });
function Node(a, next) { this.a = a; this.next = next; }
function ring(arrs) { var first = new Node(arrs[0], null), p = first; for (var i = 1; i < arrs.length; i++) { p.next = new Node(arrs[i], null); p = p.next; } p.next = first; return first; }
function chain(o, n) { var s = 0; for (var j = 0; j < 6; j++) { var a = o.a, p = o; for (var i = 0; i < n + 0; i++) { s += a[i & 7] * 2; p = p.next; a = p.a; } } return s; }
T("chain", function () { return chain(ring([[0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5], [1, 2, 3, 4, 5, 6, 7, 8, "pad"], [1.25, 2.25, 3.25, 4.25, 5.25, 6.25, 7.25, 8.25]]), 30); });
function chainw(o, n) { var s = 0; for (var j = 0; j < 6; j++) { var a = o.a, p = o; for (var i = 0; i < n + 0; i++) { s += a[i & 7]; a[i & 7] = i + 0.5; p = p.next; a = p.a; } } return s; }
var guard = [11, 12, 13, 14, 15, 16, 17, 18, "g"], sv = [1, 2, 3, 4, 5, 6, 7, 8, "pad"], guard2 = [21, 22, 23, 24, 25, 26, 27, 28, "g"];
var rw = ring([[0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5], sv, [1.25, 2.25, 3.25, 4.25, 5.25, 6.25, 7.25, 8.25]]);
T("chainw", function () { return chainw(rw, 30) + "/" + dump(rw.a) + "/" + dump(sv) + "/" + dump(guard) + "/" + dump(guard2); });

function fillp(o, n) { var s = 0; for (var j = 0; j < 3; j++) { var a = o[j]; for (var i = 0; i < n + 0; i++) { a[i] = i + j; s += a[i]; } } return s; }
var h = [1, , 3, 4]; h.tag = "x"; console.log(fillp([[1, 2, 3, 4], [5, 6, 7, 8], h], 4));
})();
(function () {
function f(x, y, n) { var s = 0; for (var k = 0; k < n; k++) { var a = (k & 1) ? x : y; var j = 0; while (a[j] > 0) { s += a[j + 1]; j++; } } return s; }
console.log('f1', f([1, 2, 3, 4, 5, 0, 0, 'pad'], [1.5, 2.5, 3.5, 0, 0], 6));
console.log('f2', f([1.5, 2.5, 3.5, 0, 0], [1, 2, 3, 4, 5, 0, 0, 'pad'], 6));
function g(x, y, n) { for (var k = 0; k < n; k++) { var a = (k & 1) ? x : y; var j = 0; while (a[j] > 0) { a[j] = a[j] + 0.5; j++; } } return x.join() + '/' + y.join(); }
var g1 = [1, 2, 3, 4, 5, 0, 0, 'pad'], guard = [11, 12, 13, 14, 15, 16, 17, 18, 'g'], g2 = [1.5, 2.5, 3.5, 0, 0], guard2 = [21, 22, 23, 24, 'g'];
console.log('g', g(g1, g2, 6), guard.join(), guard2.join());
function w(x, y, n) { var s = 0; for (var k = 0; k < n; k++) { var a = (k & 1) ? x : y; for (var j = 0; a[j] > 0; j++) { s += a[j + 1] * 2; } } return s; }
console.log('w', w([1, 2, 3, 4, 5, 0, 0, 'pad'], [1.5, 2.5, 3.5, 0, 0], 6), w([9, 8, 7, 0, 0], [1, 2, 3, 4, 5, 0, 0, {}], 5));
function jn(rows, x, n) { var s = 0; for (var k = 0; k < n; k++) { var a = rows[k & 1]; if (k & 2) a = x; var j = 0; while (a[j] > 0) { s += a[j + 1]; a[j + 1] = a[j + 1] + 1; j++; } } return s + '/' + x.join(); }
console.log('jn', jn([[1.5, 2.5, 0, 0], [1, 2, 3, 0, 0, 'p']], [4, 5, 6, 7, 0, 0, 'p'], 8));
function th(n) { var s = 0; for (var k = 0; k < n; k++) { var a = (k & 1) ? this.x : this.y; var j = n; while (--j >= 0) { s += a[j]; } } return s; }
console.log('th', th.call({ x: [1, 2, 3, 4, 5, 6, 'p'], y: [1.5, 2.5, 3.5, 4.5, 5.5, 6.5] }, 6));
function c(r, w, n) { var s = 0; for (var k = 0; k < n; k++) { var i = 0; while (i < r.length) { s += r[i] * w[i & 1]; i += 1 + (k & 0); } } return s; }
function T(name, f) { try { console.log(name, f()); } catch (e) { console.log(name, 'threw', e.name); } }
var w = [3.5, 1];
T('plain', function () { return c(new Float64Array([1, 2, 3, 4]), w, 3); });
T('own', function () { var t = new Float64Array([1, 2, 3, 4]); Object.defineProperty(t, 'length', { value: 2 }); return c(t, w, 3) + ' ' + t.length; });
T('ownbig', function () { var t = new Float64Array([1, 2]); Object.defineProperty(t, 'length', { value: 4 }); return c(t, w, 3) + ' ' + t.length; });
T('ownget', function () { var t = new Float64Array([1, 2, 3, 4]), n = 0; Object.defineProperty(t, 'length', { get: function () { return ++n > 5 ? 0 : 3; } }); return c(t, w, 3) + ' ' + n; });
class F extends Float64Array { get length() { return 3; } }
T('sub', function () { return c(new F([1, 2, 3, 4]), w, 3); });
T('inherit', function () { return c(Object.create(new Float64Array([1, 2, 3, 4])), w, 3); });
T('offset', function () { return c(new Float64Array(new Float64Array([9, 1, 2, 3, 4, 9]).buffer, 8, 4), w, 3); });
T('empty', function () { return c(new Float64Array(0), w, 3) + ' ' + c([], w, 3) + ' ' + c(new Int32Array([5, 6]), w, 3) + ' ' + c('str', w, 3) + ' ' + c([1, 'a'], w, 3); });
T('weights', function () { var t = new Float64Array([1, 2, 3, 4]); return c([1, 2, 3], t, 3) + ' ' + c(t, t, 3); });
})();
(function () {
function f(x, y, n) {
  var s = 0;
  for (var k = 0; k < n + 0; k++) {
    var a = x;
    var t = a;
    s += a[k & 0];
    a = y;
    for (var i = 0; i < n + 0; i++) {
      s += t[i & 1];
      s += a[i & 1];
      t = a;
    }
  }
  return s;
}
var r = 0;
for (var q = 0; q < 50; q++) r += f([0.5, 1.5], [1, 2, 'q'], 20);
console.log(r);
console.log(f([0.5, 1.5], [1, 2, 'q'], 5), f([0.5, 1.5], [3, 4, {}], 7));
})();
(function () {
function sum(a, n) { var s = 0; for (var i = 0; i < n; i++) s += a[i]; return s; }
function r1(a, n) {
  var f = sum, t = f(a, 4);
  for (var o = 0; o < n; o++) {
    f = 7;
    if (o > 100) { f = sum; continue; }
    t += f(a, 4) + a[o & 3];
  }
  return t;
}
function r2(a, n) {
  var f = sum, t = 0;
  for (var o = 0; o < n; o++) {
    f = o;
    if (o > 100) { f = sum; continue; }
    t += f(a, 4) + a[o & 3];
  }
  return t;
}
function r3(a, n) {
  var f = sum, t = 0, g;
  for (var o = 0; o < n; o++) {
    g = o * 2;
    if (o > 100) { g = f; continue; }
    t += g(a, 4) + a[o & 3];
  }
  return t;
}
[r1, r2, r3].forEach(function (f, i) { try { show(i, f([1, 2, 3, 4], 5)); } catch (e) { show(i, 'threw', e.name); } });
})();
function forever() { for (;;) ; }
function lng(a, n) { var h = 0; for (var i = 0; i < n; i++) { h = (h * 31 + a[i & 7]) | 0; a[i & 7] = h & 255; } return h; }
function lngs(a, n) { var s = 0; for (var i = 0; i < n; i++) { if (i & 1) s = (s + lng(a, 9000)) | 0; else s = (s ^ lng(a, 9000)) | 0; } return s; }
show('slices', lngs([1, 2, 3, 4, 5, 6, 7, 8], 12));
function typeofs(a, n) { var s = 0; for (var i = 0; i < n; i++) { var v = a[i & 3]; if (typeof v === 'number') s += v; else if (typeof v === 'boolean') s += 100; else if (typeof v === 'object') s += 1000; } return s; }
show('typeof', typeofs([1.5, true, null, 2], 9), typeofs([{}, 'x', undefined, 1], 9), typeofs([1, 2, 3, 4], '8'));
// The sign of -0 counts when an own `length` is -0 too.
function lengths(list, a, n) { for (var i = 0; i < n; i++) { var o = list[i], x = i * -1; a[i] = 1 / (x + o.length); } return a.join(); }
var short = new Float64Array(2); Object.defineProperty(short, 'length', { value: -0 });
show('lengths', lengths([{ length: -0 }, [1], [1, 2]], [1, 2, 3], 3), lengths([short, [1], 'ab'], [1, 2, 3], 3));
// Conditional stores through different views of overlapping bytes. The last
// destination can miss after the first store, including inside a fuel slice.
(function () {
  function scatter(a, b, n, stride, seed) {
    var prev = seed;
    for (var i = 0; i < n; i++) {
      if ((i + seed) % 5 === 0) continue;
      var j = (i * stride + seed) & 15;
      a[j] = prev;
      prev = i - j;
      b[j] = (i % 11) - 5;
    }
    return prev;
  }
  function convert(a, src, n) {
    for (var i = 0; i < n; i++) {
      if ((i + 1) % 17 === 0) continue;
      a[(i * 3) & 15] = src[i];
    }
  }
  function alias(a, n) {
    for (var i = 0; i < n; i++) {
      var copy = a;
      a[i & 3] = copy[(i + 1) & 3] + 1;
    }
  }
  var buf = new ArrayBuffer(80), all = new Uint32Array(buf);
  var a = new Uint32Array(buf, 4, 16), b = new Int32Array(buf, 8, 16);
  var short = new Int32Array(buf, 8, 9);
  show('overlap', scatter(a, b, 75, 9, 2), all.join());
  show('short', scatter(a, short, 49, 3, -7), all.join());
  show('same', scatter(b, b, 45, 13, 7), all.join());
  var src = new Float64Array([-0, NaN, Infinity, -Infinity, 0.4, -4.5, 2147483648, -2147483649,
                             4294967295, 4294967297, -4294967297, 1e100, 9007199254740991, -5, 2, -1]);
  convert(a, src, 17);
  show('unsigned', all.join());
  convert(b, src, 17);
  show('signed', b.join());
  alias(a, 19);
  show('read', all.join());
})();
