'use strict'
function report(a) {
  let h = 3, n = 0
  for (let i = 0; i < a.length; i++) {
    h = Math.imul(h, 17) + (i in a ? Object.is(a[i], -0) ? 10 : Number(a[i]) || 15 : 99) | 0
    if (i in a) n++
  }
  console.log(a.length, n, h)
}
function integers() {
  const a = []
  for (let i = 0; i < 105; i++) a.push(i % 9 - 3)
  a.copyWithin(2,0,90)
  a.fill(12, 2, 19)
  a.splice(11,0,21,32,43,54,65,76,87,98,109,120)
  a.splice(0,64)
  a.splice(6,32,50)
  a.splice(2,2,101,102)
  report(a)
  report(a.toSorted())
  report(a.toSpliced(9,2,1,2))
  report(a.with(3,10))
}
function dropping() {
  let a = []
  for (let i = 0; i < 190; i++) {
    if (i % 6) a[i] = i / 2
  }
  a.splice(0, 15)
  report(a.reverse())
  report(a.copyWithin(-61,7,68))
  a.fill(-0, -18)
  report(a)
  for (let k = 0; k < 100; k++) a.push(a.shift())
  report(a)
}
function objects() {
  const a = []
  for (let i = 0; i < 31; i++) a.push({i})
  a.copyWithin(4,2)
  a.fill(a[3], 5, 10)
  a.splice(1,0,a[20],a[28])
  report(a.map(o => o.i))
  let f = true
  a.sort((x,y) => {
    if (f) {
      f = false
      a.length = 0
      for (let i = 0; i < 50; i++) a.push('extra' + i)
      a.tag = 3
    }
    return x.i - y.i
  })
  console.log(a.length, a.tag, a[37])
  report(a.slice(0,33).map(o => o.i))
}
integers()
dropping()
objects()
let texts = ['𐀀','🙂','a','α','Z','\udcff','\ud800','20','10','9','0','-0','']
for (let i = 0; i < 100; i++) texts.push(i % 3 ? i / 7 : 'tag:' + (i % 7))
console.log(JSON.stringify(texts.toSorted()))
const typed = new Uint16Array([6, 5, 4, 3, 2, 1])
Object.defineProperty(typed, 'length', {get() { return 2 }})
console.log(typed.at(-1), Array.prototype.at.call(typed, -1), typed.join(), Array.prototype.join.call(typed))
function cut(a,b,c) { return Array.prototype.slice.call(arguments, a) }
for (let k of [1, 2.9, -1, Infinity, -Infinity, NaN, {valueOf() { return -3 }}])
  console.log(JSON.stringify(cut(k, 'abc', 'def', 6, 7, 8)))

