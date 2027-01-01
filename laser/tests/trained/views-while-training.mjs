// A training run collects nothing, as its notes know objects by their places. But for a buffer with several views that is given away, somebody has to go over everything that is alive.
const made = [];
const part = i => { const b = new ArrayBuffer(16); const r = new Uint8Array(b, 2, 8); r.other = new Uint8Array(b, 1); r[0] = i; return r; };
class Point { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } }
let all = 0;
for (let i = 0; i < 300; i++) {
  const r = part(i), lost = { name: 'lost' + i, list: [i, i + 1, String(i)] };
  r.buffer.transfer();
  const p = new Point(i, lost.list.length), q = { ['k' + i % 7]: i, text: 'x'.repeat(i % 50) };
  if (i % 3 === 0) made.push(p, q);
  all += r.length + r.other.length + p.sum() + q.text.length;
}
console.log(all, made.length, made.map(x => x.x ?? x.text.length).join());
