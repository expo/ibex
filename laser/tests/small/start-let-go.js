// A text that has room behind it comes from a property, a call or a list, and grows on in a loop: whoever had it keeps it as it was.
function long(n) { let s = "start" + n; for (let i = 0; i < 40; i++) s += "-" + i; return s }
function on(o, k) { let s = o.text; for (let i = 0; i < k; i++) s += "+" + i; return s }
function called(k, o) { let s = o.give(); for (let i = 0; i < k; i++) s += "*" + i; return s }
function listed(l, k) { let s = l[0]; for (let i = 0; i < k; i++) s += "/" + i; return s }
for (let n = 0; n < 3; n++) {
	const o = { text: long(n), give() { return this.text } }, l = [o.text], before = o.text.length;
	const a = on(o, 5), b = on(o, 7), c = called(4, o), d = listed(l, 3);
	console.log(before === o.text.length, o.text.slice(-9), a.slice(-15), b.slice(-20), c.slice(-15), d.slice(-12), l[0] === o.text, a.length, b.length, c.length, d.length);
}
