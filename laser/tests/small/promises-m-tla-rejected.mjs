// Ends with 1
try { setTimeout(() => { Promise.reject(new Error("nobody waits for it")); }, 1); for await (const x of (async function* () { yield 1; await new Promise(() => {}); })()) console.log(x); } catch (e) { console.log("no 1", e.message); } console.log("no 2");
