// Ends with 1
async function f() { try { await 1; await g(); } finally { console.log("not over yet"); } } async function g() { await 2; }
try { setImmediate(() => { throw { not: "an error" }; }); await f(); await new Promise(() => {}); } catch { console.log("no 1"); } finally { console.log("no 2"); }
