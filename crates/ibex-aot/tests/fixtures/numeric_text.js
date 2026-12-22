function pair(a, b) { return `${a}:${b}`; }
function render(t, p) { return `n=${Math.round(t * 3)}; ${Math.max(1, p.length - 1)}`; }
function last(a, b, c, d, e) { return `${a}:${e}`; }
function escaped(a, b) {
    const x = `${a},${b}`;
    return [x, x.length];
}
const out = [];
for (let i = 0; i < 10; i++) {
    pair(i, i + 1);
    render(i, [i]);
    last(i, 0, 0, 0, i);
}
out.push(pair(-0, -100), pair(-2147483648, 2147483647),
         pair(8, 3.125), pair(NaN, Infinity), pair(2147483648, 9));
out.push(last(1, 2, 3, 4, 5));
let hits = 0;
const probe = {toString() { ++hits; return "obj"; }};
out.push(pair(10, probe), hits, render(-0.5, [1, 2, 3, 4]),
         render(2, {get length() { ++hits; return 5; }}), hits);
try { pair(5, {toString() { ++hits; throw "stop"; }}); }
catch (e) { out.push(e, hits); }
if (!Object.isFrozen(Math)) {
    const max = Math.max;
    Math.max = max.bind(null, 12);
    out.push(render(1.5, []));
    Math.max = max;
    const round = Math.round;
    Math.round = x => { ++hits; return x + 1; };
    out.push(render(2, [1, 2]), hits);
    Math.round = round;
}
console.log(out.join("|"));
