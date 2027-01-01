// What a function of the program gives, where one run has only seen numbers, is not taken for more than that.
function part(s, k) { const re = /a/g; if (k) { const m = re.exec(s); return m ? m.index + re.lastIndex : -1 } return 0 }
console.log(part("a", false), part("xa", true), part("xa", true), part("xa", true));
function code(s, i) { return s.charCodeAt(i) } let t = 0; for (let i = 0; i < 12; i++) t += code("some text here", i); console.log(t, code("ab", 5), code("ab", -1), code("ab", 1.7), code("ab", NaN), code("", 0));
class W { constructor() { this.pos = 0 } add(k) { this.pos += k; return this.pos } } const w = new W(); for (let i = 0; i < 9; i++) w.add(i); console.log(w.add(2 ** 52), w.add(2 ** 53), w.add(1), w.add(-(2 ** 54)), w.add(0.5), w.add("x"));
