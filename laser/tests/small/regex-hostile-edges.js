// Expressions that are meant to break something. Each has to end, with an answer or with an error that can be caught.
const kind = f => { try { return String(f()); } catch (e) { return e instanceof SyntaxError ? "SyntaxError" : e instanceof RangeError ? "RangeError" : e.name + ": " + e.message; } };
const either = (what, f, ...ok) => { const x = kind(f); console.log(what, ok.includes(x) ? "ends well" : "ends with " + x.slice(0, 200)); }; // Node has other limits, so more than one way to end is right
const rep = (s, n) => s.repeat(n);
// Edges of the text
const long = rep("x", 100); for (let n = 95; n < 101; n++) { const s = long.slice(n - 90, n); if (/(?:x{16})+$/.exec(s)[0].length !== (s.length & ~15) || /y|$/.exec(s).index !== s.length || /[^x]/.test(s) || !/^x*$/.test(s) || /xy/.test(s) || /(?=xy)/.test(s)) console.log("wrong at", n); }
for (let n = 0; n < 40; n++) for (const c of ["a", "é", "→", "😀"]) { const s = rep("-", n) + c, r = new RegExp(c, "u"); if (r.exec(s).index !== n || !new RegExp("[" + c + "b]", "u").test(s) || new RegExp(c + "$", "g").exec(s).index !== n || s.replace(new RegExp(c + "+", "gu"), "").length !== n || s.split(new RegExp("(" + c + ")", "u")).length !== 3) console.log("wrong", n, c); }
console.log(["a", "→"].map(c => { const s = rep(c, 70); return [s.slice(3, 60).match(/.{7}/g).length, s.slice(5, 6).match(/../), s.slice(1, 33).lastIndexOf(c), /(.*)(.)\2$/.exec(s.slice(2, 40))[1].length]; }).join(" / "));
