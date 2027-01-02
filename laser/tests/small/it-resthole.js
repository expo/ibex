// The rest of a pattern is made by an iterator: where the list is empty, it has undefined and not an empty place.
const a = [1, 2, 3, 4]; delete a[1];
{ const [x, ...r] = a; console.log(0 in r, 1 in r, r.length, Object.keys(r).join()); }
{ const [x, ...r] = a.values(); console.log(0 in r, 1 in r); }
{ const [, , ...r] = [1, , , 4]; console.log(0 in r, r); }
{ const [...r] = [, "a", , "b"]; console.log(Object.keys(r).join(), r); }
{ const [x, ...r] = [1.5, , 2.5]; console.log(Object.keys(r).join(), r); }
{ const l = new Array(5); l[4] = 1; const [x, ...r] = l; console.log(Object.keys(r).join()); }
{ const f = (x, ...r) => 0 in r; console.log(f(...a), 1 in [...a]); }
{ const g = ([x, ...r]) => Object.keys(r).length; let n = 0; for (let i = 0; i < 40; i++) { const l = [i, i + 1, i + 2]; if (i % 5 === 0) delete l[1]; n += g(l); } console.log(n); }
{ let x, r; [x, ...r] = a; console.log(0 in r); Object.defineProperty(Array.prototype, 1, { get() { return "up"; }, configurable: true }); [x, ...r] = a; delete Array.prototype[1]; console.log(r[0], r.length); }
{ let r; const o = {}; [, ...o.r] = [1, , 3]; console.log(0 in o.r); [, ...[...r]] = [1, , 3]; console.log(0 in r); }
{ const p = Object.getPrototypeOf([].values()); p.next = p.next; const [x, ...r] = a; console.log(0 in r); }
console.log("end");
