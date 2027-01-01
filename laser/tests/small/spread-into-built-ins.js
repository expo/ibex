// What a built-in function gets as a list can also be an object that is none.
const said = f => { try { console.log(f()); } catch (e) { console.log(e.name); } };
const fs = [x => Math.min(...x), x => Math.max(1, ...x), x => new Float64Array(x), x => Int32Array.from(x), x => String.fromCharCode(...x), x => [0].concat(...x), x => { const l = [9]; l.push(...x); return l; }, x => new Set(x), x => [...x, 1], x => new Date(...x).getTime() > 0, x => { const l = [1, 2, 3]; l.splice(0, 1, ...x); return l; }, x => Array.of(...x), x => new Array(...x), x => Uint8Array.of(...x), x => Object.assign({}, ...x), x => Math.hypot(...x) > 0, x => new Map(x), x => { const l = [1]; l.unshift(...x); return l; }];
const a = [[3, 4, 5], {}, [6, 7], { length: 2, 0: 5 }, new Set([1, 2]), "12", null, undefined, 5];
function each(x) { for (const f of fs) said(() => f(x)); }
for (const x of a) each(x);
function m1(p0) { return Math.min(...p0); }
function m2(p0) { return new Float64Array(p0); }
function m3(p0) { return [1].concat(...p0); }
for (let r = 0; r < 8; r++) for (const f of [m1, m2, m3]) said(() => f(r % 3 === 2 ? {} : [1, 2]));
