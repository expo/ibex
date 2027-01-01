// Ends with 1
// What another job throws ends the program, also in the middle of a `try` with an `await` at the top.
try { process.nextTick(() => { console.log("tick"); throw new Error("from a tick"); }); await new Promise(r => setTimeout(r, 5)); console.log("no 1"); } catch { console.log("no 2"); } finally { console.log("no 3"); } console.log("no 4");
