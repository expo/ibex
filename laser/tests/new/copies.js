// Copies of arrays and objects, and what is frozen.
const out = [], show = x => { out.push(JSON.stringify(x) + " " + (Array.isArray(x) ? x.length : "")); return x };
const objs = n => { const l = []; for (let i = 0; i < n; i++) l.push({ id: i, name: "n" + i }); return l };
const spread = a => [...a];
for (const n of [0, 1, 2, 3, 7, 8, 33]) { const a = objs(n), b = spread(a); b.push({ id: -1, name: "x" }); out.push(a.length, b.length, a.every((x, i) => x === b[i])); const f = Object.freeze(objs(n)), g = spread(f); g.push(f[0]); out.push(Object.isFrozen(f), Object.isFrozen(g), g.length, f.every((x, i) => x === g[i])) }
const nums = n => { const l = []; for (let i = 0; i < n; i++) l.push(i * 3 - 5); return l }, spreadN = a => [...a, 1];
show(spreadN(nums(9))); show(spreadN(Object.freeze(nums(9)))); show(spreadN([1.5, 2, NaN])); show(spreadN([1, , 3])); show(spreadN(Object.freeze([1, , 3]))); out.push(1 in spreadN([1, , 3]), spreadN([1, , 3])[1]);
show(spread(["a", 1, null, undefined, { a: 1 }, [2]])); show(spread([true, false])); show(spread([, ,])); out.push(0 in spread([, ,]));
const mixed = objs(5); mixed[2] = null; show(spread(mixed)); mixed[3] = { other: 1 }; show(spread(mixed)); mixed[4] = 7; show(spread(mixed)); mixed.length = 9; show(spread(mixed)); mixed.tag = "t"; show(spread(mixed)); out.push(spread(mixed).tag);
class Secret { #x = 1; open = 2; #hid() { return this.#x } inc() { this.#x++; return this.#hid() } static is(o) { return #x in o } }
const s = Object.freeze(new Secret()); out.push(s.inc(), s.inc(), Secret.is(s), Object.isFrozen(s)); try { s.open = 3; out.push("no") } catch (e) { out.push(e instanceof TypeError) }
const big = {}; for (let i = 0; i < 40; i++) big["k" + i] = i; Object.defineProperty(big, "acc", { get() { return 42 }, set(x) { out.push("set " + x) }, enumerable: true, configurable: true }); Object.defineProperty(big, "hid", { value: 1, enumerable: false }); delete big.k7;
const sym = Symbol("s"); big[sym] = "sym"; Object.freeze(big); big.acc = 5; try { big.k3 = 1; out.push("no") } catch (e) { out.push(e instanceof TypeError) } try { delete big.k3; out.push("no") } catch (e) { out.push(e instanceof TypeError) } try { big.neu = 1; out.push("no") } catch (e) { out.push(e instanceof TypeError) }
const copy = { ...big }; copy.k3 = 9; copy.neu = 1; delete copy.k4; out.push(copy.acc, copy[sym], copy.hid, Object.keys(copy).length, Object.isFrozen(big), Object.isFrozen(copy), big.k3);
for (const k of ["k1", "acc", "hid", sym]) { const d = Object.getOwnPropertyDescriptor(big, k); out.push([d.value, d.writable, d.enumerable, d.configurable, typeof d.get].join()) }
const sealed = Object.seal({ a: 1, b: 2 }); sealed.a = 5; try { delete sealed.a; out.push("no") } catch (e) { out.push(e instanceof TypeError) } out.push(sealed.a, Object.isSealed(sealed), Object.isFrozen(sealed));
let state = { items: Object.freeze(objs(30).map(Object.freeze)), n: 0 };
for (let i = 0; i < 60; i++) { const items = [...state.items]; items[i % 30] = Object.freeze({ ...items[i % 30], id: i * 100 }); state = Object.freeze({ ...state, items: Object.freeze(items), n: state.n + 1 }) }
out.push(state.n, state.items.reduce((a, x) => a + x.id, 0), Object.isFrozen(state.items[3]));
console.log(out.join("\n"));
