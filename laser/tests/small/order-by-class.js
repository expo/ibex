// Properties that come and go in objects of a class keep the order in which they came.
class P { constructor(b) { if (b) { this.x = 1; this.y = 2 } else { this.y = 3; this.x = 4 } } }
console.log(JSON.stringify(new P(true)), JSON.stringify(new P(false)), Object.keys(new P(false)).join(), new P(false));
class Opt { constructor(o) { if (o.a) this.a = o.a; if (o.b) this.b = o.b; this.c = 1; if (o.d) this.d = undefined } set(k) { this.b = k; return this } drop() { delete this.a; return this } back() { this.a = 9; return this } }
for (const o of [{ a: 1, b: 2, d: 0 }, { a: 0, b: 5, d: 1 }, { a: 3, b: 0, d: 0 }]) {
  const p = new Opt(o); console.log(p, JSON.stringify(p), Object.entries(p), "a" in p, p.hasOwnProperty("b"), Object.hasOwn(p, "d"));
  p.set(7); console.log(Object.keys(p).join(), JSON.stringify(p)); p.drop(); console.log(Object.keys(p).join()); p.back(); console.log(Object.keys(p).join(), { ...p, z: 1 }, Object.assign({ c: 0 }, p));
}
