// A timer that always asks for the next one, which is due at once, leaves the immediates their turn.
const l = []; let n = 0; const wait = () => { const s = Date.now(); while (Date.now() - s < 3); };
(function next() { l.push("t" + n); if (n++ < 5) setTimeout(next, 1); else setImmediate(() => console.log(l.join(" "))); setImmediate(() => l.push("i")); wait(); })();
