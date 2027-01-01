// What only the engine itself still leads to: the strings of a tagged template, the prototype that a function was given, and `new.target` of a call that is about to be made.
// Each is made, let go by the program, and asked for again after a lot of others were made.
const litter = n => { let l = []; for (let i = 0; i < n; i++) l.push({ i, t: "t" + i, u: [i, i + 0.5] }); return l.length; };

// ---- templates: the same list each time, and nobody has it in between
const strings = (s, ...v) => s;
const place = x => strings`one ${x} two\n ${x} three \u00e9${x}`;
const other = x => strings`${x}\unicode${x}`;
const shown = s => JSON.stringify(s) + JSON.stringify(s.raw) + Object.isFrozen(s) + Object.isFrozen(s.raw) + s.length;
console.log(shown(place(1)), shown(other(1)));
for (let i = 0; i < 3; i++) { litter(300); console.log(shown(place(i)), shown(other(i)), place(1) === place(2), place(1) === other(1)); }
const seen = new WeakMap(); seen.set(place(0), "remembered"); litter(300); console.log(seen.get(place(5)), seen.has(other(5)));

// ---- prototypes of functions
function given(name) { const f = function () { return name; }; Object.setPrototypeOf(f, { ["is" + name]: "proto of " + name, call: Function.prototype.call, twice() { return this() + this(); } }); return f; }
const some = [given("a"), given("b"), given("c")];
litter(400);
console.log(some.map((f, i) => f["is" + "abc"[i]] + f.twice() + Object.keys(Object.getPrototypeOf(f)) + (f instanceof Function)).join());
class Base { static s = "static " + "of Base"; static who() { return this.name; } }
const heirs = []; for (let i = 0; i < 5; i++) heirs.push(class extends (class extends Base { static n = "n" + i; }) {});
litter(400);
console.log(heirs.map(c => c.n + c.s + c.who()).join());
const arrow = Object.setPrototypeOf(() => 1, Object.create({ deep: "deep " + litter(3) })); litter(300); console.log(arrow.deep);

// ---- new.target, where nobody else has the function any more
function Takes(a, b) { const l = litter(40), t = new.target; return { l, name: t && t.name, own: t && t.own, proto: t && t.prototype.p, a, b }; }
const fresh = k => { const f = { ["f" + k]: function () {} }["f" + k]; f.own = "own" + k; f.prototype = { p: "p" + k }; return f; };
for (let i = 0; i < 3; i++) console.log(JSON.stringify(Reflect.construct(Takes, [i, "b" + i], fresh(i))));
const Late = function (a = litter(60), ...rest) { return { a, rest, name: new.target.name, own: new.target.own }; };
for (let i = 0; i < 3; i++) console.log(JSON.stringify(Reflect.construct(Late, [], fresh(i))), JSON.stringify(Reflect.construct(Late.bind(null, undefined, i), ["x" + i], fresh(i + 5))));
const itself = k => { const f = function (a = litter(50)) { return { a, own: new.target.own, same: new.target.prototype.p }; }; f.own = "itself" + k; f.prototype = { p: "p" + k }; return f; };
for (let i = 0; i < 3; i++) console.log(JSON.stringify(new (itself(i))()), JSON.stringify(new (itself(i).bind(null, undefined))(1)));
// Those that are built in ask it for the prototype, some after they have run what belongs to the program.
const slow = { [Symbol.toPrimitive]() { litter(50); return "7"; } }, steps = { *[Symbol.iterator]() { litter(50); yield [{}, 1]; litter(50); } };
const fresh2 = name => { const f = fresh(name); f.prototype = Object.create(globalThis[name].prototype, { p: { value: "p" + name + litter(5) } }); return f; };
const kinds = [["Date", [slow]], ["Number", [slow]], ["String", [slow]], ["Array", [3]], ["Map", [steps]], ["WeakMap", [steps]], ["Uint8Array", [slow]], ["Float64Array", [[1, 2, 3]]], ["ArrayBuffer", [slow]], ["DataView", [new ArrayBuffer(8), slow]], ["RegExp", ["a+", "g"]], ["Error", ["m", { cause: 1 }]], ["AggregateError", [[1], "m"]], ["Promise", [() => litter(50)]], ["Object", []], ["Boolean", [1]]];
for (const [name, args] of kinds) {
  const r = Reflect.construct(globalThis[name], name === "DataView" ? [new ArrayBuffer(8), { valueOf() { litter(50); return 0; } }] : args, fresh2(name)); litter(100);
  console.log(name, r.p, Object.getPrototypeOf(r).p, r instanceof globalThis[name]);
}
const trapped = new Proxy(Takes, { construct(t, a, n) { litter(100); return Reflect.construct(t, a, n); }, get(t, k) { litter(20); return Reflect.get(t, k); } });
console.log(JSON.stringify(Reflect.construct(trapped, [1], fresh("trap"))), JSON.stringify(new trapped(2)));
// The same by way of `super`: the class is made on the spot, and once its constructor calls the one above it, nobody needs it any more but the object that is to come.
const above = {
  Date: i => class extends Date { constructor(x) { super(x); } get own() { return "date" + i; } }, Number: i => class extends Number { constructor(x) { super(x); } get own() { return "number" + i; } },
  String: i => class extends String { constructor(x) { super(x); } get own() { return "string" + i; } }, Uint8Array: i => class extends Uint8Array { constructor(x) { super(x); } get own() { return "bytes" + i; } },
  ArrayBuffer: i => class extends ArrayBuffer { constructor(x) { super(x); } get own() { return "buffer" + i; } }, RegExp: i => class extends RegExp { constructor(x) { super(x); } get own() { return "regexp" + i; } },
  Error: i => class extends Error { constructor(x) { super(x); } get own() { return "error" + i; } }, Array: i => class extends Array { constructor(x) { super(x, 1); } get own() { return "array" + i; } },
};
const slowly = { [Symbol.toPrimitive]() { litter(60); return "7"; }, toString() { litter(60); return "7"; } }, listed = { *[Symbol.iterator]() { for (let i = 0; i < 3; i++) { litter(40); yield [{ i }, i]; } } };
for (let round = 0; round < 3; round++) for (const name in above) { const r = new (above[name](round))(slowly); litter(60); console.log(name, r.own, r instanceof globalThis[name], String(r.length)); }
const mapOf = i => class extends Map { constructor(l) { super(l); } get own() { return "map" + i; } }, setOf = i => class extends Set { constructor(l) { super(l); } get own() { return "set" + i; } }, weakOf = i => class extends WeakMap { constructor(l) { super(l); } get own() { return "weak" + i; } };
for (let i = 0; i < 3; i++) { const r = [new (mapOf(i))(listed), new (setOf(i))(listed), new (weakOf(i))(listed)]; litter(60); console.log(r.map(x => x.own + x.size).join()); }
const promiseOf = i => class extends Promise { constructor(f) { super(f); } get own() { return "promise" + i; } }, plainOf = i => { class Up { constructor() { this.n = litter(60); this.name = new.target.name; this.of = new.target.of; } } return class Down extends Up { static of = "down" + i; constructor() { super(); } get own() { return "plain" + i; } }; };
for (let i = 0; i < 3; i++) { const r = new (promiseOf(i))(() => litter(60)), q = new (plainOf(i))(); litter(60); console.log(r.own, q.own, q.n, q.name, q.of, JSON.stringify(q)); }

