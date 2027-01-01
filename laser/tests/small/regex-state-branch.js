// A regular expression that is made again starts anew, and does not keep what was written to it.
function f(s, k) { const re = /a/g; if (k) { const m = re.exec(s); return m ? m.index + re.lastIndex : -1 } return 0 }
console.log(f("a", false), f("xa", true), f("xa", true), f("xa", true));
function g(k) { const re = /a/; if (k) { re.mark = k; return Object.keys(re).length } return re.mark === undefined }
console.log(g(0), g(1), g(0), g(2));
const make = (k) => { const re = /b/g; return k ? re.test("bbb") && re.lastIndex : 0 };
for (let i = 0; i < 4; i++) console.log(make(i % 2), make(1));
