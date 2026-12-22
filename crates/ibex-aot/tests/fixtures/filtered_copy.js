let own;
function select(source) {
    const out = {};
    for (const key in source) {
        if (own.call(source, key) && key !== "secret" && key !== "skip")
            out[key] = source[key];
    }
    return out;
}
own = Object.prototype.hasOwnProperty;
const source = {a: 1, secret: 2, b: 3};
for (let i = 0; i < 10; i++) {
    source.a = i;
    const copy = select(source);
    if (copy.a !== i || copy.b !== 3 || "secret" in copy) throw "wrong copy";
}
console.log(Object.keys(select(source)).join(), select({a: 1.25, b: 4}).a);
try { select({get x() {throw "getter";}}); } catch (e) { console.log(e); }
const parent = Object.create({c: 7});
parent.a = 5;
console.log(select(parent).a, select(parent).c);
own = function () { return false; };
console.log(Object.keys(select(source)).length);
