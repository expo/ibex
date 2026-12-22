function walk(query, matrix, limit, key, row, width) {
    for (let p = 0; p < key.length; ++p, ++row) {
        const letter = key[p];
        const here = width * row;
        const above = here - width;
        let best = matrix[here];
        const begin = Math.max(0, row - limit - 1);
        const end = Math.min(width - 1, row + limit);
        for (let col = begin; col < end; ++col) {
            const mismatch = letter !== query[col];
            const sub = matrix[above + col] + +mismatch;
            const del = matrix[above + col + 1] + 1;
            const ins = matrix[here + col] + 1;
            const cost = matrix[here + col + 1] = Math.min(sub, del, ins);
            if (cost < best) best = cost;
        }
        if (best > limit) return best;
    }
    return row;
}
const xs = new Uint8Array(36);
const view = new Uint8Array(xs.buffer, 3, 30);
const seen = [];
for (let k = 0; k < 4; ++k) {
    xs.fill(255);
    seen.push(walk("abcd", view, 2, "xx", 1, 5), xs[3], xs[9], xs[10], xs[11], xs[12]);
}
xs.fill(0);
seen.push(walk("abdc", view, 3, "abc", 1, 5), view.join(":"));
seen.push(walk("x水", view, 2, "水", 1, 3), walk("ab", new Uint16Array(12), 1, "a", 1, 3));
const max = Math.max, min = Math.min;
let calls = 0;
Math.max = (a, b) => { calls++; return a + 1 };
seen.push(walk("abcd", view, 1, "x", 1, 5), calls);
Math.max = max.bind(null, 2);
seen.push(walk("abcd", view, 1, "y", 1, 5), view[6]);
Math.max = max;
const desc = Object.getOwnPropertyDescriptor(Math, "min");
Object.defineProperty(Math, "min", { configurable: true, get() {
    if (++calls === 4) throw 42;
    return min;
}});
try { walk("abcd", view, 2, "z", 1, 5); } catch (e) { seen.push(e, calls); }
Object.defineProperty(Math, "min", desc);
const key = {length:1, get 0() { calls++; return "a"; }};
seen.push(walk("abc", view, 1, key, 1, 4), calls);
globalThis.answer = seen.join(",");
