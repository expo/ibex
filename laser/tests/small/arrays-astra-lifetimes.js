'use strict'
const say = x => console.log(JSON.stringify(x))
const work = () => {
  let a = []
  for (let i = 0; i < 19; i++) a.push({ i, name: 'w' + i })
  return a[17].name
}
function temp(i) { return { i, word: 'prefix-fresh-' + i + '-suffix' } }
function observed(f) {
  try { say(f()) } catch (e) { console.log(e.name || String(e)) }
}

// Dropping the only reference in a predicate, including via a getter.
for (const name of ['filter', 'find', 'findLast', 'map', 'flatMap', 'some', 'every', 'forEach', 'findIndex', 'findLastIndex']) {
  let a = [temp(0), temp(1), temp(2)]
  let log = []
  Object.defineProperty(a, 1, { get() { return temp(7) }, configurable: true })
  const out = a[name](function (x, i, src) {
    log.push(i, x && x.i, src === a, this.v)
    if (log.length === 4) { delete a[i]; a.length = 2; a.extra = 8 }
    work()
    if (name === 'map') return temp(i + 10)
    if (name === 'flatMap') return [temp(i + 10), , temp(i + 20)]
    return i === 1
  }, { v: 91 })
  say([name, out, log, a.length])
}
for (const name of ['reduce', 'reduceRight']) {
  const src = { length: 4, get 0() { work(); return temp(0) }, get 1() { work(); return temp(1) },
    get 2() { work(); return temp(2) }, get 3() { work(); return temp(3) } }
  say(Array.prototype[name].call(src, (acc, x, i, list) => { work(); return temp(acc.i * 10 + x.i) }))
}
for (const name of ['pop', 'shift', 'reverse']) {
  let seq = []
  const a = new Proxy({ length: 3, 0: 0, 1: 1, 2: 2 }, {
    get(t, k) { work(); return k === 'length' ? t.length : temp(+k) },
    set(t, k, x) { work(); seq.push(k, x); t[k] = x; return true },
    deleteProperty(t, k) { work(); seq.push('del', k); delete t[k]; return true }
  })
  let r = Array.prototype[name].call(a)
  say([name, r === a ? 'self' : r, seq])
}

function* gen() {
  try { yield temp(1); yield temp(2); yield temp(3) }
  finally { work(); console.log('closed') }
}
const iterable = { get [Symbol.iterator]() {
  const capture = temp(99)
  return function () { work(); console.log('begin', capture.i); return gen() }
} }
function Destination(n) {
  work()
  const target = { initial: n }
  return new Proxy(target, {
    defineProperty(t, k, d) { work(); t[k] = d.value; return true },
    set(t, k, x) { work(); t[k] = x; return true }
  })
}
observed(() => Array.from.call(Destination, iterable, function (x, i) { work(); return temp(x.i + i + this.n) }, { n: 4 }))
observed(() => Array.from.call(Destination, iterable, x => { if (x.i === 2) throw 'mapped'; return x }))
observed(() => Array.from.call(Destination, { length: 2, get 0() { work(); return temp(4) }, get 1() { work(); return temp(5) } }))
observed(() => Array.of.call(Destination, temp(8), temp(9)))
class Bag extends Array { static get [Symbol.species]() { work(); return Destination } }
for (const name of ['slice', 'concat', 'map', 'filter', 'flat', 'flatMap', 'splice']) {
  observed(() => {
    let a = new Bag(temp(4), temp(5), temp(6))
    Object.defineProperty(a, '1', { configurable: true, get() { work(); return temp(18) } })
    if (name === 'splice') return a.splice(0, 3)
    if (name === 'concat') return a.concat([temp(9)])
    if (name === 'slice' || name === 'flat') return a[name]()
    return a[name]((x, i) => { work(); return name === 'filter' ? true : temp(x.i) })
  })
}
const deepest = () => new Proxy([temp(33)], {
  get(t, k) { work(); return t[k] },
  has(t, k) { work(); return k in t }
})
observed(() => [0, 1].flatMap(() => deepest()))
observed(() => [{ get length() { return 1 } }].flatMap(() => [temp(9), , temp(10)]))
observed(() => Array.prototype.map.call('long boxed string', (c, i, o) => { work(); return o.length + c }))
observed(() => Array.prototype.slice.call('a boxed text', {valueOf() { work(); return 2 }}))

// A short-lived separator, elements, locale methods and nested join links.
const view = i => ('123456789' + i + '-a-rather-long-substring-123456789').slice(8, -8)
const joinable = { length: 4, get 0() { work(); return { toString() { work(); return view(1) } } },
  get 1() { work(); return view(2) }, get 3() { work(); return view(3) } }
observed(() => Array.prototype.join.call(joinable, { toString() { return view(42) } }))
observed(() => Array.prototype.toLocaleString.call({ length: 2, get 1() { return {
  i: 73, get toLocaleString() { work(); return function () { work(); return this.i + '!' } }
} } }))
const recursive = [1, [2]]
recursive[1].push(recursive)
console.log(recursive.join('|'), recursive.toLocaleString())
recursive[1][0] = { toString() { work(); throw 'join' } }
observed(() => recursive.join())
recursive[1][0] = 2
console.log(recursive.join('|'))
observed(() => Array.prototype.toString.call({ get join() { work(); return function () { work(); return this.x } }, x: 4 }))
observed(() => Array.prototype.toString.call({ join: 4, get [Symbol.toStringTag]() { work(); return 'Sample' } }))

