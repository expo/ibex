// x-error-stack-getter-throws.js
// Reading error.stack when `name` or `message` getter throws must propagate the exception, not swallow it.
const e1 = new Error("msg");
Object.defineProperty(e1, "name", { get() { throw new RangeError("boom"); } });
try { console.log("name:", e1.stack.split("\n")[0]); } catch (err) { console.log("name caught:", err.name, err.message); }

const e2 = new Error("msg");
Object.defineProperty(e2, "message", { get() { throw new RangeError("boom2"); } });
try { console.log("msg:", e2.stack.split("\n")[0]); } catch (err) { console.log("msg caught:", err.name, err.message); }
