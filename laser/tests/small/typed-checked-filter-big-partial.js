const pre = new BigInt64Array([99n, 88n]);
const a = new BigInt64Array([1n, 2n]);
a.constructor = { [Symbol.species]: function() { return pre; } };
try { a.filter((x, i) => { if (i === 0) a.buffer.transfer(); return true; }); } catch (e) { console.log(e.name); }
console.log(pre[0] + 'n', pre[1] + 'n');
