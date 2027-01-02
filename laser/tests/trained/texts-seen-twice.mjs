// Text that grows is put behind itself where nothing else can see it. An argument that first has to be looked at can be seen from elsewhere: here the caller goes on with the same text, which must not have grown.
const M = 1;
const all = []; const tried = (f, ...xs) => { try { all.push(f(...xs)); } catch (e) { all.push(e.name); } };
function longer(p) { for (let i = 0; i < 3; i++) p += "b"; return p.length; }
function joined(p, q) { let t = q ? p : "-"; for (const x of ["x", "yy"]) t += x; return t; }
function lines(p, n) { while (n-- > 0) { p += "ab"; p += "\n"; } return p; }
const made = n => { let s = ""; for (let i = 0; i < n; i++) s += "abcdefgh"[i % 8]; return s; };
for (let r = 0; r < 12; r++) for (const n of [3, 40, 300]) {
  const s = made(n), t = made(n + 1), u = made(n + 2);
  tried(longer, M && r % 4 === 3 ? r : s); tried(longer, s); tried(joined, t, M && r % 4 === 1 ? 7 : true); tried(joined, M && r === 5 ? null : t, true); tried(lines, u, M && r % 3 === 1 ? "2" : 2); tried(lines, u, 1);
  all.push(s.length, s.slice(-4), t.length, t.slice(-4), u.length, u.slice(-4), s + t === made(n) + made(n + 1));
}
console.log(all.map(x => JSON.stringify(x).slice(-9)).join(" "));
