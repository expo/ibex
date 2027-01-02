// Private methods on a Proxy, and numbers from text in all forms.
const log = []; class ProxyBase { constructor() { return new Proxy(this, { get(o, p) { log.push(p); return o[p] } }) } }
class Test extends ProxyBase { #f() { return 3 } get #g() { return 4 } method() { return this.#f() + this.#g } } const t = new Test(); console.log(t.method(), log.join());
for (const s of ["0x1F", "0b101", "0o17", "0xffffffffffffffffffff", "0x1fffffffffffff8", "0x", "-0x10", "+5", "--5", "+-5", "1e3", "1e", ".", ".5", "5.", "-", "", " ", "Infinity", "-Infinity", "infinity", "1_000", "5\0", "0b12", "0xg", "12px", "\u00a07\ufeff", "1".repeat(500), "0".repeat(600) + "1", "0." + "0".repeat(450) + "1e450", "\u0660", "-0"]) console.log(Number(s), 1 / +s);
