// The rest of the program runs in the turn that ended the wait.
await new Promise(r => setImmediate(r)); console.log("a"); setTimeout(() => console.log("yes"), 1).unref(); setImmediate(() => console.log("no")).unref(); const s = Date.now(); while (Date.now() - s < 5);