// ---- the `prototype` of a function that was there from the start, made when somebody asks for it
function Early() { this.x = 1; } function Other() {} async function* gen() { yield 1; }
Early.prototype.mark = "of Early"; void Other.prototype; litter(400);
console.log(Early.prototype.mark, Early.prototype.constructor === Early, Other.prototype.constructor === Other, Object.getOwnPropertyNames(Other.prototype).join(), new Early().mark, new Other() instanceof Other);

// ---- classes that compiled code knows: the prototype and the object with the static methods are made when somebody first asks, and only the engine has them
class Point { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } get twice() { return this.x * 2; } static of(x) { return new Point(x, x + 1); } static zero() { return Point.of(0); } }
class Deep extends Point { constructor(x) { super(x, 1); this.z = 3; } sum() { return super.sum() + this.z; } static made() { return new Deep(5); } }
const names = c => Reflect.ownKeys(c).map(String).join(), up = o => Object.getPrototypeOf(o), some2 = [Point, Deep];
let total = 0; for (let i = 0; i < 100; i++) total += Point.of(i).sum() + new Deep(i).sum(); console.log(total);
function ask(i) { const c = some2[i & 1], o = i & 1 ? new Deep(i) : new Point(i, i); return [names(up(o)), names(c), up(o) === c.prototype, up(up(o)) === Object.prototype, typeof c[i & 1 ? "ma" + "de" : "o" + "f"], up(o).constructor === c, up(c) === (i & 1 ? Point : Function.prototype)].join(" "); }
for (let i = 0; i < 6; i++) { console.log(ask(i)); litter(300); }
function mark(i) { up(some2[i] === Deep ? new Deep(1) : new Point(1, 2))["mark" + i] = { deep: "mark" + i }; some2[i]["stat" + i] = { deep: "static" + i }; }
mark(0); mark(1); for (let i = 0; i < 3; i++) { litter(400); const d = new Deep(i); console.log(d.mark0.deep, d.mark1.deep, new Point(1, 2).mark0.deep, Deep.stat0.deep, Deep.stat1.deep, d.sum(), d.twice, Deep.made().sum(), Point.zero().sum()); }

// ---- an object as a name: it is asked twice, and nobody else has it
const odd = i => ({ name: "odd" + i, toString() { litter(60); return {}; }, valueOf() { litter(20); return this.name + "!"; } }), table = {};
for (let i = 0; i < 4; i++) { table[odd(i)] = i; litter(50); }
console.log(JSON.stringify(table), odd(2) in table, table[odd(3)], Object.hasOwn(table, odd(1)), Reflect.get(table, odd(0)), delete table[odd(1)], Object.keys(table).join(), { [odd(7)]: 7 }["odd7!"], Reflect.has(table, odd(5)));
Object.defineProperty(table, odd(8), { value: { v: 8 }, enumerable: true }); console.log(table["odd8!"].v, Reflect.defineProperty(table, odd(9), { value: 9 }), Object.getOwnPropertyDescriptor(table, odd(9)).value);
