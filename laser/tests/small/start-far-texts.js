// A search in a text goes a long way of its own behind the first 4096 places: what it finds has to be the same before, at and behind that border, from both ends.
const plain = "a".repeat(9000), wide = "\u4e2d" + "a".repeat(8999); let sum = 0, all = 0;
function put(s, at, t) { return s.slice(0, at) + t + s.slice(at + t.length); }
function first(s, t, from) { for (let i = from; i + t.length <= s.length; i++) if (s.startsWith(t, i)) return i; return -1; }
function last(s, t, from) { for (let i = Math.min(from, s.length - t.length); i >= 0; i--) if (s.startsWith(t, i)) return i; return -1; }
function note(got, want) { all++; sum = (sum * 31 + got + 7) % 1000003; if (got !== want) console.log("WRONG", got, want, all); }
const borders = [0, 1, 15, 16, 17, 4079, 4080, 4081, 4094, 4095, 4096, 4097, 4098, 4112, 8000];
for (const t of ["b", "bc", "bac", "b" + "a".repeat(30) + "c", "b" + "a".repeat(31) + "c", "b" + "a".repeat(38) + "c", "\u4e2e", "b\u4e2e"])
	for (const base of [plain, wide]) for (const from of [0, 3, 700]) for (const d of borders) {
		const at = from + d, s = put(base, at, t);
		note(s.indexOf(t, from), at); note(s.indexOf(t, at + 1), -1); note(s.includes(t, from) ? 1 : 0, 1);
		note(s.lastIndexOf(t, at + 5), at); note(s.lastIndexOf(t), at); note(s.lastIndexOf(t, at - 1), at ? -1 : 0);
		const end = s.length - t.length - d, q = put(base, Math.max(end, 1), t); note(q.lastIndexOf(t), Math.max(end, 1)); note(q.indexOf(t), Math.max(end, 1));
	}
console.log(all, sum);
// Two of them, one on each side of the border; parts of what is looked for in between; and nothing at all.
for (const base of [plain, wide]) for (const t of ["b", "bab", "b" + "a".repeat(34) + "b"]) {
	const s = put(put(put(base, 4000, t), 4097 + t.length, t), 8800, t), n = t.slice(0, -1) + "z";
	let from = 0, l = []; while ((from = s.indexOf(t, from)) >= 0) { l.push(from); note(from, first(s, t, from)); from++; }
	let back = s.length, m = []; while (back >= 0 && (back = s.lastIndexOf(t, back)) >= 0) { m.push(back); note(back, last(s, t, back)); back--; }
	console.log(l.join(), m.join(), s.indexOf(n), s.lastIndexOf(n), s.split(t).map(x => x.length).join(), s.replaceAll(t, "").length, s.replace(t, "-").indexOf("-"), s.indexOf("", 5000), s.indexOf("", 9999), s.lastIndexOf("", 4500), s.lastIndexOf(""));
}
// Texts of only two letters, so that nearly every place begins like what is looked for; in both widths, and what is looked for as a text of its own or as a piece.
{
	let seed = 7, two = ""; for (let i = 0; i < 9000; i++) { seed = (seed * 1103515245 + 12345) % 2147483648; two += seed & 65536 ? "a" : "b"; }
	const both = two + "\u4e2d", other = two.replaceAll("a", "\u4e2d"), l = [];
	for (const s of [two, both, other]) for (let k = 1; k < 21; k++) for (const [from, at] of [[0, 5], [30, 4090], [4000, 8960]]) {
		const t = s.slice(at, at + k), i = s.indexOf(t, from), j = s.lastIndexOf(t, at + 40); note(i, first(s, t, from)); note(j, last(s, t, at + 40)); note(s.indexOf(t + "\u4e2d"), first(s, t + "\u4e2d", 0)); l.push(i, j);
	}
	console.log(l.join(), all, sum);
}
// Pieces of a long text are views, and are gone through the same way.
const list = Array.from({ length: 3000 }, (_, i) => "n" + i * 7919 % 4001).join(","); let at = 0, n = 0, h = 0;
for (let i; (i = list.indexOf(",", at)) >= 0; at = i + 1) { n++; h = (h * 31 + i) % 1000003; } console.log(n, h);
const piece = list.slice(100, -100); console.log(piece.indexOf(list.slice(9000, 9040)), piece.indexOf(list.slice(100, 6000)), piece.lastIndexOf(list.slice(200, 260)), piece.indexOf(list), piece.indexOf("n1,"), piece.lastIndexOf("n1,"));
