// The message of an error next to objects whose `message` is something else: both are read in the same places
const late = !!process.env.LATE, log = []; class T { constructor(e) { this.err = e ?? null; } } const msg = (t) => t.err ? t.err.message : "none"; const plain = (e) => e.message;
const mk = (i) => i % 5 === 0 ? new Error("made " + i) : i % 5 === 1 ? { message: i } : i % 5 === 2 ? new Error("e") : i % 5 === 3 ? { message: null } : new Error(String(i / 3));
const kept = []; for (let i = 0; i < 400; i++) { const t = new T(mk(i)); if (i % 7 === 0) kept.push(t); log.push(msg(t)); }
let junk = []; for (let i = 0; i < 3000; i++) junk.push("x" + i, [i]); junk = null; console.log(log.join(), kept.map(msg).join());
const l = [new T(new Error("e")), new T(), new T({ message: 5 })]; let n = 0; for (let i = 0; i < 300; i++) n += String(msg(l[i % 3])).length; if (late) l.push(new T(new TypeError("t")), new T({ message: undefined })); console.log(n, l.map(msg).join());
const e = new Error("first"); if (late) e.message = 7; console.log(plain(e), plain({ message: [1, 2] }), typeof plain(new Error(12)), plain(new Error(1.5)), plain(new Error(true)), JSON.stringify(new Error("j")), Object.keys(new Error("k")).length, String(new Error("s")));
try { throw new Error("thrown " + n); } catch (x) { console.log(plain(x), x instanceof Error, x.message.length); } const errs = []; for (let i = 0; i < 50; i++) try { if (i % 2) throw new Error("no " + i); else throw { message: i }; } catch (x) { errs.push(x.message); } console.log(errs.join());
