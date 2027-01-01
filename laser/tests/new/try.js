// Exceptions: what is caught, what variables hold by then, and code that runs in any case.
function f(n) { if (n > 2) throw new Error("big " + n); return n }
function a(n) { let x = 0; try { x = 1; x = f(n); x = 5 } catch (e) { return [x, e.message, e instanceof Error] } return x }
console.log(a(1), a(3));
function b(n) { const log = []; try { log.push("try"); if (n == 1) return log; if (n == 2) throw 7; log.push("end") } catch (e) { log.push("caught " + e); if (n == 2) return log.concat("ret") } finally { log.push("finally") } log.push("after"); return log }
console.log(b(0), b(1), b(2));
function c() { for (let i = 0; i < 5; i++) { try { if (i == 1) continue; if (i == 3) break; console.log("i", i) } finally { console.log("fin", i) } } return "done" }
console.log(c());
function d() { try { return "a" } finally { return "b" } }
function e() { l: try { return "a" } finally { break l } return "c" }
function g() { try { throw 1 } finally { return "swallowed" } }
console.log(d(), e(), g());
function h() { try { try { throw new TypeError("inner") } finally { console.log("inner finally") } } catch (e) { console.log(e.name, e.message); try { throw e } catch (e2) { return e2 === e } } }
console.log(h());
try { null.x } catch (e) { console.log(e instanceof TypeError, e.message) }
try { undefined.foo.bar } catch (e) { console.log(e.name + ": " + e.message) }
try { notThere } catch (e) { console.log(e.name + ": " + e.message, e instanceof ReferenceError) }
try { let q = 1; q() } catch (e) { console.log(e.name) }
try { new Array(-1) } catch (e) { console.log(e.name + ": " + e.message) }
try { throw { code: 5 } } catch ({ code, other = "none" }) { console.log(code, other) }
try { throw 1 } catch { console.log("no binding") }
let depth = 0;
function deep() { depth++; deep() }
try { deep() } catch (e) { console.log(e instanceof RangeError, e.message, depth > 1000) }
const cause = new Error("outer", { cause: "why" });
console.log(cause.cause, "cause" in new Error("x"), Object.keys(cause));
class MyError extends Error { constructor(m, code) { super(m); this.name = "MyError"; this.code = code } get twice() { return this.code * 2 } }
try { throw new MyError("mine", 21) } catch (e) { console.log(e instanceof MyError, e instanceof Error, e.message, e.code, e.twice, String(e), e.name, Object.prototype.toString.call(e)) }
function k(list) { let sum = 0; for (const x of list) { try { if (x < 0) throw x; sum += x } catch (n) { sum += -n * 100 } } return sum }
console.log(k([1, -2, 3, -4]));
function m() { let r = ""; outer: for (const a of [1, 2, 3]) { for (const b of [1, 2, 3]) { try { if (b == 2) continue outer; if (a == 3) break outer; r += a + ":" + b + " " } finally { r += "f " } } } return r }
console.log(m());
let caught = 0;
for (let i = 0; i < 1000; i++) { try { if (i % 3 == 0) throw i; } catch (e) { caught += e } }
console.log(caught);
const err = new AggregateError([new Error("a"), 2], "several"); console.log(err.message, err.errors.length, err instanceof AggregateError);
function order() { const out = []; try { out.push(1); try { out.push(2); throw "x" } catch (e) { out.push(e); throw "y" } finally { out.push(3) } } catch (e) { out.push(e) } finally { out.push(4) } return out.join() }
console.log(order());
console.log((() => { let v = 1; try { v = 2; return v } finally { v = 3 } })());
