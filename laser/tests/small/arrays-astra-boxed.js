'use strict'
// The caller holds only a number. A fresh wrapper needs to survive both
// the conversion of length and the code in each indexed accessor.
function churn() {
  const a = []
  for (let i = 0; i < 24; i++) a.push({i, v:'temp' + i})
  return a[23].i
}
const P = Number.prototype
let seen = ''
const check = o => { seen += o.valueOf() + '.' }
const arg = {valueOf() { churn(); return 1 }}
const fn = (v, i, o) => { churn(); check(o); return v }
const reduce = (acc, x, i, o) => { churn(); check(o); return acc + x }
const cases = {
  push:[6], unshift:[5], shift:[], pop:[], reverse:[], sort:[], toSorted:[],
  slice:[arg], splice:[arg,1,8,10], toSpliced:[arg,1], concat:[[1]],
  fill:[7,arg], copyWithin:[arg,0,3], toReversed:[], with:[arg,7],
  at:[arg], includes:[10,arg], indexOf:[10,arg], lastIndexOf:[10,arg],
  reduce:[reduce], reduceRight:[reduce], map:[fn], filter:[fn], flat:[], flatMap:[fn],
  join:['/'], toLocaleString:[], toString:[]
}
try {
  Object.defineProperty(P, 'length', {
    get() { check(this); return {valueOf() { churn(); return 4 }} },
    set(n) { churn(); check(this); seen += 'L' + n },
    configurable:true
  })
  for (let i = 0; i < 4; i++) {
    Object.defineProperty(P, i, {
      get() { churn(); check(this); return this.valueOf() - i },
      set(x) { churn(); check(this); seen += 's' + i + '=' + x },
      configurable:true
    })
  }
  Object.defineProperty(P, Symbol.isConcatSpreadable, {
    configurable:true, get() { churn(); check(this); return true }
  })
  Object.defineProperty(P, 'join', {
    configurable:true, get() { churn(); return function () { churn(); check(this); return 'joined' } }
  })
  for (const name of Object.keys(cases)) {
    seen = ''
    const y = Array.prototype[name].apply(12, cases[name])
    console.log(name, seen, JSON.stringify(y))
  }
  seen = ''
  const copy = Array.from(12, x => { churn(); return x })
  console.log('from', seen, JSON.stringify(copy))
} finally {
  delete P.length
  delete P.join
  delete P[Symbol.isConcatSpreadable]
  for (let i = 0; i < 4; i++) delete P[i]
}
