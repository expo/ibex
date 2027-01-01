// An interval gets its next turn after the timers that its function made.
const log = []; let n = 0;
const id = setInterval((a) => { log.push("i" + a + n); setTimeout((k) => log.push("t" + k), 1, n); if (++n === 4) clearInterval(id); }, 1, "x");
const other = setInterval(() => { log.push("never"); }, 1); clearInterval(other);
let m = 0; const again = setInterval(() => { if (++m === 3) { clearTimeout(again); setTimeout(() => { console.log(log.join(" ")); console.log(m); }, 40); } }, 2);
