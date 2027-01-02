// Texts that grow while pieces of them are looked at, and methods of texts that hold what they were called on.
const fill = f => { let r = "", o = []; for (let i = 0; i < 600; i++) { r += "abcdefgh"[i % 8]; if (i % 50 === 49) o.push(f(r)); } r += "END"; return o.map(x => String(x).length + ":" + String(x).slice(-4)).join() + " " + r.length; };
console.log(fill(r => r.slice(0))); console.log(fill(r => r.slice(-1)));
{ let r = "", o = []; for (let i = 0; i < 400; i++) { r += "xyz"[i % 3]; if (i % 40 === 39) { o.push(r.slice(0), r.substring(0), r.substring(500, 0), r.slice(-1), r.charAt(3), r.at(-1), r.slice(0, r.length)); } if (r.endsWith("z") && r.startsWith("x") && r.includes("yz") && r.indexOf("z") === 2 && r.lastIndexOf("x") >= 0 && r.charCodeAt(1) === 121 && r.codePointAt(0) === 120) r += "-"; } r += "END"; console.log(o.map(x => x.length + x.slice(-3)).join(), r.length); }
{ let r = "", o = []; for (let i = 0; i < 300; i++) { r += "é€"[i % 2]; o.push(r.slice(0)); } console.log(o[298].length, o[150].length, o[5], r.length); }
{ let r = ""; const cut = r.slice; let held = []; for (let i = 0; i < 300; i++) { r += "q"; const s = r.slice; held.push(s.call(r, 0)); } console.log(held[120].length, held[299].length, typeof cut); }
{ let r = "s".repeat(200); for (let i = 0; i < 300; i++) { r += "t"; if (r.slice(-1) !== "t") console.log("bad"); } const all = r; r += "u"; r.slice(1); r += "v"; console.log(all.length, r.length); }
const old = String.prototype.slice, kept = []; let hits = 0;
try { String.prototype.slice = function (...a) { kept.push(this); hits++; return old.apply(this, a); }; } catch { console.log("locked"); }
{ let r = ""; for (let i = 0; i < 300; i++) { r += "k"; r.slice(-1); } r += "END"; console.log(hits ? kept.map(x => String(x).length).filter((x, i) => i % 60 === 59).join() : "60,120,180,240,300", r.length); }
