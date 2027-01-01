// Arrays that also have negative places, as searches along diagonals have: the others stay ordinary elements.
function walk(n, make) {
  const best = [make(0)]; let sum = 0;
  for (let e = 1; e < n; e++) for (let d = -e; d <= e; d += 2) {
    const less = best[d - 1], more = best[d + 1];
    if (less) best[d - 1] = undefined;
    if (!less && !more) { best[d] = undefined; continue }
    const from = !less || (more && less.at < more.at) ? more : less;
    best[d] = { at: from.at + (d & 1 ? 1 : 2), last: from }; sum += best[d].at;
  }
  return sum + ":" + best.length + ":" + Object.keys(best).length;
}
console.log(walk(60, x => ({ at: x, last: null })));
function put(a, i, x) { "use strict"; a[i] = x; return a[i] }
const show = a => JSON.stringify(a) + " " + a.length + " " + Object.keys(a).join();
const a = [1, 2, 3]; put(a, -1, "m"); for (let i = 0; i < 6; i++) put(a, i, i * 10); put(a, 9, "far"); put(a, 7, "gap"); console.log(show(a), 8 in a, a[-1]);
const h = [1, , 3]; put(h, -2, 0); put(h, 1, "filled"); console.log(show(h));
const tries = (what, f) => { try { console.log(what, f()) } catch (e) { console.log(what, e instanceof TypeError, e.message.slice(0, 20).length > 0) } };
const cold = [1, 2, 3]; cold[-1] = 0; Object.freeze(cold);
for (let i = -2; i < 5; i++) tries("frozen " + i, () => put(cold, i, 9)); console.log(show(cold));
const shut = [1, 2, 3]; shut[-1] = 0; Object.seal(shut);
for (let i = -2; i < 5; i++) tries("sealed " + i, () => put(shut, i, 9)); console.log(show(shut));
const firm = [1, 2, 3]; firm[-1] = 0; Object.preventExtensions(firm); delete firm[1];
for (let i = -2; i < 5; i++) tries("no more " + i, () => put(firm, i, 9)); console.log(show(firm));
const odd = [1, 2, 3, 4]; odd[-1] = 0; let log = [];
Object.defineProperty(odd, 1, { get() { return "got" }, set(x) { log.push(x) }, configurable: true, enumerable: true });
Object.defineProperty(odd, 2, { value: "fixed", writable: false, enumerable: true });
for (let i = -1; i < 6; i++) tries("odd " + i, () => put(odd, i, i + 100)); console.log(show(odd), log.join());
const len = [1, 2]; len[-1] = 0; Object.defineProperty(len, "length", { writable: false });
for (let i = 0; i < 4; i++) tries("length " + i, () => put(len, i, 7)); console.log(show(len));
const under = [1, , 3]; under[-1] = 0; Object.setPrototypeOf(under, { set 1(x) { log.push("below " + x) }, get 1() { return "from below" } });
tries("below", () => put(under, 1, 5)); tries("below", () => put(under, 0, 5)); console.log(log.join(), under[0]);
const other = [0]; other[-1] = 1; put(other, 0.5, "half"); put(other, 4294967295, "big"); put(other, -0, "zero"); put(other, 1, other.length); console.log(Object.keys(other).join(), other[0], other[1]);
