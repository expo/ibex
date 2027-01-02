// Heap 700
// Compiled code that makes a text longer than a text can be throws, and what comes after it doesn't run.
const up = (s) => { const r = s.toUpperCase(); console.log("made", r.length); return r; }, down = (s) => { const r = s.toLowerCase(); console.log("made", r.length); return r; };
up("abc"); up("straße"); down("ABC");
const s = "\u00df".repeat(268435445); try { up(s); } catch (e) { console.log(e.name, e.message); }
console.log(down(s) === s, up("a".repeat(178956963)).at(-1));
