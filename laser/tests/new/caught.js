// What a handler gets of variables that the block that throws has looked at only after the call that throws.
const out = [];
function a1(a, n, f) { let s = 0; for (let i = 0; i < n; i++) { try { f(i); s += a[i]; } catch (e) { s += a.length; a[i] = 5; } } return s; }
function a2(o, n, f) { let s = 0; for (let i = 0; i < n; i++) { try { f(i); s += o.x; o.y = s; } catch (e) { o.x += 2; s -= o.y; } finally { s += o.x; } } return s; }
function a3(t, n, f) { let s = ""; for (let i = 0; i < n; i++) { try { f(i); s += t.charAt(i); } catch (e) { s += t.length + t[i]; } } return s; }
function a4(m, k, f) { let r = null; try { f(k); r = m.get(k); m.set(k, r + 1); } catch (e) { r = m.size + k; m.delete(k); } return r + m.size; }
function a5(a, f) { let b = a; try { b = f(a); b.push(1); a = b; f(b); a.push(2); } catch (e) { b.push(a.length); a.push(b.length); } return a.concat(b); }
function a6(x, f) { try { f(x); if (typeof x === "number") { f(x + 1); x = x * 2; f(x); } } catch (e) { return x + e; } return x; }
for (let r = 0; r < 60; r++) {
  const bad = i => { if ((i + r) % 3 == 0) throw i; };
  out.push(a1(new Uint8Array(6), 6, bad), a1([1, 2, 3, 4, 5, 6], 6, bad), a2({ x: 1, y: 2 }, 5, bad), a3("abcdef", 6, bad));
  out.push(a4(new Map([[1, 2], [3, 4]]), r % 4, bad), a5([r], l => { if ((l.length + r) % 3 == 0) throw 1; return l; }).join("-"), a6(r, bad), a6("t" + r, bad));
}
for (let i = 0; i < out.length; i += 24) console.log(out.slice(i, i + 24).join(" "));
