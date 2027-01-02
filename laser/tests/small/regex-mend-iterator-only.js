// next() of matchAll's iterator takes nothing but such an iterator, and nothing else takes that one.
const it = "a1b22".matchAll(/\d/g), next = Object.getPrototypeOf(it).next;
const others = { decoder: new TextDecoder("utf-8", { fatal: true }), encoder: new TextEncoder(), list: ["a", "b", 1], four: [/a/g, "a", true, false], weak: new WeakRef({}), helper: [1, 2].values().map((x) => x), wrapped: Iterator.from({ next() { return { done: true }; } }), text: "a"[Symbol.iterator](), object: {}, like: Object.create(it) };
for (const k in others) { try { console.log(k, JSON.stringify(next.call(others[k]))); } catch (e) { console.log(k, e.name); } }
console.log(others.decoder.encoding, others.decoder.fatal, others.decoder.ignoreBOM);
for (const f of [() => TextDecoder.prototype.decode.call(it), () => Object.getOwnPropertyDescriptor(TextDecoder.prototype, "encoding").get.call(it), () => Object.getPrototypeOf(others.helper).next.call(it), () => WeakRef.prototype.deref.call(it)]) { try { console.log(f()); } catch (e) { console.log(e.name); } }
console.log([...it].join(), [..."\u{1f600}".matchAll(/(?:)/gu)].map((m) => m.index).join(), [..."\u{1f600}".matchAll(/(?:)/g)].map((m) => m.index).join());
// Without g the program's own species can make one, too, and that gives one match.
class Once extends RegExp { get flags() { return "u"; } }
console.log([...new Once("a", "u")[Symbol.matchAll]("aaa")].length);
