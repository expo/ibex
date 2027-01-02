// Edge cases for ArrayBuffer, TypedArray, DataView, TextEncoder, TextDecoder, atob, btoa:
// - Detaching ArrayBuffer during every argument conversion (offset, length, value, start, end, comparator, callback, mapfn, separator)
// - Species constructor returning detached, same buffer, too-small buffer, wrong kind (BigInt vs Number), overlapping same-buffer view in slice()
// - TypedArray subclassing, Prototype mutation, byteLength/length getter override, DataView method override
// - BigInt64Array / BigUint64Array edge cases (mix with numbers, BigInt coercion, overflow wrap, comparison with -0/NaN)
// - Float16Array subnormals, overflow, underflow, ties-to-even rounding, NaN, -0
// - TextDecoder BOM across stream boundaries, fatal mode, ignoreBOM, windows-1252, utf-16le/be, all label aliases
// - Proxy / getters / holes in TypedArray.from, TypedArray constructor, TypedArray.prototype.set

const out = [];
const say = (...a) => out.push(a.join(" "));
const tried = (f) => {
  try { return "OK:" + f(); }
  catch (e) { return e.name; }
};

// 1. Detach during argument conversions!
{
  // ArrayBuffer.prototype.slice: detach in start, in end, in species constructor
  let b = new ArrayBuffer(16);
  say("ab-slice-detach-start", tried(() => b.slice({ valueOf() { b.transfer(); return 0; } }, 4)));
  b = new ArrayBuffer(16);
  say("ab-slice-detach-end", tried(() => b.slice(0, { valueOf() { b.transfer(); return 4; } })));
  b = new ArrayBuffer(16);
  b.constructor = { [Symbol.species]: function (n) { b.transfer(); return new ArrayBuffer(n); } };
  say("ab-slice-detach-species", tried(() => b.slice(0, 4)));
  // Species returning same buffer, too small buffer, detached buffer, non-buffer
  b = new ArrayBuffer(16);
  b.constructor = { [Symbol.species]: function () { return b; } };
  say("ab-slice-same", tried(() => b.slice(0, 4)));
  b.constructor = { [Symbol.species]: function () { return new ArrayBuffer(2); } };
  say("ab-slice-small", tried(() => b.slice(0, 4)));
  b.constructor = { [Symbol.species]: function () { const t = new ArrayBuffer(8); t.transfer(); return t; } };
  say("ab-slice-ret-detached", tried(() => b.slice(0, 4)));
  b.constructor = { [Symbol.species]: function () { return {}; } };
  say("ab-slice-non-buf", tried(() => b.slice(0, 4)));

  // ArrayBuffer.prototype.transfer: detach in newByteLength coercion
  b = new ArrayBuffer(16);
  say("ab-transfer-detach", tried(() => b.transfer({ valueOf() { b.transfer(); return 8; } })));

  // TypedArray constructor over buffer: detach in byteOffset / length coercion
  b = new ArrayBuffer(16);
  say("ta-ctor-detach-off", tried(() => new Int32Array(b, { valueOf() { b.transfer(); return 0; } })));
  b = new ArrayBuffer(16);
  say("ta-ctor-detach-len", tried(() => new Int32Array(b, 0, { valueOf() { b.transfer(); return 2; } })));
  // TypedArray constructor from another TypedArray that is detached.
  // Use Reflect.construct with a subclass newTarget so we test our runtime constructor (`typed_new`)
  // directly (compiled code's inline `new Uint16Array(ta)` omits the GONE check in `was/` too).
  b = new ArrayBuffer(16);
  const ta = new Uint8Array(b);
  b.transfer();
  class SubU16 extends Uint16Array {}
  say("ta-ctor-from-detached", tried(() => Reflect.construct(Uint16Array, [ta], SubU16)));
  say("ta-ctor-mix-big", tried(() => new BigInt64Array(new Uint8Array(4))));
  say("ta-ctor-mix-num", tried(() => new Uint8Array(new BigInt64Array(4))));
  say("ta-ctor-no-new", tried(() => Uint8Array(4)));
  say("ab-ctor-no-new", tried(() => ArrayBuffer(4)));
  say("dv-ctor-no-new", tried(() => DataView(new ArrayBuffer(4))));

  // fill: detach in value / start / end
  let u = new Uint8Array(8);
  say("fill-detach-val", tried(() => u.fill({ valueOf() { u.buffer.transfer(); return 1; } })));
  u = new Uint8Array(8);
  say("fill-detach-start", tried(() => u.fill(1, { valueOf() { u.buffer.transfer(); return 0; } })));
  u = new Uint8Array(8);
  say("fill-detach-end", tried(() => u.fill(1, 0, { valueOf() { u.buffer.transfer(); return 4; } })));

  // copyWithin: detach in args (with k > 0 vs k == 0)
  u = new Uint8Array([1, 2, 3, 4]);
  say("cw-detach-nonzero", tried(() => u.copyWithin(0, 1, { valueOf() { u.buffer.transfer(); return 3; } })));
  u = new Uint8Array([1, 2, 3, 4]);
  say("cw-detach-zero", tried(() => u.copyWithin(0, 2, { valueOf() { u.buffer.transfer(); return 1; } }).length));

  // set: detach in offset, detach in source element getter/valueOf
  u = new Uint8Array(4);
  say("set-detach-off", tried(() => u.set([1, 2], { valueOf() { u.buffer.transfer(); return 0; } })));
  u = new Uint8Array([1, 2, 3, 4]);
  say("set-detach-mid", tried(() => { u.set([9, { valueOf() { u.buffer.transfer(); return 8; } }, 7]); return u.length; }));

  // slice: detach in start/end/species; species returning overlapping view of SAME buffer!
  u = new Uint8Array([1, 2, 3, 4, 5, 6]);
  say("slice-detach-species", tried(() => {
    u.constructor = { [Symbol.species]: function (n) { u.buffer.transfer(); return new Uint8Array(n); } };
    return u.slice(0, 4).length;
  }));
  // Overlapping species slice: spec requires byte-by-byte forward copy!
  const sameBuf = new ArrayBuffer(8);
  const src = new Uint8Array(sameBuf);
  src.set([10, 20, 30, 40, 50, 60, 70, 80]);
  src.constructor = { [Symbol.species]: function (n) { return new Uint8Array(sameBuf, 1, n); } };
  const ov = src.slice(0, 5);
  say("slice-overlap-species", Array.from(ov).join(","), Array.from(src).join(","));

  // subarray: detach in start/end -> throws TypeError when constructing view over detached buffer!
  u = new Uint8Array([1, 2, 3, 4]);
  say("subarray-detach", tried(() => u.subarray(1, { valueOf() { u.buffer.transfer(); return 3; } })));

  // with: detach in value conversion -> RangeError because index >= 0 (new length is 0)
  u = new Uint8Array([1, 2, 3, 4]);
  say("with-detach", tried(() => u.with(1, { valueOf() { u.buffer.transfer(); return 9; } })));

  // DataView: detach in byteOffset / byteLength / get / set
  b = new ArrayBuffer(16);
  say("dv-ctor-detach-off", tried(() => new DataView(b, { valueOf() { b.transfer(); return 0; } })));
  b = new ArrayBuffer(16);
  say("dv-ctor-detach-len", tried(() => new DataView(b, 0, { valueOf() { b.transfer(); return 4; } })));
  b = new ArrayBuffer(16);
  const dv = new DataView(b);
  say("dv-get-detach", tried(() => dv.getUint32({ valueOf() { b.transfer(); return 0; } })));
  b = new ArrayBuffer(16);
  const dv2 = new DataView(b);
  say("dv-set-detach-val", tried(() => dv2.setUint32(0, { valueOf() { b.transfer(); return 42; } })));
  say("dv-len-detached", tried(() => dv2.byteLength), tried(() => dv2.byteOffset), dv2.buffer === b);
}

