// What stands in for a missing part of a pattern runs between two steps of the iterator. A getter in it can change what the next step gives.
let z = 0
function* g() { yield undefined; yield z }
const o = { get x() { z = 1; return 42 } }
{ let [x = o.x, y] = g(); console.log(x, y) }
{ z = 0; let a, b; [a = o.x, b] = g(); console.log(a, b) }
{ z = 0; let [x = [o.x], y] = g(); console.log(x[0], y) }
{ z = 0; let [x = { q: o.x }, y] = g(); console.log(x.q, y) }
function f([x = o.x, y]) { return x + ' ' + y }
z = 0; console.log(f(g()))
for (const [x = o.x, y] of [(z = 0, g())]) console.log(x, y)
console.log((([x = o.x, y = o.x]) => [x, y].join())([undefined]))
