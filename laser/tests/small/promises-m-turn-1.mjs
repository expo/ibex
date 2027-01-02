// An immediate that doesn't keep the program running waits as long as the loop does, and still comes before the timer that ends the wait.
const s = performance.now(), l = []; setImmediate(() => l.push("immediate " + (performance.now() - s > 25))).unref(); setTimeout(() => { l.push("timer"); setImmediate(() => console.log(l.join())); }, 30);
