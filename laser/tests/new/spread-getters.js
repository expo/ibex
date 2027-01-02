// Arrays whose elements are getters that change the array, wherever something goes over a whole array at once.
const log = [];
function make(at, what) {
  const a = [0, 11, 22, 33]; let hits = 0;
  Object.defineProperty(a, at, { configurable: true, enumerable: true, get() { hits++; what(a); return 99; } });
  return [a, () => hits];
}
const changes = {
  shorter: a => { a.length = 2; }, longer: a => { if (a.length < 7) a.push("new"); }, other: a => { Object.defineProperty(a, 3, { configurable: true, enumerable: true, value: "changed" }); }, gone: a => { delete a[3]; }, none: () => {},
  empty: a => { a.length = 0; }, behind: a => { a[2] = "early"; }
};
function f(...x) { return x.join("|"); }
function g() { return [].slice.call(arguments).join("|") + arguments.length; }
class C { constructor(...x) { this.x = x.join("|"); } }
class D extends C { constructor(...x) { super(...x, "d"); } }
const uses = {
  call: a => f(...a), mixed: a => f(1, ...a, 2, ...a), args: a => g(...a), literal: a => [...a, "end"].map(String).join("|"), made: a => new C(...a).x, sub: a => new D(...a).x,
  method: a => ({ m(...x) { return x.join("|"); } }).m(...a), apply: a => f.apply(null, a), reflect: a => Reflect.apply(f, null, a), construct: a => Reflect.construct(C, a).x,
  from: a => Array.from(a).map(String).join("|"), fromf: a => Array.from(a, x => x + "!").join("|"), taken: a => { const [x, y, ...z] = a; return [x, y, z.join("+"), z.length].join("|"); },
  of: a => { let s = ""; for (const x of a) s += x + "|"; return s; }, set: a => [...new Set(a)].join("|"), max: a => String(Math.max(...a)), min: a => String(Math.min.apply(null, a)),
  concat: a => [5].concat(a, 6).map(String).join("|"), slice: a => a.slice().map(String).join("|"), slice1: a => a.slice(1).map(String).join("|"), push: a => { const l = [7]; l.push(...a); return l.map(String).join("|"); },
  join: a => a.join("|"), map: a => a.map(x => x + "m").join("|"), reverse: a => { try { return a.toReversed().join("|"); } catch (e) { return e.name; } }, sorted: a => a.toSorted().join("|"),
  includes: a => String(a.includes(33)) + a.indexOf("early"), flat: a => [a, [1]].flat().map(String).join("|"), typed: a => new Float64Array(a).join("|"), typedSet: a => { const t = new Float64Array(9); t.set(a); return t.join("|"); },
  spliced: a => { try { return a.toSpliced(1, 1, "s").join("|"); } catch (e) { return e.name; } }, json: a => JSON.stringify(a), char: a => String.fromCharCode(...a).length + "", assign: a => JSON.stringify(Object.assign({}, a)), spreadObj: a => JSON.stringify({ ...a }),
  entries: a => JSON.stringify([...a.entries()]), values: a => [...a.values()].join("|"), keys: a => [...a.keys()].join("|"), gen: a => { function* q() { yield* a; } return [...q()].join("|"); }, withs: a => a.with(1, "w").join("|")
};
for (const u in uses) for (const c in changes) for (const at of [0, 1, 3]) {
  const [a, hits] = make(at, changes[c]); let r; try { r = uses[u](a); } catch (e) { r = e.name; }
  log.push(`${u} ${c} ${at}: ${r} ${hits()} ${a.length}`);
}
// Read-only elements, holes, elements of a prototype, and another way to go over an array.
const ro = Object.defineProperty([1, 2, , 4], 1, { value: "ro", writable: false }); log.push(f(...ro), [...ro].length, f.apply(null, ro));
const px = new Proxy([1, 2, 3], { get(t, k, r) { log.push("get " + String(k)); return Reflect.get(t, k, r); } }); log.push(f(...px), f.apply(null, px));
const own = [1, 2, 3]; own[Symbol.iterator] = function* () { yield "own"; }; log.push(f(...own), [...own].length, f.apply(null, own));
const [kid] = [Object.setPrototypeOf([1, , 3], { __proto__: Array.prototype, 1: "up" })]; log.push(f(...kid), f.apply(null, kid));
const late = [1, , 3]; Object.defineProperty(Array.prototype, 1, { configurable: true, get() { late.length = 2; return "proto"; } }); log.push(f(...late), late.length); delete Array.prototype[1];
const was = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { yield "all"; }; const r1 = f(...[1, 2]); Array.prototype[Symbol.iterator] = was; log.push(r1);
const it = Object.getPrototypeOf([][Symbol.iterator]()), nx = it.next; let nexts = 0; it.next = function () { nexts++; return nx.call(this); }; const r2 = f(...[1, 2]); it.next = nx; log.push(r2, nexts);
// Once one of them throws, nobody asks the next one.
const asks = (name, bad) => ({ get [Symbol.iterator]() { log.push("asked " + name); return function* () { yield name; if (bad) throw new Error(name); yield 2; }; } });
const thrower = Object.defineProperty([1, 2], 1, { get() { log.push("got"); throw new Error("element"); } });
for (const go of [() => f(...asks("a", true), ...asks("b")), () => f(...asks("c"), ...asks("d", true), ...asks("e")), () => f(...thrower, ...asks("g")), () => new C(...asks("h", true), ...asks("i")), () => [...thrower, ...asks("j")], () => [].concat(...asks("k", true), ...asks("l")), () => f(...5, ...asks("m")), () => Math.max(...thrower), () => String.fromCharCode(...thrower), () => [0].push(...thrower)])
  try { log.push(String(go())); } catch (e) { log.push(e.message.slice(0, 12)); }
console.log(log.join("\n"));
