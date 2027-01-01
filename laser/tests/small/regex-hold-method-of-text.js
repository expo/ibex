// Needs to be held: what a method of a text hands over: the text, the expression and the replacement.
// Whatever isn't held is gone after this, with a collection at every chance.
const waste = () => { let l = []; for (let i = 0; i < 40; i++) l.push("waste " + i + " " + "z".repeat(i), { i }); return l.length; };
const text = s => ({ toString() { waste(); return s.split("").join(""); } }); // a new text that nobody else has
const f = (m, i, s) => { waste(); return "(" + m + i + s.length + ")"; };
console.log(text("a1b2").toString().replace(new RegExp("[" + "a-z]", "g"), f), String(text("a,b,c")).split(new RegExp(",".concat("")), { valueOf() { waste(); return 2; } }), String(text("xaxbx")).search(new RegExp("b".concat("x"))), String(text("p1p2")).match(new RegExp("p".concat("\\d"), "g")));
console.log(String(text("a1b2")).replaceAll(new RegExp("\\d".concat("")  , "g"), { toString() { waste(); return "<$&>"; } }), [...String(text("a1b2")).matchAll(new RegExp("[a-z]".concat("\\d"), "g"))].map(m => { waste(); return m.input + m.index; }));
// Functions and expressions that nobody else has
const by = k => { const l = [k, k + 1]; return m => { waste(); return { toString() { waste(); return l.join("") + m; } }; }; };
for (let i = 0; i < 3; i++) console.log("a1b2c3".concat(i).replace(new RegExp("[a-c]".concat(""), "g"), by(i)), "a1b2".concat(i).replace(new RegExp("\\d", "g"), by("k" + i)), "x-y-z".concat(i).split(new RegExp("-".concat("")), { valueOf() { waste(); return 2 + i; } }));
const l = [], sign = { toString() { waste(); return "#"; } }, fresh = k => { const seen = [k]; return m => { seen.push(m); l.push(seen.join("")); return sign; }; }; // nothing leads to the function while the sign becomes a text
for (let i = 0; i < 3; i++) console.log("a1b2c3".concat(i).replace(new RegExp("[a-c]", "g"), fresh("f" + i)), "a1b2".concat(i).replace(new RegExp("[" + i + "-9]", "g"), { toString() { waste(); return "<$&>"; } }));
console.log(l.join());
// The same where compiled code calls straight away, with nothing of it on the stack
function go(t, k) { return t.replace(/[a-c]/g, fresh(k)); }
function made(t, k) { return t.replace(new RegExp("[a-c]", k), { toString() { waste(); return "<$&>"; } }); }
{ let all = ""; for (const t of ["a1b2c3", "xaybzc", "cba"]) for (const k of ["g", "gi", "y"]) all += go(t, k) + made(t, k) + "|"; console.log(all, l.join()); }
function tell(m) { l.push(this.k.join("") + m); return sign; }
function bound(t, k) { return t.replace(/[a-c]/g, tell.bind({ k: [k, k.length] })); }
function asked(t, k) { return t.replace(/[a-c]/g, new Proxy(tell, { apply(f, self, a) { return f.call({ k: [k, a.length] }, a[0]); } })); }
{ l.length = 0; let all = ""; for (const t of ["a1b2c3", "xaybzc", "cba"]) for (const k of ["g", "gi", "y"]) all += bound(t, k) + asked(t, k) + "|"; console.log(all, l.join()); }
// A function that stands right there as the argument: compiled code has it nowhere else
function inside(t, k) { const seen = [k]; let n = 0; n += t.replace(/[a-c]/g, m => { seen.push(m); l.push(seen.join("")); return sign; }).length; return n; }
{ l.length = 0; let all = 0; for (const t of ["a1b2c3", "xaybzc", "cba"]) for (const k of ["g", "gi", "y"]) all += inside(t, k); console.log(all, l.join()); }
