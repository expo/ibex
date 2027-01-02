// The first time that a compiled program asks for may be the first thing that it does at all.
const first = performance.now(), up = process.uptime();
let later = first; while (later - first < 3) later = performance.now();
console.log(first >= 0 && first < 60000, up >= 0 && up < 60, later - first < 1000);
setTimeout(() => console.log(performance.now() >= later && performance.now() < 60000), 1);
