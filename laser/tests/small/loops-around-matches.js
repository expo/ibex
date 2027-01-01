// Heap 40
// The same with regular expressions, which take a turn for each place where they try.
const t = Array.from({ length: 600 }, (_, i) => "word" + i).join(" "); let sum = 0;
for (let k = 0; k < 2500; k++) { const c = t.match(/w(o)rd/g); sum += c.length; } console.log(sum);
for (let k = 0; k < 1500; k++) { const c = [...t.matchAll(/w(o)rd/g)]; sum += c.length; } console.log(sum);
for (let k = 0; k < 2500; k++) { const c = t.replace(/o/g, (x) => x + x); sum += c.length; } console.log(sum);
