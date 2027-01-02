// What stands behind a spread is worked out after the spread has run, which can have changed it
function f(...l) { return l.join(); } const out = []; class C { constructor(...l) { this.s = l.join(); } }
function* drain(q) { while (q.length) yield q.shift(); } let n = 0; const count = { *[Symbol.iterator]() { n++; yield "c"; } }; const box = { v: 1 }; const bump = { [Symbol.iterator]() { box.v++; return [box.v][Symbol.iterator](); } };
for (let r = 0; r < 4; r++) {
  let q = [1, 2, 3]; out.push([...drain(q), q.length].join()); q = [1, 2]; out.push(f(...drain(q), q.length, ...q)); q = [4]; out.push(new C(...drain(q), q.length).s); out.push(f(...count, n), [...count, n, ...count, n].join());
  out.push(f(...bump, box.v), [0, ...bump, box.v, ...bump, box.v + 1].join(), f(...bump, `${box.v}`), f(...bump, [box.v]), JSON.stringify([...bump, { v: box.v }])); let local = 0; const own = { *[Symbol.iterator]() { yield local++; yield local++; } }; out.push(f(...own, local, -local), [...own, local].join(), f(...own, local > 5 ? "big" : "small"));
  const fixed = 7; out.push(f(...own, fixed, "text", 1), [...own, ...[local]].join(), Math.max(...own, local * 2)); const o = { ...{ get a() { local = 50; return 1; } }, b: local }; out.push(JSON.stringify(o));
}
console.log(out.join("\n"));
