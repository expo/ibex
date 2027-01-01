// What replace, exec and test do with a text and an expression, used and not used.
const T = ["", "a", "ab", "aab-ab", "xaXbé", "ab\u0100ab", "a".repeat(100), "-a-b-".repeat(30)], R = [/a/, /a/g, /b*/g, /(a)(b)?/g, /^/g, /$/, /é/, /\u0100/g, /a|b|-/g, /a/y, /(?<n>a)/, /-*$/g];
function lots(re, t) { re.exec(t); re.test(t); return re.lastIndex; }
for (const t of T) for (const re of R) {
  re.lastIndex = 0;
  const l = []; for (const w of ["", "z", "zz", "\u0100", "[$&]", "a"]) l.push(t.replace(re, w));
  re.lastIndex = 0; const a = lots(re, t), m = re.exec(t); if (m) { m.extra = 1; m.push(2); }
  console.log(l.map(x => x.length < 60 ? x : x.length + x.slice(0, 20)).join("|"), a, m && Object.keys(m).join(), m && m.index, m && m.length, m && m.groups && m.groups.n);
}
function cap() { var re = /q(\d)/, n = 0; function run(l) { for (let i = 0; i < l.length; i++) { const m = re.exec(l[i]); if (m) n += +m[1]; l[i].replace(re, ""); re.exec(l[i]); } return n; } return { run, set(x) { re = x; } }; }
const c = cap(); console.log(c.run(["q1", "x", "q5"])); c.set({ exec() { return ["", "7"]; } }); try { console.log(c.run(["q1"])); } catch (e) { console.log(e.name); } c.set(undefined); try { c.run(["a"]); } catch (e) { console.log(e.message.slice(0, 22)); }
const p = RegExp.prototype.exec; let calls = 0; RegExp.prototype.exec = function (s) { calls++; return p.call(this, s); }; /a/.exec("a"); lots(/b/, "b"); console.log("abab".replace(/b/g, "c"), calls);
String.prototype.replace = () => "mine"; console.log("ab".replace(/a/, ""));
