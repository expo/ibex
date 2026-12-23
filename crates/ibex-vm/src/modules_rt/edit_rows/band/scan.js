function scan(query, matrix, limit, keys, start, width, sentinel, visit) {
    outer: for (const key of keys) {
        if (key === sentinel) {
            visit("empty", start);
        } else {
            let row = start;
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
                if (best > limit) continue outer;
            }
            visit(key, row);
        }
    }
}
const seen = [];
const matrix = new Uint8Array(25);
matrix.fill(8);
for (let i = 0; i < 5; ++i) matrix[i] = matrix[i * 5] = i;
function visit(k, row) { seen.push(k + "=" + row) }
const keys = new Map();
for (const k of ["x", "y", "dead", "q", "", "a", "az", "ab", "abcd", "z"]) keys.set(k, 1);
keys.delete("dead");
scan("abcd", matrix, 0, keys.keys(), 1, 5, "", visit);
seen.push(matrix.join(":"));

// After consuming a sibling, stay on that key if its indexed read throws.
const bad = { length: 1, get 0() { seen.push("getter"); throw 42 } };
const changed = new Map();
for (const k of ["a", "x", "b", "y", "c", "z", bad, "later"]) changed.set(k, 1);
const iter = changed.keys();
try {
    scan("abcd", matrix, 0, iter, 1, 5, "", (key, row) => {
        visit(key, row);
        changed.delete("b");
        for (let n = 0; n < 24; ++n) changed.set("z" + n, 1);
    });
} catch (e) {
    seen.push(e, iter.next().value);
}

// The generic iterator retains all observable next and return calls.
let cursor = 0;
const custom = {
    [Symbol.iterator]() { return this; },
    next() { return {value: ["x", "y", bad][cursor++], done: cursor > 3}; },
    return() { seen.push("close"); return {}; }
};
try { scan("abcd", matrix, 0, custom, 1, 5, "", visit); }
catch (e) { seen.push(e, cursor); }
scan("abcd", matrix, 0, ["x", "ab", "水", "x"], 1, 5, "x", visit);

const many = new Map();
for (let i = 0; i < 74; ++i) many.set("x" + i, 1);
many.set("a", 1);
many.set("水", 1);
many.set("z", 1);
const rest = many.keys();
scan("abcd", matrix, 0, rest, 1, 5, "", visit);
seen.push(rest.next().done);
// The rejected key commits. Leave the following charged step to Rust.
const sparse = new Map();
sparse.set("zz", 1);
for (let i=0;i<128;++i) sparse.set("no"+i,1);
sparse.set("a", 1);
const remaining = sparse.keys();
for (let i=0;i<128;++i) sparse.delete("no"+i);
let count = 0;
scan("abcd", matrix, 0, remaining, 1, 5, "", k => {
    if (k !== "a") throw "unexpected key";
    ++count;
});
if (!remaining.next().done || count !== 1) throw "consumed key";
globalThis.answer = seen.join(",");
