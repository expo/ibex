// A program that is no module. Its `var` and functions are properties of the global object, the last one of two functions counts, and `await` is a name
"use strict";
var a = 1, toString, Array, await = 3;
let hidden = 2; const fixed = 3; class C {}
function f() { return 1; }
function f() { return this === undefined ? a : "not strict"; }
var f2 = f;
console.log(globalThis.a, this.a, this === globalThis, globalThis.hidden, globalThis.fixed, globalThis.C, "a" in globalThis);
globalThis.a = 5; console.log(a, f(), f2(), globalThis.f === f, typeof toString, typeof Array, await);
globalThis.f = () => "another"; console.log(f());
console.log(Object.keys(globalThis).filter(k => ["a", "f", "f2", "later", "hidden", "await"].includes(k)).sort().join());
console.log(typeof later, later); if (a) { var later = [1, 2]; } console.log(later.length, globalThis.later === later);
for (var i = 0, fs = []; i < 3; i++) fs.push(() => i); console.log(i, globalThis.i, fs.map(g => g()).join());
var { x, y: [z] } = { x: 1, y: [2] }; console.log(x + z, globalThis.z);
async function w() { const r = await 7; return (function await(n) { return n ? await : r; })(0); }
w().then(v => console.log(v, await));
var counted = 0; for (let k = 0; k < 1000; k++) counted += k; a++; a += counted; console.log(counted, a, globalThis.a);
try { missing = 1; } catch (e) { console.log(e.name); } try { fixed = 1; } catch (e) { console.log(e.name); }
label: for (const await of [1, 2]) { console.log(await); continue label; }
console.log((() => { class D { static #p = 1; static { a = D.#p; } } return a; })(), ((await) => await + 1)(1), { await }.await);
