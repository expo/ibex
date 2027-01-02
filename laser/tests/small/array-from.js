// Array.from() on text, arrays, iterators and things that have no elements.
function a(p) { console.log(Array.from(p).join()) } a("abc"); a([1, 2]);
function b(p) { console.log(Array.from(p, (x, i) => i).join()) } b("abc");
function c(p) { try { console.log(Array.from(p).join()) } catch (e) { console.log(e.name) } } c("ab"); c(undefined); c(5);
function d() { console.log(Array.from("").length, Array.from([]).length, Array.from([], (x) => x).length) } d();
const it = [1, 2][Symbol.iterator](); console.log([...it].length);
