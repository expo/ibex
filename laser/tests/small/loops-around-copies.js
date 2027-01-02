// Heap 40
// A loop collects between two copies, also if each of them takes hundreds of turns inside the library, and the loop only one.
const rows = Array.from({ length: 200 }, (_, i) => ({ id: i })); let sum = 0;
for (let k = 0; k < 4000; k++) { const c = structuredClone(rows); sum += c.length; } console.log(sum);
