// Texts of all lengths in JSON, with each character that has to be written in another way at each place.
const odd = ['"', "\\", "\n", "\u0000", "\u001f", "\u007f", "\u0080", "é", "ÿ", "Ā", "\ud83d\ude00", "\ud800", " ", "/"];
let sum = 0; const add = (s) => { for (let i = 0; i < s.length; i++) sum = (sum * 31 + s.charCodeAt(i)) % 1000000007; };
for (let n = 0; n < 40; n++) {
  const plain = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGH".slice(0, n);
  add(JSON.stringify(plain)); if (JSON.parse(JSON.stringify(plain)) !== plain) console.log("plain", n);
  for (const c of odd) for (let at = 0; at <= n; at += n > 20 ? 3 : 1) {
    const s = plain.slice(0, at) + c + plain.slice(at), o = { [s]: s, l: [s, at] }, t = JSON.stringify(o), b = JSON.parse(t);
    add(t); if (b[s] !== s || b.l[0] !== s || b.l[1] !== at) console.log("wrong", n, at, JSON.stringify(c));
  }
}
console.log(sum);
for (const t of ['"abc', '"abcdefgh', '"abcdefghi\n"', '"\u0001"', '{"abcdefghij', '"a\\', '"abcdefg\\u12', '"\t"', '["12345678", "1234567"', '"é\u00ff"']) { try { console.log(JSON.parse(t).length); } catch (e) { console.log(e.name); } }
