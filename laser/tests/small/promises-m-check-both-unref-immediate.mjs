// An unreffed setImmediate should not keep the event loop alive (and should not run when nothing else keeps the loop alive).
setImmediate(() => console.log("unreffed immediate ran")).unref();
console.log("end");
