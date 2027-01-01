// Asked for in the last immediate: timers come before anybody looks if the program goes on.
setImmediate(() => { console.log("a"); setTimeout(() => console.log("yes"), 1).unref(); setImmediate(() => console.log("no")).unref(); const s = Date.now(); while (Date.now() - s < 5); });