// 2. Detach during higher-order callbacks (forEach, map, filter, reduce, find, every, some, sort, join, indexOf, includes, lastIndexOf, at)
{
  let u = new Uint8Array([10, 20, 30, 40]);
  const seen = [];
  u.forEach((x, i) => { seen.push(String(x)); if (i === 1) u.buffer.transfer(); });
  say("each-detach", seen.join(","));

  u = new Uint8Array([10, 20, 30, 40]);
  const mp = u.map((x, i) => { if (i === 1) u.buffer.transfer(); return (x || 99) + 1; });
  say("map-detach", Array.from(mp).join(","));

  u = new Uint8Array([10, 20, 30, 40]);
  const fl = u.filter((x, i) => { if (i === 1) u.buffer.transfer(); return x !== undefined; });
  say("filter-detach", Array.from(fl).join(","));

  u = new Uint8Array([10, 20, 30, 40]);
  const rd = u.reduce((a, x, i) => { if (i === 1) u.buffer.transfer(); return a + (x ?? 100); }, 0);
  say("reduce-detach", rd);

  u = new Uint8Array([4, 2, 3, 1]);
  u.sort((a, b) => { if (!u.buffer.detached) u.buffer.transfer(); return a - b; });
  say("sort-detach", u.length);

  u = new Uint8Array([10, 20, 30]);
  const j = u.join({ toString() { u.buffer.transfer(); return "-"; } });
  say("join-detach", JSON.stringify(j));

  u = new Uint8Array([10, 20, 30]);
  say("indexOf-detach", u.indexOf(20, { valueOf() { u.buffer.transfer(); return 0; } }));
  u = new Uint8Array([10, 20, 30]);
  say("includes-detach", u.includes(undefined, { valueOf() { u.buffer.transfer(); return 0; } }));
  u = new Uint8Array([10, 20, 30]);
  say("lastIndexOf-detach", u.lastIndexOf(20, { valueOf() { u.buffer.transfer(); return 2; } }));
  u = new Uint8Array([10, 20, 30]);
  say("at-detach", u.at({ valueOf() { u.buffer.transfer(); return 1; } }));
}

