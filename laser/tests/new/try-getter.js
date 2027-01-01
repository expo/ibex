// What a getter or a proxy throws in `try { return o.v }`, where nothing is left to do with the property but to return it.
const P = (n) => new Proxy({}, { get(t, k) { if (n < 0) throw new RangeError("get " + String(k)); return n; }, set(t, k, v) { if (n < 0) throw new RangeError("set " + String(k)); return true; } });
function get(o, k) { try { return o.v; } catch (e) { return k + e.message; } }
function at(o, k) { try { return o[k]; } catch (e) { return k + e.message; } }
function len(o) { try { return o.length; } catch (e) { return e.message; } }
function set(o, k) { try { o[k] = 1; return 7; } catch (e) { return k + e.message; } }
for (let i = 0; i < 6; i++) for (const o of [{ v: 1, a: 2, length: 3 }, P(4), P(-1), { get v() { throw new Error("own"); }, a: 1, length: 0 }]) console.log(get(o, "v"), at(o, "a"), len(o), set(o, "b"));
class Below { constructor(x) { this.a = 1; this.x = x } get v() { if (this.x < 0) throw new RangeError("below"); return -this.x } }
let made = 0; for (let i = 0; i < 100; i++) made += new Below(i).x;
function failed(o, k) { const tag = k + "!"; try { return o.v; } catch (e) { return tag + e.message; } }
for (let i = 0; i < 6; i++) console.log([new Below(4), new Below(-1), new Below(-2)].map((o) => failed(o, i)).join(" "));
