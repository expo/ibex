//! What compact code keeps in plain C variables: numbers of loops and functions, places of iterators, typed arrays.
use super::compact_calls::large;
use super::in_op::check_parity;
use super::*;

fn emitted(src: &str) -> String {
    ibex_aot::emit_c_module(&compile_js(src)).unwrap()
}

/// @ref LLP 0024#2411-loops-over-plain-numbers — functions that only compute run on plain numbers, also inside their callers:
/// the same results, errors, traces and fuel for any argument, with builtins read into variables and parts of an index.
#[test]
fn aot_compact_loops_run_functions_on_numbers_ubsan() {
    assert!(emitted(&large("function side(a, b, c, d) { const l = (a - c) * d, r = (b - d) * c; return l - r; }")).contains("static LTry W0"), "a numeric function has no copy");
    let src = large(r##"
const out = [], show = v => Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
const pow = Math.pow, floor = Math.floor, { max, abs: size } = Math, whole = Array.isArray; let hypot = Math.hypot, changing = Math.sqrt;
function dist(ax, ay, bx, by) { return pow(ax - bx, 2) + pow(ay - by, 2); }
function side(ax, ay, bx, by, cx, cy) { const l = (ay - cy) * (bx - cx), r = (ax - cx) * (by - cy), d = l - r, s = size(l + r); if (size(d) >= 1e-15 * s) return d; return -far(ax, ay, bx, by, cx, cy, s); }
function far(ax, ay, bx, by, cx, cy, s) { if (s === 13) throw new Error("far"); return ax + ay - bx + by * cx - cy + s; }
function bits(a, b) { let h = a | 0; h = Math.imul(h ^ b, 16777619) >>> 0; h ^= h >>> 15; return (h << 3 | h >>> 29) + (b & 255); }
function many(a, b, c, d) { const p = a * b - c * d, q = a / (b + 1) + c % 7, r = max(p, q, d), s = floor(p / 3) + floor(-q); return p * r - q * s + (a - b) * (c - d) + (p + q) / (r + 1.5) - (s * 2 - a) * 0.25; }
function deep(n, x) { return n <= 0 ? x : deep(n - 1, x * 0.5 + n) - deep(n - 2, x + 1); }
function grid(rows, cols, step, from) { const cells = new Array(rows * cols).fill(0); for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) cells[i * cols + j * step + from] = i - j; let s = ""; for (let i = 0; i < rows; i++) for (let j = 0; j < cols; j++) s += cells[(i * cols + j) * step + from] + ","; return s; }
function big(list, k) { let s = 0; for (let i = 0; i < 4; i++) { const v = list[i * k]; s += v === undefined ? 1 : v; } return s; }
function ask(v) { return whole(v) ? v.length : changing(v); }
const values = [0, -0, 1, -2.5, 3, NaN, Infinity, 268435455, 2 ** 40, -2147483648, "3", "x", undefined, null, true, { valueOf() { return 4; } }, [5]];
for (const a of values) for (const b of values) out.push(show(dist(a, b, 1, 2)), show(side(a, b, 1, 2, 3.5, 4)), show(bits(a, b)), show(many(a, b, 2, 0.5)), show(many(3, a, b, a)));
for (const v of [5n, Symbol("s")]) for (const f of [dist, side, bits, many]) { try { out.push(show(f(v, 1, 2, 3, 4, 5))); } catch (e) { out.push(e.name); } }
try { side(0, 0, 0, 13, -1, 0); side(NaN, 13, 0, 0, 0, 0); } catch (e) { out.push(e.message); }
out.push(deep(9, 1), deep(6, 0.5), deep("4", 2), grid(4, 5, 1, 0), grid(3, 4, -1, 11), grid(3, 3, 0, 1), big([1, 2, 3, 4, 5, 6, 7], 2), big([1.5, 2], 1), big([7], 1073741824), big([7, 8], -1), big([7, 8], 0));
out.push(ask([1, 2]), ask(16)); changing = v => v + "!"; out.push(ask(16)); changing = Math.cbrt; out.push(ask(27), hypot(3, 4));
const own = { sqrt(x) { try { return x + 1; } finally { out.push(typeof x); } }, max(a, b) { try { return a + "/" + b; } finally { out.push(b); } } };
function reach(m, p) { return m.sqrt(p.x * p.x + p.y * p.y) + m.max(p.x * p.x, p.y / 2); } for (const m of [Math, own]) for (const p of [{ x: 3, y: 4 }, { x: 0.5, y: 0.25 }]) out.push(reach(m, p));
let s = 0; for (let i = 0; i < 300; i++) s += dist(i, i * 0.5, 3, i & 7) + many(i, 2, i % 5, 0.5) + side(i, 1, 2, i, 3, 4); out.push(s);
print(out.join("|"));
"##);
    check_parity("compact_numbers", &src);
}

