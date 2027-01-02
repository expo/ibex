// A spread is taken apart before what stands behind it is worked out
function f(...l) { return l.join(); } function n() { return arguments.length + ":" + Array.prototype.join.call(arguments); } class C { constructor(...l) { this.s = l.join(); } } class D extends C { constructor(a) { super(...a, a.push("d"), ...a); } } const o = { m: f };
const out = []; const push = (a, x) => { a.push(x); return x; };
for (let r = 0; r < 4; r++) {
  let a = [1, 2]; out.push(f(...a, a.push(3))); a = [1, 2]; out.push(n(...a, a.pop())); a = [1, 2]; out.push(f(...a, push(a, 5), ...a)); a = [1, 2]; out.push([...a, a.push(3)].join()); a = [1, 2]; out.push([0, ...a, push(a, 9), ...a, a.shift()].join());
  a = [1, 2]; out.push(new C(...a, a.push(3)).s); a = [1, 2]; out.push(new D(a).s); a = [1, 2]; out.push(o.m(...a, a.length = 0)); a = [1, 2]; out.push(f(...a, a = [7], ...a)); a = [1, 2]; out.push(Math.max(...a, a.push(9)), String.fromCharCode(...[65, 66], a.length + 60));
  a = [3, 4]; const s = new Set(a); out.push(f(...s, s.add(5).size), [...s, s.delete(3), ...s].join()); const m = new Map([[1, 2]]); out.push([...m.keys(), m.set(8, 9).size].join()); let t = "ab"; out.push(f(...t, t += "c", ...t)); function* g() { out.push("gen"); yield 1; out.push("end"); } out.push(f(...g(), out.push("after")));
  a = [1, 2]; const b = [...a, ...(a.push(3), a)]; out.push(b.join()); const p = [1, 2]; p.push(...p, p.length); out.push(p.join()); a = [1, 2]; out.push(o?.m(...a, a.push(4)), (0, f)(...a, a.pop()), [...a, [a.pop()], ...a].join("|"));
}
async function h() { let a = [1, 2]; const w = async (x) => { a.push(x); return x; }; const r = [...a, await w(3), ...a]; return r.join() + ";" + f(...a, await w(4)); }
function* k() { const a = [1, 2]; const r = [...a, yield a, ...a]; return r.join(); } const q = k(); q.next().value.push(6); out.push(q.next("y").value); h().then((x) => { out.push(x); console.log(out.join("\n")); });
{ const l = []; for (let r = 0; r < 4; r++) { const st = { next: 1, v: 5 }; l.push(JSON.stringify([{ ...st, id: st.next++ }, { ...st, ...(st.v = 6, { w: st.v }), z: st.v }, { a: 0, ...st, get g() { return 1; }, k: ++st.next }, { ...null, ...undefined, q: st.next }, { ...st, ["k" + st.next++]: st.next }])); } console.log(l.join("\n")); }
