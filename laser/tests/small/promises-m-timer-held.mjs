// What a timer has with it is only held by its object once its turn is over, and by the queue while nobody has the object.
const log = [], fill = n => { let l = []; for (let i = 0; i < n; i++) l.push({ i, s: "x" + i }); return l.length; };
const t = setTimeout(function (a, b) { log.push(JSON.stringify([a, b])); fill(3000); }, 1, { a: [1, 2] }, "te" + "xt".repeat(9));
setTimeout((a) => { fill(3000); log.push(JSON.stringify(a)); }, 1, { nobody: { has: ["it"] } });
setImmediate((a) => { fill(3000); log.push(JSON.stringify(a)); }, { now: [{}] });
let n = 0; const i = setInterval((a) => { fill(3000); log.push(JSON.stringify(a)); if (++n == 3) { clearInterval(i); fill(3000); log.push(JSON.stringify(a), i.hasRef()); } }, 1, { again: [3] });
setTimeout(() => { fill(9000); t.refresh(); fill(9000); }, 15);
(function look() { if (log.length < 9) setTimeout(look, 5); else console.log(log.sort().join("\n")); })();
