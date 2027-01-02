// Ends with 1
setTimeout(() => console.log("no 0"), 9); try { setTimeout(() => { throw new RangeError("from a timer"); }, 1); await new Promise(() => {}); } catch { console.log("no 1"); } console.log("no 2");
