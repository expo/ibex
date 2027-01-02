// `...rest` that is only handed on, with arguments that are always the same, and what others may do with it.
const poly = (name, find) => (flags, o, ...rest) => flags | 1 && o == null ? undefined : (find.call(o) ?? o[name]).apply(o, rest);
const at = poly("at", function () { if (Array.isArray(this) || typeof this == "string") return function (i) { return this[i < 0 ? this.length + i : i] } });
const slice = poly("slice", () => undefined), keep = poly("keep", () => undefined), join = poly("join", () => undefined);
const lists = [[1, 2, 3], ["a", "b"], "text", [[1], [2]], [{ x: 1 }], [], [1.5, undefined]];
function all() { return lists.map((l) => { const x = at(0, l, -1), y = at(0, l, 0), z = slice(0, l, 1), w = slice(0, l, 0, -1); return JSON.stringify([x, y, z, w]) }).join(" ") }
let last; for (let i = 0; i < 50; i++) last = all(); console.log(last);
// The function that gets the arguments changes and keeps what it has.
const kept = [], odd = { keep(...l) { l.push("more"); l[0] += 1; kept.push(l); return l.length }, join() { arguments[0] = "changed"; kept.push(arguments); return arguments.length } };
for (let i = 0; i < 30; i++) { keep(0, odd, 5, 6); keep(0, odd, "s"); join(0, odd, "x", "y") }
console.log(kept.length, new Set(kept).size, JSON.stringify(kept.slice(0, 3)), JSON.stringify(kept.slice(-3)));
// apply itself is something else for a while.
const seen = [], real = Function.prototype.apply;
Function.prototype.apply = function (self, l) { l.push("seen"); l[0] = 9; seen.push(l); return Reflect.apply(this, self, l) };
for (let i = 0; i < 5; i++) { at(0, [1, 2, 3], -1); slice(0, "text", 1) }
Function.prototype.apply = real; console.log(JSON.stringify(seen), all() === last);
const own = Object.assign(function (a) { return a }, { apply(self, l) { l.unshift("own"); return l } });
const call = poly("f", () => own); console.log(call(0, {}, 7), call(0, {}, 7), at(0, [4, 5, 6], -1));
const viaProxy = poly("f", () => new Proxy((a) => a, { apply: (t, self, l) => { l[0]++; return l } })); console.log(viaProxy(0, {}, 7), viaProxy(0, {}, 7), viaProxy(0, {}, 7.5));
const thrower = poly("f", () => (a) => { throw new Error("e" + a) }); for (let i = 0; i < 3; i++) try { thrower(0, {}, i ? "x" : "y") } catch (e) { console.log(e.message) }
