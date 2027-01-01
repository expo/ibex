// String.fromCharCode(...list) for lists of every kind, also where the prototypes or the list itself have a say.
const say = (...a) => console.log(...a);
const bytes = [72, 105, 33], wide = [0x20ac, 0x3b1, 65], odd = [65.7, -1, 65536 + 66, NaN], mixed = ["67", 68, true], none = [];
for (let i = 0; i < 3; i++) say(String.fromCharCode(...bytes), String.fromCharCode(...wide), String.fromCharCode(...none).length);
say([...String.fromCharCode(...odd)].map((c) => c.charCodeAt(0)).join(), [...String.fromCharCode(...mixed)].map((c) => c.charCodeAt(0)).join());
const holes = [97, , 98]; say([...String.fromCharCode(...holes)].map((c) => c.charCodeAt(0)).join());
const many = []; for (let i = 0; i < 50000; i++) many.push(32 + i % 90); const s = String.fromCharCode(...many); say(s.length, s.slice(0, 20), s.slice(-20));
say(String.fromCharCode(...new Uint8Array([79, 75])), String.fromCharCode(...new Set([49, 50])), String.fromCharCode(...Object.freeze([51, 52])));
const own = [80, 81]; own[Symbol.iterator] = function* () { yield 90; }; say(String.fromCharCode(...own));
Array.prototype[1] = 99; say(String.fromCharCode(...[97, , 98])); delete Array.prototype[1];
const next = Object.getPrototypeOf([][Symbol.iterator]()), was = next.next; next.next = function () { const r = was.call(this); if (!r.done) r.value++; return r; };
say(String.fromCharCode(...bytes)); next.next = was; say(String.fromCharCode(...bytes));
