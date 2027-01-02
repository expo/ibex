var odd = 1 < 2;

class Reader {
  constructor(text) { this.text = text; this.pos = 0; this.end = text.length; this.line = 1; this.value = undefined; this.stack = []; this.bytes = new Uint8Array(16); this.words = new Uint32Array(this.bytes.buffer, this.bytes.byteOffset, 4); this.opts = { deep: false, name: "r" }; }
  next() { return this.pos < this.end ? this.text.charCodeAt(this.pos++) : -1; }
  peek(n = 0) { return this.text.charCodeAt(this.pos + n); }
  word() { let s = this.pos; while (this.pos < this.end && this.peek() > 64) this.pos++; return this.text.slice(s, this.pos); }
  number() { let n = 0, c; while ((c = this.peek()) >= 48 && c <= 57) { n = n * 10 + c - 48; this.pos++; } return this.done("number", n); }
  done(type, value) { this.type = type; this.value = value; this.last = this.pos; return this; }
  quoted() { const q = this.next(); let s = "", c; while ((c = this.next()) !== q) { if (c < 0) throw new SyntaxError("open text at " + this.where()); if (c === 92) c = this.next(); s += String.fromCharCode(c); } return this.done("text", { raw: q, cooked: s }); }
  where() { return `${this.line}:${this.pos}`; }
  list() { this.stack.push("["); const l = []; this.pos++; while (this.peek() !== 93) { l.push(this.item()); if (this.peek() === 44) this.pos++; } this.pos++; this.stack.pop(); this.depth = Math.max(this.depth ?? 0, this.stack.length); return l; }
  item() { const c = this.peek(); if (c === 91) return this.list(); if (c === 34) return this.quoted().value.cooked; if (c >= 48 && c <= 57) return this.number().value; return this.word(); }
  mix(n) { for (let r = 0; r < n; r++) { for (let i = 0; i < this.bytes.length; i++) this.bytes[i] = this.bytes[i] * 3 + i + r; stir(this.words, r); } return hex(this.words); }
  borrow(other) { return other.where.call(this) + where2.call(this) + this.sum(...this.bytes.subarray(0, 3)); }
  sum(...l) { let s = 0; for (const x of l) s += x; return s; }
  get rest() { return this.text.slice(this.pos); } set rest(t) { this.text = t; this.pos = 0; this.end = t.length; }
  *chars() { while (this.pos < this.end) yield this.next(); return "end"; }
  async later(x) { this.value = x; const y = await x; this.value = y; return this.value; }
  static of(t) { return new this(t); }
  #hidden = 1; secret(n) { this.#hidden += n; return this.#hidden; }
  copy(to) { to ||= new Reader(this.text); for (const k of Object.keys(this)) if (typeof this[k] !== "object") to[k] = this[k]; to.bytes.set(this.bytes); return to; }
  wrong() { return this.missing.x; }
}
function where2() { return this.pos + ":" + this.line; }
function stir(w, r) { for (let i = 0; i < w.length; i++) { const a = w[i], b = w[(i + 1) % w.length]; w[i] = rot(a ^ b, r + 1) + r; } }
function rot(x, n) { return (x << n) | (x >>> (32 - n)); }
function hex(w) { let s = ""; for (let i = 0; i < w.length; i++) s += w[i].toString(16).padStart(8, "0"); return s; }
class Deep extends Reader { constructor(t, k) { super(t); this.k = k; } where() { return "deep " + super.where() + this.k; } item() { this.items = (this.items | 0) + 1; return super.item(); } }
class Text extends Reader { word() { return super.word().toUpperCase(); } }
let n = 0;
for (let i = 0; i < 3000; i++) { const r = new Reader("abc def" + i); while (r.next() >= 0) n++; r.pos = 0; n += r.word().length; const d = new Deep("xyz", i); n += d.next(); const t = new Text("hey"); n += t.peek(); }
console.log(n);
if (odd) {
  const t = '[1,22,["a","b\\"c",[xyz,333]],4]', show = f => { try { console.log(f()); } catch (e) { console.log(e.name + ": " + e.message); } };
  for (const C of [Reader, Deep, Text]) for (let k = 0; k < 40; k++) {
    const say = k % 13 === 12 ? show : f => f(), r = new C(t, k); let l;
    say(() => JSON.stringify(l = r.item())); say(() => [r.pos, r.depth, r.type, JSON.stringify(r.value), r.last, r.stack.length, r.items].join()); say(() => r.mix(k)); say(() => r.borrow(new Reader("q"))); say(() => r.secret(k)); say(() => r.rest); r.rest = "new text " + k; say(() => r.rest + r.end); say(() => [...r.chars()].length); say(() => r.where()); say(() => Object.keys(r.copy()).join()); say(() => r.copy(new Deep("zz", 1)).where());
  }
  show(() => new Reader('"abc').quoted()); show(() => new Reader("").wrong()); show(() => Reader.prototype.where.call({ line: "x", pos: null })); show(() => Reader.prototype.next.call({ pos: 0, end: 3, text: "abc" })); show(() => Reader.prototype.next.call(undefined)); show(() => Reader.prototype.list.call({ stack: [], pos: 0, peek() { return 93; } }).length); show(() => Reader.prototype.mix.call({ bytes: [1, 2, 3], words: [1.5, "2"] }, 2)); show(() => Reader.prototype.secret.call({}, 1));
  const f = new Reader("frozen 12"); Object.freeze(f); show(() => f.next()); show(() => f.word()); const g = new Reader("12 34"); g.peek = () => 53; g.end = 2; show(() => { let i = 0; g.done = function (a, b) { return a + b; }; g.peek = () => i++ < 3 ? 49 : 0; return g.number(); });
  const v = new Reader("view"); structuredClone(v.bytes, { transfer: [v.bytes.buffer] }); show(() => v.mix(2)); show(() => v.bytes.length + v.words.length);
  const h = new Reader("12"); h.pos = "1"; show(() => h.number().value + typeof h.pos); const j = new Reader("77"); j.bytes = null; show(() => j.mix(1)); show(() => j.number().value);
  console.log(await new Reader("a").later(5), await new Reader("a").later(Promise.resolve("x")));
}
