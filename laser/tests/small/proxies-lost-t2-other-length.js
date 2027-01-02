// The new length of a list that can't grow is asked for its number twice as often as it should be
let k = 0; const a = Object.preventExtensions([1, 2, 3]);
a.length = { valueOf() { k++; return 2; } }; console.log(a.length, k);
