"use strict";
const fix = [["value", { value: 7 }], ["value w", { value: 7, writable: true }], ["get", { get() { return 1; } }], ["set", { set(x) {} }], ["set undefined get", { get: undefined, set(x) {} }], ["none", {}], ["enumerable", { value: 1, enumerable: true }]];
const lists = [["one", () => [1]], ["many", () => [1, 2, 3, 4, 5, 6]], ["texts", () => ["a", "b"]], ["holes", () => [1, , 3]], ["far", () => { const l = [1]; l[5000] = 1; return l; }], ["empty", () => []], ["props", () => Object.assign([1, 2], { a: 1 })], ["frozenish", () => { const l = [1, 2, 3]; Object.defineProperty(l, 0, { enumerable: false }); return l; }]];
const at = [0, 1, 2, 5], to = [0, 1, 2, 3];
const show = (l) => { const d = Object.getOwnPropertyDescriptors(l); return Object.keys(l).join() + "/" + l.length + "/" + Reflect.ownKeys(d).map((k) => String(k) + (d[k].configurable ? "c" : "-") + (d[k].get ? "g" : "") + (d[k].set ? "s" : "") + ("value" in d[k] ? d[k].value : "")).join(" "); };
for (const [ln, make] of lists) for (const [fn, d] of fix) for (const i of at) for (const n of to) {
  const said = [];
  for (const how of [(l) => { l.length = n; }, (l) => Reflect.set(l, "length", n), (l) => Reflect.defineProperty(l, "length", { value: n }), (l) => Reflect.defineProperty(l, "length", { value: n, writable: false }), (l) => l.splice(n), (l) => l.pop(), (l) => l.shift()]) {
    const l = make(); let r; try { Object.defineProperty(l, i, d); r = how(l); if (Array.isArray(r)) r = r.length; } catch (e) { r = e.name; }
    said.push(String(r) + " " + show(l));
  }
  console.log(ln, "|", fn, "|", i, "|", n, "|", said.join(" ; "));
}
