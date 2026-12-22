// Distinct field names, one callback body, no capture or receiver.
function byLeft(a, b) { return a.left - b.left; }
function byRight(a, b) { return a.right - b.right; }
function pass(rows, compare, i = 0) {
  do {
    const old = rows[i], next = rows[i + 1];
    rows[i] = next;
    rows[i + 1] = old;
    if (compare(old, next) > 0) {
      rows[i] = old;
      rows[i + 1] = next;
    }
    ++i;
  } while (i < rows.length - 1);
  return rows[i].id;
}

const power = Math.pow;
class Writer {
  constructor() {
    this.total = 0;
    this.values = new Uint32Array(67);
  }
  square(x) { return power(x, 2); }
  fill(i = 0) {
    do {
      this.values[i] = i;
      this.values[i] = i + 1;
      ++this.total;
      if (this.square(i) > 4225) break;
      ++i;
    } while (i < this.values.length);
    return this.total + i;
  }
}

const rows = [];
for (let j = 0; j < 67; ++j) rows.push({id: j, left: j % 5, right: 100 - j});
console.log(pass(rows, byLeft), pass(rows, byRight), rows[0].id, rows[65].id);
const writer = new Writer();
console.log(writer.fill(), writer.total, writer.values[66]);
let seen = 0;
Object.defineProperty(rows[3], "left", { get(){ ++seen; throw 97; } });
try { pass(rows, byLeft); }
catch (e) { console.log("caught", e, seen, rows[2].id, rows[3].id); }
writer.square = function(i) { if (i === 4) throw 13; return i; };
try { writer.fill(); }
catch (e) { console.log("changed", e, writer.total, writer.values[4]); }
delete rows[2];
try { pass(rows, byRight); }
catch (e) { console.log("hole", rows[1] === undefined, rows[2].id); }
