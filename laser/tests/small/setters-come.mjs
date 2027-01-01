// What is set on an object goes to the setter above it again once its own property is gone, and a getter alone refuses it.
const out = []; const say = (...x) => out.push(x.join());
class A { get x() { return "got"; } set x(v) { say("set", v); } get only() { return "only"; } }
class B extends A { x = 1; only = 2; constructor(n) { super(); this.n = n; } }
const put = (o, v) => { o.x = v; return o.x; }, put2 = (o, v) => { try { o.only = v; } catch (e) { say(e.name); } return o.only; };
for (let i = 0; i < 12; i++) { const b = new B(i); say(put(b, i), put2(b, i)); if (i % 3 === 1) { delete b.x; delete b.only; say(put(b, i + 50), put2(b, i + 50), "x" in b, Object.keys(b)); } }
function F(n) { this.n = n; if (n % 2) this.y = n; } Object.defineProperty(F.prototype, "y", { value: 5, writable: false, configurable: true });
Object.defineProperty(F.prototype, "z", { set(v) { say("z", v); }, configurable: true });
const put3 = (o, v) => { try { o.y = v; } catch (e) { say(e.name); } o.z = v; return [o.y, o.z]; };
for (let i = 0; i < 6; i++) try { say(put3(new F(i * 2), i)); } catch (e) { say(e.name); } try { new F(1); } catch (e) { say("made", e.name); }
class G extends F { } for (let i = 0; i < 4; i++) say(put3(new G(i * 2), i));
const base = { get w() { return 7; } }; const kids = []; for (let i = 0; i < 5; i++) { const k = Object.create(base); k.a = i; try { k.w = i; } catch (e) { say(e.name); } k.a += 1; kids.push(k.w + k.a); } say(kids);
console.log(out.join("\n"));