/// @ref LLP 0024#2411-loops-over-plain-numbers — the compiler guesses kinds of typed arrays; a wrong guess, a short
/// or a detached buffer changes no result.
#[test]
fn aot_compact_loops_read_typed_arrays_ubsan() {
    let src = large(r##"
const out = [], show = v => Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
const kinds = [Uint8Array, Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
class Grid {
    constructor(n) {
        this.byte = new Uint8Array(n); this.tiny = new Int8Array(n); this.tight = new Uint8ClampedArray(n); this.half = new Int16Array(n); this.wide = new Uint16Array(n);
        this.next = new Int32Array(n).fill(-1); this.ids = new Uint32Array(n); this.near = new Float32Array(n); this.at = new Float64Array(n * 2); this.part = this.ids.subarray(1, n - 1);
    }
    fill(seed) {
        const { byte, tiny, tight, half, wide, next, ids, near, at } = this;
        for (let i = 0; i < ids.length; i++) {
            seed = Math.imul(seed, 48271) + 11 | 0;
            byte[i] = seed; tiny[i] = seed; tight[i] = seed / 1e6; half[i] = seed; wide[i] = seed; next[i] = seed >> 3; ids[i] = seed; near[i] = seed / 3; at[2 * i] = seed / 7; at[2 * i + 1] = -seed;
        }
        return seed;
    }
    whole() { const { byte, tiny, tight, half, wide, next, ids } = this; let s = 0; for (let i = 0; i < byte.length; i++) s = (s * 3 + byte[i] - tiny[i] + tight[i] - half[i] + wide[i] - next[i] % 1000 + ids[i] % 1000) % 65521; return s; }
    broken() { const { near, at } = this; let s = 0; for (let i = 0; i < near.length; i++) s += near[i] * 0.5 - at[2 * i] + at[i * 2 + 1] / 3; return s; }
    walk(i) { const { next, ids } = this; let last = i, n = 0; while (n++ < 50) { const e = ids[i % 40] % 40; if (next[e] === 7) break; last = i; i = e + n; } return last; }
    odd() { const { near, at } = this; new Uint8Array(at.buffer).fill(255, 0, 32); for (let i = 0; i < 4; i++) near[i] = at[i + 4] = at[i]; return [near, at].map(l => new Uint8Array(l.buffer, 0, 64).join()); }
    link(a, b) { this.next[a] = b; if (b !== -1) this.next[b] = a; return this.next[a]; }
}
function total(list, to) { let s = 0; for (let i = 0; i < to; i++) s += list[i]; return s; }
function put(list, v) { for (let i = 0; i < 5; i++) list[i] = v; return Array.from(list, show).join(); }
function first(list, x) { let c = -1; for (let i = 0; i < list.length; i++) { if (list[i] === x) return i; c = list[i]; } return c; }
const grid = new Grid(40);
out.push(grid.fill(12345), grid.whole(), grid.broken(), grid.walk(3), grid.link(2, 5), grid.link(5, -1), grid.part.length, first(grid.ids, grid.ids[7]), first(grid.next, 0.5));
for (const name of ["byte", "tiny", "tight", "half", "wide", "next", "ids", "near", "at", "part"]) out.push(name, total(grid[name], grid[name].length), show(total(grid[name], grid[name].length + 1)));
for (const T of kinds) for (const v of [0, -0, 1, -1, 1.5, 2.5, -1.5, 255, 256, 300.7, 65535, 2147483648, -2147483649, 4294967301, 1e20, NaN, Infinity, "7", null, undefined, true, { valueOf() { return 9; } }]) out.push(put(new T(4), v));
out.push(grid.odd());
// Another kind than the names had before.
const lists = [[1, 2, 3], [1.5, 2.5], [1, , "x"], ["a", "b"], [], new Float64Array([1.5, -0]), new Uint8Array([1, 2, 255]), new Int32Array([-5, 5]), new Uint32Array([4294967295, 5]), "text", { length: 2, 0: 1, 1: 2 }, new Array(5), -1];
for (const list of lists) for (const name of ["ids", "next", "at", "byte"]) {
    const other = new Grid(4); other.fill(7); other[name] = list;
    for (const run of [() => other.whole(), () => other.broken(), () => other.walk(1), () => other.link(1, 2), () => show(total(other[name], 3)), () => show(first(other[name], 5))]) { let v; try { v = run(); } catch (e) { v = e.name; } out.push(v); }
}
// Buffers that go away or change their length.
const taken = new Grid(6); taken.fill(3);
if (ArrayBuffer.prototype.transfer) { taken.ids.buffer.transfer(); out.push(show(total(taken.ids, 3)), taken.ids.length, taken.whole(), first(taken.ids, 1), taken.link(1, 2)); try { put(taken.ids, 5); } catch (e) { out.push(e.name); } }
try { const buffer = new ArrayBuffer(16, { maxByteLength: 64 }), other = new Grid(4); other.ids = new Uint32Array(buffer); other.fill(5); out.push(total(other.ids, 9)); buffer.resize(32); other.fill(6); out.push(total(other.ids, 8), other.ids.length); buffer.resize(4); out.push(show(total(other.ids, 2)), other.ids.length); } catch (e) { out.push(e.name); }
const shared = new Float64Array(4), view = new Uint8Array(shared.buffer);
function mix(a, b) { let s = 0; for (let i = 0; i < a.length; i++) { a[i] = i + 0.5; s += b[i * 8 + 6]; b[i * 8] = 1; s += a[i]; } return s; }
out.push(mix(shared, view), shared.join());
print(out.join("|"));
"##);
    assert!(emitted(&src).contains("((LFloat *)p"), "the kind of a typed array is not known");
    check_parity("compact_views", &src);
}

/// @ref LLP 0024#2411-loops-over-plain-numbers — a call in a loop can replace a typed array, detach its buffer or resize it.
/// A store can give an array another length.
#[test]
fn aot_compact_loops_look_again_after_calls_ubsan() {
    check_parity("compact_held", &large(r##"
const out = [];
class Store {
    constructor(n, buffer) { this.ids = buffer ? new Uint32Array(buffer) : new Uint32Array(n).fill(3); this.at = new Float64Array(n).fill(0.5); this.n = n; }
    run(at, act) { const { ids } = this; let s = 0; for (let i = 0; i < this.n; i++) { if (i === at) act(this); const v = ids[i]; s += v === undefined ? 1000 : v; if (i > 2) ids[i - 1] = i; } return s; }
    twice(at, act) { let s = 0; for (let i = 0; i < this.n; i++) { if (i === at) act(this); s += this.ids[i] * this.at[i]; this.at[i] = s; } return s; }
}
const acts = [() => {}, o => o.ids.buffer.transfer?.(), o => o.at.buffer.transfer?.(), o => { o.ids = new Uint32Array(4).fill(7); }, o => { o.ids = [1, 2, 3, 4, 5, 6, 7, 8, 9]; }, o => { o.ids = new Float32Array(12).fill(1.5); }, o => { o.at = undefined; },
    o => { o.ids.extra = 1; }, () => { let k = []; for (let i = 0; i < 3000; i++) k.push({ i }); return k.length; }, o => Object.freeze(o), o => { o.n = 5; }];
for (const act of acts) for (const at of [0, 1, 4, 7, 9]) for (const name of ["run", "twice"]) { const o = new Store(9); let v; try { v = o[name](at, act); } catch (e) { v = e.name + e.message; } out.push(v, o.ids.length, o.at && o.at[3]); }
for (const [size, at] of [[4, 2], [16, 4], [64, 5], [0, 1]]) { let v; try { const b = new ArrayBuffer(36, { maxByteLength: 64 }), o = new Store(9, b); v = [o.run(at, () => b.resize(size)), o.ids.length, o.twice(9, () => {})].join(); } catch (e) { v = e.name; } out.push(v); }
function cut(a, b) { let s = ""; for (let i = 0; i < 5; i++) { s += a[2] + "," + a.length + ";"; b.length = 2; s += a[2] + "," + a.length + ";"; b.push(i, i); } return s; }
for (const make of [() => [1, 2, 3, 4], () => [1.5, 2.5, 3.5], () => ["a", , "c"]]) { const a = make(); out.push(cut(a, a), cut(make(), make())); }
print(out.join("|"));
"##));
}

/// @ref LLP 0024#2411-loops-over-plain-numbers — characters of texts in loops, and the search eight bytes at a time.
#[test]
fn aot_compact_loops_read_texts_ubsan() {
    let src = large(r##"
const out = [];
function scan(text) { let n = 0, s = ""; for (let i = 0; i < text.length; i++) { const c = text[i]; if (c === "a") n++; else if (c === "\u00e9" || c === "\u4e2d") n += 100; s = c + s.slice(0, 3); } return n + s; }
function codes(text, list) { let h = 0; for (let i = 0; i < text.length + 2; i++) { const c = text.charCodeAt(i); h = h * 31 + (c === c ? c : 7) | 0; if (i < list.length) h ^= list[i]; } return h; }
function items(list) { let s = ""; for (let i = 0; i <= list.length; i++) s += list[i]; return s; }
for (const text of ["", "a", "banana", "caf\u00e9 a", "\u4e2d a \u6587", "ab".repeat(50), "a" + "bc".repeat(9)]) out.push(scan(text), codes(text, [1, 2, 3]), codes(text, new Uint8Array([9, 8])), items(text), items([text, text]), items(new String(text)));
const alphabet = ["a", "b", "\u0000", "\u0001", "\u007f", "\u0080", "\u0081", "\u00ff"];
for (let n = 0; n < 28; n++) for (const needle of ["ab", "\u0001\u0000", "\u0080\u0001", "\u00ff", "aab", "needle at any place"]) {
    let text = ""; for (let i = 0; i < n; i++) text += alphabet[i * 5 % 8]; const all = text + needle + text.slice(0, n % 7);
    out.push([all.indexOf(needle), text.indexOf(needle), all.includes(needle), all.indexOf(needle, n), all.indexOf(needle, n + 1), all.lastIndexOf(needle), all.split(needle).length, all.startsWith(needle), all.endsWith(needle)].join(""));
}
out.push("abc".indexOf(""), "abc".indexOf("", 9), "".indexOf("a"), "ab".indexOf("abc"), "x\u4e2d".indexOf("\u4e2d"), "xx\u4e2dx".indexOf("x", 2), "a,b,,c".split(",").join(";"), "aXbX".replaceAll("X", "$&-"));
print(out.join("|"));
"##);
    check_parity("compact_texts", &src);
}

/// @ref LLP 0024#247-numbers-and-elements — a loop keeps the place of its iterator in C variables until the next call,
/// and sees everything that changes the collection in between.
#[test]
fn aot_compact_loops_keep_places_of_iterators_ubsan() {
    let src = large(r##"
const out = [];
function each(list, act) { let s = ""; for (const x of list) { s += x + ","; act(x); } return s; }
function pairs(map, act) { let s = ""; for (const [k, v] of map) { s += k + "=" + v + ","; act(k, v); } return s; }
function nested(a, b) { let n = 0; for (const x of a) for (const y of b) { if (y === 3) continue; if (x === y) break; n = n * 3 + x + y | 0; } return n; }
function inner(list) { const it = list[Symbol.iterator](); let s = ""; for (const x of it) { s += x; const n = it.next(); s += n.done ? "!" : ":" + n.value; } return s + it.next().done; }
function caught(list, at) { let s = ""; for (const x of list) { try { if (x === at) throw new Error("e" + x); s += x; } catch (e) { s += e.message; } finally { s += "."; } } return s; }
let turn = 0; const once = f => { turn = 0; return x => { if (turn++ < 3) f(x); }; };
const made = () => [[1, 2, 3, 4, 5], [1.5, 2, 3.5], [1, , 3], ["a", "b"], new Uint8Array([1, 2, 3]), "a\u00e9\u4e2d\u{1f600}z", new Set([1, 2, 3, 4]), new Map([[1, 2], [3, 4]]).keys(), new Map([[1, 2], [3, 4]]).values(), [7, 8].entries(), [].values()];
for (let k = 0; k < 11; k++) out.push(each(made()[k], () => {}), inner(made()[k]), caught(made()[k], 3));
for (const change of [a => a.push(9), a => a.pop(), a => a.shift(), a => a.unshift(0), a => a.splice(1, 1), a => { a.length = 2; }, a => { a[2] = "s"; }, a => { a[9] = 1; }, a => a.reverse(), a => { a[1] = 2.5; }]) { const a = [1, 2, 3, 4], b = [1.5, 2.5, 3.5]; out.push(each(a, once(() => change(a))), a.length, each(b, once(() => change(b)))); }
for (const change of [s => s.add(50 + turn), s => s.delete(2), s => s.delete(1), s => s.clear(), (s, x) => { s.delete(x); s.add(x); }, s => { s.clear(); s.add(7); }, s => { for (let i = 0; i < 40; i++) s.add(i); }]) {
    const s = new Set([1, 2, 3, 4]), m = new Map([[1, "a"], [2, "b"], [3, "c"]]);
    out.push(each(s, once(x => change(s, x))), s.size, pairs(m, once(k => { if (m.add) change(m, k); else change({ add: v => m.set(v, "n" + v), delete: v => m.delete(v), clear: () => m.clear() }, k); })), m.size);
}
const holes = new Set(Array.from({ length: 300 }, (_, i) => i)); for (let i = 0; i < 290; i++) if (i % 97) holes.delete(i);
out.push(each(holes, () => {}), nested([1, 2, 3, 4], new Set([4, 3, 2, 1])), nested(new Set([5, 6]), [1.5, 3, 5]));
const map = new Map([[1, 10], [2, 20]]); let sum = 0; for (const v of map.values()) { sum += v; map.set(1, 100); map.set(2, 200); } out.push(sum);
const own = [1, 2, 3]; own[Symbol.iterator] = function* () { yield 8; yield 9; }; out.push(each(own, () => {}));
print(out.join("|"));
"##);
    assert!(emitted(&src).contains("ln_step("), "the place of an iterator is not kept");
    check_parity("compact_steps", &src);
}

/// @ref LLP 0024#242-property-access — small numbers as keys of objects, maps and sets, next to
/// other keys, after deletes and in collections of any size.
#[test]
fn aot_compact_loops_find_number_keys_ubsan() {
    let src = large(r##"
const out = [];
function get(o, k) { return o[k]; } function set(o, k, v) { o[k] = v; return o[k]; } function has(o, k) { return k in o; } function del(o, k) { return delete o[k]; }
const keys = [0, 1, 2, 7, 100, 65536, 268435455, 268435456, 4294967294, 4294967295, 2 ** 40, -1, -7, 0.5, 1.5, -0, NaN, "0", "1", "01", "-1", "x"];
for (const make of [() => ({}), () => ({ a: 1, 1: "one" }), () => Object.create({ 7: "up", 1: "p" }), () => { const o = {}; for (let i = 0; i < 40; i++) o[i * 3] = i; return o; }, () => { const o = { t: 0.5 }; for (let i = 0; i < 2000; i++) o["k" + i] = i; return o; }, () => Object.freeze({ 1: 1 }), () => [5, 6, 7]]) {
    const o = make(); let s = "";
    for (const k of keys) { let v; try { v = set(o, k, k + 0.5); } catch (e) { v = e.name; } s += [get(o, k), has(o, k), v] + ";"; }
    for (const k of keys) { let v; try { v = del(o, k); } catch (e) { v = e.name; } s += [v, get(o, k), has(o, k)] + ";"; }
    out.push(s, Object.keys(o).slice(0, 12).join());
}
const count = {}; for (let i = 0; i < 3000; i++) { const k = i * 7919 % 101; count[k] = (count[k] || 0) + 1; } out.push(Object.keys(count).length, count[0], count[100], count[101]);
const boxed = {}; for (let i = 0; i < 50; i++) boxed[i] = i / 2; for (let i = 0; i < 50; i++) if (i % 3) delete boxed[i]; out.push(Object.entries(boxed).join());
const up = Object.create(null); up[3] = 1; const low = Object.create(up); out.push(get(low, 3), has(low, 3), has(low, 4)); up[4] = 2; out.push(get(low, 4), has(low, 4)); Object.defineProperty(up, 5, { get() { return this === low; } }); out.push(get(low, 5));
function look(c, k) { return c.has(k); } function find(m, k) { return m.get(k); } function take(c, k) { return c.delete(k); } function put(c, k, i) { if (c.set) c.set(k, i); else c.add(k); return c.size; }
for (const make of [() => new Map(), () => new Set()]) for (const n of [0, 3, 40]) for (const odd of [undefined, 1.5, "t"]) {
    const c = make(), seen = () => { let s = ""; for (const k of keys) s += look(c, k) ? "+" + (c.get ? find(c, k) : "") : "-"; return s; };
    for (let i = 0; i < n; i++) put(c, n === 3 ? 2 - i : i, i); if (odd !== undefined) put(c, odd, "odd");
    out.push(seen()); for (let i = 0; i < keys.length; i++) out.push(put(c, keys[i], i)); out.push(seen());
    for (let i = 0; i < keys.length; i += 2) out.push(take(c, keys[i]), take(c, keys[i])); out.push(seen()); for (const k of keys) put(c, k, "again"); out.push(seen(), [...c.keys()].slice(0, 30).join());
}
for (const n of [5, 40, 1000]) { const m = new Map(); for (let i = 0; i < n; i++) m.set(i, i); for (let i = 0; i < n; i++) m.set("k" + i, i); for (let i = 1; i < n - 1; i++) m.delete(i); let k = 0; for (let i = 0; i < n; i++) k += m.has("k" + i) + m.has(i); out.push(k, m.size); }
print(out.join("|"));
"##);
    check_parity("compact_keys", &src);
}

/// @ref LLP 0024#247-numbers-and-elements — comparisons of boxed numbers and short strings need no call that can collect,
/// and a sum without a box compares, moves and stores like any other number.
#[test]
fn aot_compact_loops_compare_ubsan() {
    let src = large(r##"
const out = [];
const values = [0, -0, 1, -1.5, 1.5, NaN, Infinity, 2 ** 40, 268435456, "", "a", "ab", "abc", "b", "1", "10", "9", "é", "\u4e2d", "a" + "b".repeat(40), "\u0000", null, undefined, true, 5n, { valueOf() { return 1.5; } }, { toString() { return "ab"; } }, [2]];
function less(a, b) { if (a < b) return 1; return 0; }
function most(a, b) { return a <= b; }
function more(a, b) { return !(a > b); }
function least(a, b) { let n = 0; while (a >= b) { if (++n > 2) break; } return n; }
function same(a, b) { return a === b ? "s" : a !== b ? "d" : "?"; }
function by(o, p) { return o.k < p.k && o.j >= p.j; }
for (const a of values) for (const b of values) out.push(less(a, b), most(a, b), more(a, b), least(a, b), same(a, b), by({ k: a, j: b }, { k: b, j: a }));
let text = "x"; for (let i = 0; i < 80; i++) text += "yz"; const other = "x" + "yz".repeat(79) + "yy";
out.push(less(text, other), less(other, text), less(text, text + "a"), least(text, other), same(text, other), same(other + "z", text + "z"));
for (const s of [Symbol("s")]) for (const f of [less, most, more, least]) { try { f(s, 1); } catch (e) { out.push(e.name); } }
const calls = []; const spy = n => ({ valueOf() { calls.push(n); return n; } });
out.push(less(spy(1), spy(2)), more(spy(3), spy(4)), calls.join());
let made = 0; class Box { constructor(v) { this.v = v; } get k() { made++; return this.v; } } let n = 0;
for (let i = 0; i < 40; i++) { const p = new Box(i * 0.5), q = new Box(i % 3 ? i : "7"); if (p.k < q.k) n++; if (p.k >= q.k) n += 100; }
out.push(n, made);
function sums(o, s, n) { let r = "", list = ["a", "b", "c", "d"]; for (let i = 0; i < n; i++) { s = s + o.v; r += (s === i ? "t" : "f") + (s !== i * 0.5 ? "T" : "F") + (s == i ? 1 : 0); list.push(s); if (list.pop() === s) list[i] = s; } return r + list.join(); }
for (const v of [0.5, 0.25, 1, "0", undefined]) out.push(sums({ v }, 0, 4), sums({ v }, 0.5, 4));
function tail(a, b, n) { for (let i = 0; i < n; i++) a[a.length - 1] += b[0]; return a.join(); } out.push(tail(["a", 1], [0.5], 3), tail(["a", 1], new Float64Array([0.1]), 3));
print(out.join("|"));
"##);
    check_parity("compact_order", &src);
}

/// @ref LLP 0024#242-property-access — a program that allocates little collects once, so that its methods stay in place;
/// methods replaced later are seen.
#[test]
fn aot_compact_loops_settle_young_methods_ubsan() {
    let src = large(r##"
const out = [];
class Shape { constructor(k) { this.k = k; } area(i) { return this.k * i; } get twice() { return this.k * 2; } }
class Square extends Shape { area(i) { return super.area(i) + 1; } name() { return "square"; } }
const list = [new Shape(2), new Square(3)];
function run(n) { let s = 0; for (let i = 0; i < n; i++) { const o = list[i & 1]; s = s + o.area(i) + o.twice | 0; } return s; }
out.push(run(6000));
Shape.prototype.area = function (i) { return -i; }; out.push(run(100));
Object.defineProperty(Shape.prototype, "twice", { get() { return 1000; } }); out.push(run(100), list[1].name());
Square.prototype.area = i => i; out.push(run(5000));
delete Square.prototype.area; out.push(run(100));
const make = tag => ({ __proto__: { say() { return tag; } } }); let text = ""; for (let i = 0; i < 40; i++) { const o = make("t" + i); for (let j = 0; j < 150; j++) if (o.say() !== "t" + i) text += "bad"; text += o.say().length; } out.push(text);
print(out.join("|"));
"##);
    check_parity("compact_settle", &src);
}
