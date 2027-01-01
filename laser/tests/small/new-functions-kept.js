// The same for methods and functions that are kept in objects, sets and lists.
const mk = () => ({ go() { return 1 }, end: () => 2 }); const a = mk(), b = mk(); console.log(a.go === b.go, a.end === b.end, a.go(), a.end(), a.go === a.go);
const seen = new Set(); for (let i = 0; i < 3; i++) { const f = () => 1; seen.add(f); seen.add(f) } console.log(seen.size);
const l = []; const reg = (f) => { l.push(f); return () => { const i = l.indexOf(f); if (i >= 0) l.splice(i, 1); return l.length } }; const u = []; for (let i = 0; i < 3; i++) u.push(reg(() => 0)); console.log(u[1](), u[1](), u[0](), l.length);
