function marks() { const r = /m/; r.seen = (r.seen || 0) + 1; return r.seen; }
for (let i = 0; i < 3; i++) console.log(marks());
function m2() { const r = /m/; const a = r.seen; r.seen = 5; const b = r.seen; r.lastIndex = 2; return [a, b, r.lastIndex, Object.keys(r).join()]; }
for (let i = 0; i < 3; i++) console.log(JSON.stringify(m2()));
