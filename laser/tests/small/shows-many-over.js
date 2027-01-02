// Heap 3500
// over in console.lsr holds all arguments once more, and has to ask first whether there is room for them.
console.log = (...a) => {}; const l = Array(9000000).fill(7);
try { console.group(...l); } catch (e) { console.error(e.name); }
