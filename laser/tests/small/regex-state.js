// Regular expressions that keep a position, and the same one from two places.
function first(s) { const re = /a(.)/g; const m = re.exec(s); return m[1] + re.lastIndex }
console.log(first("xab"), first("ac"), first("zzad"));
function has(s) { return /b/g.test(s) } console.log(has("abc"), has("abc"), has("b"));
function sticky(s) { const r = /\d+/y; const a = []; let m; while ((m = r.exec(s))) { a.push(m[0]); if (a.length > 1) break; r.lastIndex++ } return a.join() }
console.log(sticky("1,2,3"), sticky("4,5,6"));
const all = []; for (const w of ["aa", "ba"]) { const r = /a/g; r.test(w); all.push(r.lastIndex, r) } console.log(all, all[1] === all[3]);
const mk = () => /q/; console.log(mk() === mk(), mk().source);
