// Asked for in the last timer: for the next turn, and there is none. The 60 ms are longer than Node takes to start: a timer that is due by then gets one more turn.
setTimeout(() => { console.log("a"); setImmediate(() => console.log("no")).unref(); setTimeout(() => console.log("no"), 1).unref(); const s = Date.now(); while (Date.now() - s < 5); }, 60);