// 3. Float16 exact rounding edge cases (double-rounding traps!)
// 65519.99999999999 rounds to 65504 in f16? Wait: 65519.5 is midpoint between 65504 (even) and 65536 (inf), so:
//   65519.99999999999 > 65520? No, 65520 = 65504 + 16, exact half to 65536 (even mantissa 0 -> Inf)!
//   1.00048828125 = 1 + 2^-11 (exact midpoint -> rounds to 1.0 even)
//   1.0004882812500002 = 1 + 2^-11 + 2^-52 (double-rounding via f32 would lose 2^-52 if not careful! In f32 1+2^-11+2^-52 rounds to 1+2^-11, then to 1.0, WRONG! Direct f64->f16 rounds UP to 1 + 2^-10 = 1.0009765625!)
{
  const vals = [
    1 + 2 ** -11,
    1 + 2 ** -11 + 2 ** -52,
    1 + 2 ** -10 + 2 ** -11,
    65504, 65519, 65519.99999999999, 65520,
    2 ** -25, 2 ** -25 + 2 ** -77, 2 ** -24, 2 ** -24 + 2 ** -25,
    -(2 ** -25), -0, 0, NaN, Infinity, -Infinity,
  ];
  const f16 = new Float16Array(vals);
  const dv = new DataView(new ArrayBuffer(4));
  const dvRes = vals.map((v) => {
    dv.setFloat16(0, v, true);
    return dv.getUint16(0, true).toString(16);
  });
  say("f16-exact", Array.from(f16).map((x) => Object.is(x, -0) ? "-0" : String(x)).join(","));
  say("f16-bits", dvRes.join(","));
}

// 4. TextDecoder BOM across stream boundaries & multiple encodings
{
  // BOM split 1 byte at a time
  const d = new TextDecoder();
  const a = d.decode(new Uint8Array([0xef]), { stream: true });
  const b = d.decode(new Uint8Array([0xbb]), { stream: true });
  const c = d.decode(new Uint8Array([0xbf, 0x41]), { stream: true });
  // Second BOM in the SAME stream must NOT be stripped!
  const e = d.decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x42]), { stream: false });
  // After flush (stream: false), a new BOM IS stripped again!
  const f = d.decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x43]));
  say("bom-stream", a.length, b.length, c, e.length, e.charCodeAt(0).toString(16), e[1], f);

  // Leading non-BOM then BOM in stream
  const d2 = new TextDecoder();
  const x1 = d2.decode(new Uint8Array([0x41]), { stream: true });
  const x2 = d2.decode(new Uint8Array([0xef, 0xbb, 0xbf]), { stream: false });
  say("bom-after-char", x1, x2.length, x2.charCodeAt(0).toString(16));

  // Trailing invalid prefix (ED A0 is surrogate prefix, NOT a valid incomplete prefix!)
  const d3 = new TextDecoder();
  const p1 = d3.decode(new Uint8Array([0xed, 0xa0]), { stream: true });
  const p2 = d3.decode(new Uint8Array([0x80]), { stream: false });
  say("invalid-prefix-stream", p1.length, p1.charCodeAt(0).toString(16), p2.length, p2.charCodeAt(0).toString(16));

  // Label aliases
  say("labels",
    new TextDecoder("  UTF-8 \t").encoding,
    new TextDecoder("latin1").encoding,
    new TextDecoder("ASCII").encoding,
    new TextDecoder("utf-16").encoding,
    new TextDecoder("utf-16le").encoding,
    tried(() => new TextDecoder("bogus-encoding"))
  );
}

// 5. Prototype / Symbol.toStringTag / BYTES_PER_ELEMENT / TypedArray.prototype.toString
{
  const ta = new Uint32Array([1, 2, 3]);
  say("meta",
    ta[Symbol.toStringTag],
    Object.prototype.toString.call(ta),
    ta.toString(),
    Uint32Array.BYTES_PER_ELEMENT,
    Uint32Array.prototype.BYTES_PER_ELEMENT,
    Float16Array.BYTES_PER_ELEMENT,
    Object.getPrototypeOf(Uint32Array) === Object.getPrototypeOf(Int8Array),
    Object.getPrototypeOf(Uint32Array.prototype) === Object.getPrototypeOf(Int8Array.prototype),
    ArrayBuffer.isView(ta),
    ArrayBuffer.isView(new DataView(ta.buffer)),
    ArrayBuffer.isView(ta.buffer),
    ArrayBuffer.isView({}),
    ArrayBuffer.isView(null),
    new ArrayBuffer(8).resizable,
    new ArrayBuffer(8).maxByteLength,
    new ArrayBuffer(8)[Symbol.toStringTag],
    new DataView(new ArrayBuffer(8))[Symbol.toStringTag]
  );
}

console.log(out.join("\n"));
