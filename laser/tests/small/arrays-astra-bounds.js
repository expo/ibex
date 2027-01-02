'use strict'
const show = a => JSON.stringify([a.length, Object.keys(a), Array.from(a, x => String(x))])
function check(name, body) {
  try { console.log(name, body()) } catch (e) { console.log(name, e.name || String(e)) }
}
for (const name of ['fill', 'slice', 'toSpliced', 'splice', 'includes', 'indexOf', 'lastIndexOf', 'copyWithin', 'at', 'with']) {
  check(name, () => {
    const a = [0, 1, 2, 3, 4]
    const start = { valueOf() { a.length = 1; return 1 } }
    let y
    if (name === 'fill') y = a.fill(7, start)
    else if (name === 'includes' || name === 'indexOf' || name === 'lastIndexOf') y = a[name](undefined, start)
    else y = a[name](start, 0, 3)
    return show(a) + ' ' + (Array.isArray(y) ? show(y) : String(y))
  })
}
check('includes grows', () => {
  const a = [1, 2]
  return a.includes(3, { valueOf() { a.push(3); return 0 } })
})
check('wide keys', () => {
  const o = { length: 9007199254740991, 4294967295: 'a', 9007199254740990: 'z' }
  return [Array.prototype.at.call(o, 4294967295), Array.prototype.at.call(o, -1),
    Array.prototype.indexOf.call(o, 'z', -1), Array.prototype.pop.call(o), o.length].join()
})
check('sparse', () => {
  const a = new Array(4294967295)
  a[4294967294] = 7
  return [a.length, a.at(-1), a.indexOf(7, -1), a.pop(), a.length, new Array(4294967295).slice(-2).length].join()
})
check('wide with', () => Array.prototype.with.call({length: 4294967296}, 0, 8))
check('wide push', () => Array.prototype.push.call({length: 9007199254740991}, 4))
check('sparse push', () => { const a = new Array(4294967295); try { a.push(1) } catch (e) { return e.name + ' ' + a[4294967295] } })
check('getter', () => {
  const a = [3, 4, 5]
  Object.defineProperty(a, '1', { configurable: true, get() { throw 'unwanted' } })
  return show(a.with(1, 6)) + show(a.toSpliced(1, 1, 7))
})
for (const name of ['copyWithin','reverse','sort','splice','shift','pop','unshift','slice','concat','toReversed','toSpliced']) {
  check(name, () => {
    let calls = []
    const a = [4, , 3, 2]
    const key = k => typeof k === 'symbol' ? String(k) : k
    const o = new Proxy(a, {
      has(t,k) { calls.push('h'+key(k)); return k in t },
      get(t,k) { calls.push('g'+key(k)); return t[k] },
      set(t,k,v) { calls.push('s'+key(k)); t[k] = v; return true },
      deleteProperty(t,k) { calls.push('d'+key(k)); return delete t[k] }
    })
    if (name === 'sort' || name === 'reverse' || name === 'shift' || name === 'pop') o[name]()
    else o[name](1, 0, 3)
    return calls.join() + ' ' + show(a)
  })
}
for (const name of ['reverse','sort','copyWithin','pop','shift','splice']) {
  check('delete '+name, () => {
    const a = new Proxy([,1,,2], {deleteProperty() { return false }})
    if (name === 'copyWithin') a.copyWithin(1,0,1)
    else if (name === 'splice') a.splice(0,1)
    else a[name]()
    return 'ok'
  })
}
check('species aliases source', () => {
  const a = [1,2,3]
  a.constructor = { [Symbol.species]: function () { return a } }
  return show(a.slice(1))
})
check('species changed', () => {
  const old = Object.getOwnPropertyDescriptor(Array, Symbol.species)
  let seen = 0
  try {
    ;[1, 2].slice()
    Object.defineProperty(Array, Symbol.species, { configurable: true, get() { seen++; return Array } })
    ;[1].map(x => x)
    ;[2].slice()
    return seen
  } finally { Object.defineProperty(Array, Symbol.species, old) }
})
check('constructor accessor', () => {
  const old = Object.getOwnPropertyDescriptor(Array.prototype, 'constructor')
  let seen = 0
  try {
    ;[1].slice()
    Object.defineProperty(Array.prototype, 'constructor', { configurable: true, get() { seen++; return Array } })
    ;[1,2].filter(Boolean)
    return seen
  } finally { Object.defineProperty(Array.prototype, 'constructor', old) }
})
check('single flat pass', () => show([[1,2,,3], , [4,,5]].flat()))
check('revoked', () => { const {proxy, revoke} = Proxy.revocable([],{}); revoke(); return Array.isArray(proxy) })
check('spread', () => show([1].concat({length: 3, 2: 'last', [Symbol.isConcatSpreadable]: true})))
check('views', () => {
  let s = '--東京🌏long string on a view:hello----'.slice(2, -4)
  let t = '東京🌏long string on a view:hello'
  return [[s].indexOf(t), [t].includes(s), [s,t,10,9].sort().join('|')].join()
})
check('arguments', () => {
  function cut(a,b,...rest) { return Array.prototype.slice.call(arguments, 1) }
  return show(cut(1, 2, 'x', 4))
})
check('holes above', () => {
  try {
    Array.prototype[1] = 8
    let a = [0,,2]
    return [a.includes(8), a.join(), a.indexOf(8), a.toReversed().join(), a.slice().join(), a.flat().join()].join(';')
  } finally { delete Array.prototype[1] }
})

