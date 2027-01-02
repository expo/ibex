// JSON of objects that are in themselves or very deep, and of halves of characters.
const t = (f) => { try { console.log(f()) } catch (e) { console.log(e.name, e.message.split("\n")[0]) } };
const direct = {}; direct.prop = direct; t(() => JSON.stringify(direct));
const arr = []; arr.push(arr); t(() => JSON.stringify(arr)); const wide = { a: 1, l: [] }; for (let i = 0; i < 5; i++) wide.l.push(wide); t(() => JSON.stringify(wide));
let deep = null; for (let i = 0; i < 2000; i++) deep = { n: i, next: deep }; t(() => JSON.stringify(deep).length); t(() => JSON.stringify({ a: [[[[[1]]]]], b: { c: { d: [{}] } } }));
t(() => JSON.stringify(["\uD834", "\uDF06", "\uD834\uDF06", "\uD834\uD834\uDF06\uD834", "a\uDF06\uD834b", "\u2028é\u0001\n"])); t(() => JSON.stringify("\uD834"));
