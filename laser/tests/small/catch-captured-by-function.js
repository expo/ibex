// A function that stands in the block of a `catch` changes what was caught
function f() {
  try { throw 42 } catch (p) {
    function swap() { const x = p; p = 0; return x }
    return [swap(), p, swap()].join()
  }
}
console.log(f())
function g(all) {
  const l = []
  for (const x of all) try { throw x } catch (p) { l.push(next); function next() { return p++ } }
  return l.map(n => n() + n()).join()
}
console.log(g([1, 5]))
function h() {
  try { throw { a: 1, b: [2, 3] } } catch ({ a, b: [c, d = 4, e = 5] }) {
    more()
    function more() { a += c; e *= d }
    return [a, c, d, e].join()
  }
}
console.log(h())
async function k() { try { await Promise.reject(7) } catch (p) { function up() { p += 1 } up(); await 0; up(); return p } }
k().then(x => console.log(x))
try { throw 1 } catch (p) { function top() { return p += 1 } console.log(top(), p) }
