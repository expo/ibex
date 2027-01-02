// What throws in the middle of the quick way lets go of what it held, however often that happens.
const bad = { valueOf() { throw new Error("no"); } }, r = /a/g, y = /a/y;
let n = 0;
const uses = [() => r.exec("aa"), () => r.test("aa"), () => "aa".replace(y, "b"), () => y.test("aa"), () => "aa".search(r), () => "aa".split(r, bad), () => "aa".replace(/a/g, () => { throw new Error("no"); }), () => y[Symbol.match]("aa")];
for (let i = 0; i < 60000; i++) for (const f of uses) { r.lastIndex = bad; y.lastIndex = bad; try { f(); } catch (e) { if (e.message == "no") n++; } }
r.lastIndex = 0;
console.log(n, r.exec("ba").index);
