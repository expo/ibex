// typed_new in lib_typed.c: the prototype that a getter of new.target has just made, while an iterator of the program runs
const kept = []; const mk = () => { for (let i = 0; i < 60; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const nt = (tag, base) => { const f = function () {}.bind(); Object.defineProperty(f, "prototype", { get() { mk(); return Object.setPrototypeOf({ tag: tag + "!", more: [tag, { tag }] }, base.prototype); } }); return f; };
const out = [], it = g => ({ get [Symbol.iterator]() { mk(); return g; } });
for (let k = 0; k < 20; k++) { const o = Reflect.construct(Uint8Array, [it(function* () { mk(); yield 1; mk(); yield { valueOf() { mk(); return 2; } }; })], nt("a" + k, Uint8Array)); mk(); out.push(o.tag + o.more[1].tag); }
console.log(out.join(" "));
