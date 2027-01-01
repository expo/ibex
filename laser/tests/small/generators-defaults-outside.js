// The defaults of a generator and its body use the same variable from outside. Found by the comparison with the bytecode stage in Laser S.
function main(a) { function* g(x = a.u) { yield a.v + x } return g }
console.log([...main({ u: 1, v: 2 })()], [...main({ u: 1, v: 2 })(5)]);
function two(a, b) { function* g(x = a.u, y = b.w) { yield a.v + x; yield b.w + y; yield a.u } return g }
console.log([...two({ u: 1, v: 2 }, { w: 7 })()], [...two({ u: 1, v: 2 }, { w: 7 })(5, 6)]);
async function* h(a) { const k = async function* (x = a.u) { yield a.v + x; await 0; yield a.v }; yield* k(); yield* k(3) }
(async () => { const l = []; for await (const x of h({ u: 10, v: 20 })) l.push(x); console.log(l) })();
