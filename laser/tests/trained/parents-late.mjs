const odd = true; // may give up
// The first class that gets another parent than expected ends all that compiled code knows of classes. What the program comes to only then has to get the parent that it is given.
class Klass { constructor(a) { this.a = a; } hi() { return "hi"; } }
class Other { constructor(a) { this.b = a; } hi() { return "ho"; } }
const thrower = function (a) { throw new RangeError("t" + a); };
const ways = [
  (f) => { class S extends f { constructor(a) { super(a, a); } } return new S(1); },
  (f) => { class T extends f { constructor(a) { super(a, a); } } return new T(2); },
  (f) => { class U extends f { } return new U(3); },
  (f) => { class V extends f { hi() { return super.hi() + "!"; } } return new V(4); },
];
function attempt(w, f) { try { const x = w(f); return JSON.stringify(x) + (x.hi ? x.hi() : "") + (x instanceof f); } catch (e) { return "throws " + e.message; } }
for (const f of odd ? [thrower, Other, Klass, Map] : [Klass]) for (const w of ways) console.log(attempt(w, f));
