// super(): nobody holds the parent, a proxy that the class doesn't extend any more once its `construct` was looked for.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const alone = (f) => { litter(); const x = f(); litter(); return x; };
class A extends Object { constructor() { super(); this.a = 1; } }
const newt = new Proxy(function () {}, { get(t, k) { litter(); litter(); return t[k]; } });
for (let n = 0; n < 3; n++) {
  const word = "w".repeat(30) + n;
  Object.setPrototypeOf(A, alone(() => new Proxy(alone(() => function () { this.word = word; }), { get construct() { Object.setPrototypeOf(A, Object); litter(); return undefined; } })));
  try { console.log(JSON.stringify(Reflect.construct(A, [], newt))); } catch (e) { console.log(e.name, e.message); }
}
