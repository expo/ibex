// A list is taken apart from an iterator that notices each step. A name that is used before its declaration, or that nobody declares, ends that at its place, and the iterator is closed.
const it = n => { let i = 0; return { [Symbol.iterator]() { return this }, next() { console.log('next'); return i < n ? { value: i++ && undefined, done: false } : { value: undefined, done: true } }, return() { console.log('closed'); return {} } } }
const t = (s, f) => { console.log(s); try { console.log(f()) } catch (e) { console.log(e.name) } }
const k = 1
let a, b
t('early, rest', () => { [l, ...b] = it(2); let l })
t('early, two', () => { [l, b] = it(2); let l })
t('early, last', () => { [b, l] = it(3); let l })
t('undeclared, two', () => { [c, b] = it(2) })
t('constant, two', () => { [k, b] = it(2) })
const undef = () => { let i = 0; return { [Symbol.iterator]() { return this }, next() { console.log('next'); return { value: undefined, done: i++ > 3 } }, return() { console.log('closed'); return {} } } }
t('early as a default', () => { [a = l, b] = undef(); let l })
t('undeclared as a default', () => { [a = c, b] = undef() })
t('in an object as a default', () => { [a = { x: [l] }, b] = undef(); let l })
t('undefined as a default', () => { [a = undefined, b = 3] = undef(); return [a, b] })
t('a set one as a default', () => { let l = 5; [a = l, b = { l }] = undef(); return JSON.stringify([a, b]) })
t('declared there', () => { const [x = 1, y = x] = undef(); return x + y })
t('declared there too early', () => { const [x = y, y] = undef(); return x + y })
t('one before it as a default', () => { const [x = 7, y = x, z = { x, v: [y] }] = undef(); return JSON.stringify([x, y, z]) })
t('one behind it as a default', () => { const [x = y, y = 1] = undef(); return x })
t('itself as a default', () => { const [x = x] = undef(); return x })
for (const [value, expected = value] of [[1], [2, 3]]) console.log(value, expected)
