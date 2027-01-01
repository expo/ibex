// The same as detach.js for one of several views of a buffer. Every argument of every method gives the buffer away while it is converted, and every function that is called does so at some call.
const KINDS = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Int32Array, Uint32Array, Float32Array, Float64Array, BigInt64Array];
const show = x => typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : ArrayBuffer.isView(x) && !(x instanceof DataView) ? x.constructor.name + x.length + '(' + (x.buffer.detached ? 'gone' : Array.from(x, show).join()) + ')' : x instanceof ArrayBuffer ? x.detached ? 'Bgone' : 'B' + x.byteLength + '[' + new Uint8Array(x).join() + ']' : Array.isArray(x) ? '[' + x.map(show).join() + ']' : typeof x === 'string' ? JSON.stringify(x) : String(x);
const t = f => { try { return show(f()) } catch (e) { return e.name + ': ' + e.message } };
const away = b => { if (!b.detached) b.transfer(); };
const junk = () => { let l = []; for (let i = 0; i < 20; i++) l.push({ i, s: 'x' + i }); return l.length };
for (const K of KINDS) {
  const big = K.name.startsWith('Big'), n = big ? BigInt : x => x;
  const list = [3, 1, 4, 1, 5, 9, 2, 6];
  // three sorts of arrays: with its own memory, one view of a buffer, and one of several views
  const makers = {
    part: () => { const b = new ArrayBuffer(12 * K.BYTES_PER_ELEMENT); const r = new K(b, 2 * K.BYTES_PER_ELEMENT, 8); r.set(list.map(n)); r.other = new Uint8Array(b, 1); return r },
  };
  const calls = { at: [[1]], fill: [[7, 1, 5], [7, 1, 5], [7, 1, 5]], copyWithin: [[1, 2, 6], [1, 2, 6], [1, 2, 6]], indexOf: [[1, 1]], lastIndexOf: [[1, 5]], includes: [[1, 1]], join: [['-']], slice: [[1, 5], [1, 5]], subarray: [[1, 5], [1, 5]], with: [[1, 9], [1, 9]] };
  for (const how in makers) for (const name in calls) {
    const a0 = calls[name][0];
    for (let i = 0; i < a0.length; i++) for (const mode of ['away', 'junk', 'throw', 'loose']) {
      const r = makers[how](), log = [];
      const args = a0.map((x, j) => {
        const isEl = (name === 'fill' && j === 0) || (name === 'with' && j === 1);
        if ((name === 'indexOf' || name === 'lastIndexOf' || name === 'includes') && j === 0) return n(x);
        const v = isEl ? n(x) : x;
        if (j !== i) return v;
        const act = () => { log.push(j); if (mode === 'away') away(r.buffer); else if (mode === 'junk') junk(); else if (mode === 'throw') throw new Error('no'); else { r.extra = 1; Object.setPrototypeOf(r, Object.create(K.prototype)) } return v };
        return name === 'join' ? { toString: act } : { valueOf: act };
      });
      console.log(K.name, how, name, i, mode, t(() => r[name](...args)), show(r), log.join());
    }
    if (name === 'includes') { const r = makers[how](); console.log(K.name, how, 'includes undefined', t(() => r.includes(undefined, { valueOf() { away(r.buffer); return 2 } })), t(() => r.indexOf(undefined, 0))) }
  }
  // what is called
  for (const how in makers) for (const [name, f] of [['every', () => true], ['some', () => false], ['forEach', () => 1], ['find', () => false], ['findIndex', () => false], ['findLast', () => false], ['findLastIndex', () => false], ['map', x => x], ['filter', () => true], ['reduce', (a, x) => x === undefined ? n(0) : x], ['reduceRight', (a, x) => x === undefined ? n(0) : x], ['sort', (x, y) => x < y ? -1 : x > y ? 1 : 0], ['toSorted', (x, y) => x < y ? -1 : x > y ? 1 : 0]])
    for (const mode of ['away', 'junk', 'write', 'throw', 'loose']) {
      const r = makers[how](); let k = 0; const log = [];
      const g = function (...l) { if (k++ === 3) { if (mode === 'away') away(r.buffer); else if (mode === 'junk') junk(); else if (mode === 'write') { r.fill(n(8), 5) } else if (mode === 'throw') throw new Error('no'); else { r.extra = 1; Object.setPrototypeOf(r, Object.create(K.prototype)) } } if (!name.endsWith('ort') && !name.endsWith('orted')) log.push(show(l[name.startsWith('red') ? 1 : 0])); return f(...l) };
      console.log(K.name, how, name, mode, t(() => r[name](g)), show(r), log.join());
    }
  // set
  for (const how in makers) for (const mode of ['away', 'junk', 'loose', 'throw']) {
    let r = makers[how](); const act = v => ({ valueOf() { if (mode === 'away') away(r.buffer); else if (mode === 'junk') junk(); else if (mode === 'throw') throw new Error('no'); else Object.setPrototypeOf(r, Object.create(K.prototype)); return v } });
    console.log(K.name, how, 'set list', mode, t(() => r.set([n(7), act(n(8)), n(9)], 2)), show(r));
    r = makers[how](); console.log(K.name, how, 'set at', mode, t(() => r.set([n(7), n(9)], act(2))), show(r));
    r = makers[how](); console.log(K.name, how, 'set array at', mode, t(() => r.set(K.of(n(7), n(9)), act(2))), show(r));
    r = makers[how](); console.log(K.name, how, 'set self at', mode, t(() => r.set(r.subarray(0, 3), act(2))), show(r));
    r = makers[how](); console.log(K.name, how, 'set like', mode, t(() => r.set({ get length() { act(0).valueOf(); return 2 }, 0: n(6), get 1() { junk(); return n(5) } }, 1)), show(r));
    r = makers[how](); console.log(K.name, how, 'store', mode, t(() => { r[2] = act(n(8)); return 1 }), show(r));
    r = makers[how](); console.log(K.name, how, 'from', mode, t(() => K.from(r, x => { act(0).valueOf(); return x })), show(r));
    r = makers[how](); console.log(K.name, how, 'new', mode, t(() => new K(r.buffer, act(0), 2)), t(() => new K(r.buffer, 0, act(2))), show(r));
    r = makers[how](); console.log(K.name, how, 'DataView', mode, t(() => new DataView(r.buffer, act(1), 2).byteLength), t(() => new DataView(r.buffer, 0, act(2)).byteLength));
    r = makers[how](); console.log(K.name, how, 'buffer slice', mode, t(() => r.buffer.slice(act(1), 5)), t(() => r.buffer.slice(1, act(5))));
    r = makers[how](); console.log(K.name, how, 'transfer', mode, t(() => r.buffer.transfer(act(5))), t(() => r.buffer.transfer()), show(r));
  }
}
