'use strict'
const work = () => Array.from({length: 13}, (_, i) => ({i}))[4].i
const say = x => console.log(JSON.stringify(x))
for (let n of [0, 1, 2, 3, 7, 8, 9, 15, 16, 17, 33, 71, 200]) {
  let a = Array.from({length:n}, (_, i) => ({i, k: i * 37 % 11}))
  let b = a.toSorted((x, y) => { work(); return { valueOf() { work(); return x.k - y.k } } })
  say(b.map(x => x.i))
  let flip = 0
  const c = a.toSorted(() => (++flip * 193 % 31) - 12)
  say(c.map(x => x.i).sort((x, y) => x - y))
  const d = a.toSorted(() => NaN)
  say(d.map(x => x.i))
  let first = true
  a.sort((x, y) => {
    if (first) { first = false; a.length = 0; work(); a.tag = 'tag' }
    return x.k - y.k
  })
  say([a.map(x => x.i), a.tag])
}
let a = [{toString() { work(); return 'abcdefghij111xyz'.slice(1,-1) }},
  {toString() { work(); return 'abcdefghij000xyz'.slice(1,-1) }}]
const first = a[0]
console.log(a.sort()[1] === first)
let x = [10, 2, 9, -3, , undefined, null, NaN, 'a', 'β', '🌏', '💧', '\udc00', '\ud800', 'b'.repeat(19), 2n, -0]
for (const name of ['toSorted', 'sort']) {
  const y = x[name]()
  say([y.map(z => typeof z + ':' + String(z)), Object.keys(y)])
}
let target = [4, 3, 2, 1], seen = [], throwing = [4, 3, 2, 1]
try { throwing.sort((x,y) => { work(); throw 7 }) } catch (e) { say([e, throwing]) }
let once = true
target.sort((x,y) => {
  if (once) { once = false; Object.defineProperty(target, 2, { get() { return 12 }, set(z) { work(); seen.push(z) } }) }
  return x - y
})
say([target, seen])
const floats = new Float64Array([0, -0, 3, NaN, -4, -0, NaN, 9, -Infinity, Infinity, 1])
say(Array.from(floats.sort(), v => Object.is(v, -0) ? '-0' : String(v)))
say(Array.from(new BigInt64Array([5n,1n,0n,-2n,2n,3n,1n,2n,9n,4n]).sort(), String))

