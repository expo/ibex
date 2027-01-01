// Thorough GC-hold tests: every single `m.hold` / `with m.hold` in typed.lsrr and codes.lsrr
// has a scenario here that allocates fresh objects, triggers GC during a user callback/getter/coercion,
// and verifies the held object is intact afterward (not overwritten with 0xDD under GC=2).

const out = [];
const say = (...a) => out.push(a.join(" "));
const pressure = () => {
  // Allocate lots of short-lived objects/strings/arrays to stir heap lines under GC=2.
  let s = "";
  for (let i = 0; i < 60; i++) {
    const a = new Uint8Array(64);
    a[0] = i;
    s = "x" + i + "_" + a[0];
  }
  return s.length;
};

// 1. ArrayBuffer.prototype.transfer: holds new buffer `t` while detach(r) runs collect() when r has multiple views.
{
  const b = new ArrayBuffer(64);
  const u1 = new Uint8Array(b);
  const u2 = new Uint16Array(b);
  for (let i = 0; i < 64; i++) u1[i] = (i * 7 + 3) & 255;
  const t = b.transfer(80); // triggers collect() inside detach() because 2 views exist!
  const tu = new Uint8Array(t);
  say("transfer", b.detached, u1.length, u2.length, t.byteLength, tu[0], tu[10], tu[63], tu[64]);
}

// 2. TypedArray constructor: holds `p` (custom prototype created freshly by getter on new.target.prototype)
//    across offset/length/iterator/array-like coercion that triggers GC.
{
  function makeSub(Base) {
    let calls = 0;
    const Sub = function () {}.bind(null);      // has no prototype of its own, so that it can have a getter
    Object.defineProperty(Sub, "prototype", {
      get() {
        calls++;
        const proto = Object.create(Base.prototype);
        proto.tag = "fresh-" + calls;
        return proto;
      },
    });
    return Sub;
  }
  // 2a. Buffer form with valueOf on offset and length
  const buf = new ArrayBuffer(32);
  new Uint8Array(buf).set([10, 20, 30, 40, 50, 60, 70, 80]);
  const SubU8 = makeSub(Uint8Array);
  const v1 = Reflect.construct(
    Uint8Array,
    [buf, { valueOf() { pressure(); return 2; } }, { valueOf() { pressure(); return 4; } }],
    SubU8
  );
  say("ctor-buf-proto", v1.tag, Array.from(v1).join(","));

  // 2b. Array-like form: holds `p`, holds list `l`, holds `r` during made_of item conversion.
  const SubI16 = makeSub(Int16Array);
  const arrLike = {
    get length() { pressure(); return 4; },
    get 0() { pressure(); return { valueOf() { pressure(); return 100; } }; },
    get 1() { pressure(); return { valueOf() { pressure(); return -200; } }; },
    get 2() { pressure(); return { valueOf() { pressure(); return 300; } }; },
    get 3() { pressure(); return { valueOf() { pressure(); return 400; } }; },
  };
  const v2 = Reflect.construct(Int16Array, [arrLike], SubI16);
  say("ctor-like-proto", v2.tag, Array.from(v2).join(","));

  // 2c. Iterable form (holds `p`, `l`, `r` during made_of with BigInt conversion)
  const SubBig = makeSub(BigInt64Array);
  const iterable = {
    *[Symbol.iterator]() {
      pressure();
      yield { valueOf() { pressure(); return 11n; } };
      yield { valueOf() { pressure(); return -22n; } };
      yield { valueOf() { pressure(); return 33n; } };
    },
  };
  const v3 = Reflect.construct(BigInt64Array, [iterable], SubBig);
  say("ctor-iter-big", v3.tag, Array.from(v3).map(String).join(","));
}

// 3. TypedArray.of: holds freshly constructed `r` (both builtin fast path and custom constructor path)
//    across argument valueOf() conversions that trigger GC.
{
  const a = BigInt64Array.of(
    { valueOf() { pressure(); return 1000000000000n; } },
    { valueOf() { pressure(); return -2000000000000n; } },
    { valueOf() { pressure(); return 3000000000000n; } }
  );
  say("of-builtin", Array.from(a).map(String).join(","));

  class CustomU16 extends Uint16Array {}
  const b = CustomU16.of(
    { valueOf() { pressure(); return 7; } },
    { valueOf() { pressure(); return 8; } },
    { valueOf() { pressure(); return 9; } }
  );
  say("of-custom", b instanceof CustomU16, Array.from(b).join(","));
}

// 4. TypedArray.from: holds `o` (both private list from iterator and boxed primitive/object)
//    and `r` (both builtin and custom) across mapfn and valueOf() calls.
{
  const iterable = {
    *[Symbol.iterator]() {
      yield { valueOf() { pressure(); return 1; } };
      yield { valueOf() { pressure(); return 2; } };
      yield { valueOf() { pressure(); return 3; } };
    },
  };
  const a = Int32Array.from(iterable);
  const b = Float64Array.from(iterable, (x, i) => {
    pressure();
    return { valueOf() { pressure(); return Number(x) * 10 + i; } };
  });
  class CustomBig extends BigUint64Array {}
  const c = CustomBig.from(
    {
      length: 3,
      get 0() { pressure(); return 5n; },
      get 1() { pressure(); return 6n; },
      get 2() { pressure(); return 7n; },
    },
    (x, i) => { pressure(); return x + BigInt(i); }
  );
  say("from", Array.from(a).join(","), Array.from(b).join(","), c instanceof CustomBig, Array.from(c).map(String).join(","));
}

// 5. TypedArray.prototype.fill: holds BigInt `x` across start/end valueOf() calls!
{
  const a = new BigInt64Array(5);
  const r = a.fill(
    { valueOf() { pressure(); return 987654321098765432n; } },
    { valueOf() { pressure(); return 1; } },
    { valueOf() { pressure(); return 4; } }
  );
  say("fill-big", r === a, Array.from(a).map(String).join(","));
}

// 6. TypedArray.prototype.with: index + BigInt value coercion with GC (no hold needed after item_val since s_view_copy does not collect).
{
  const a = new BigInt64Array([1n, 2n, 3n, 4n]);
  const r = a.with(
    { valueOf() { pressure(); return -2; } },
    { valueOf() { pressure(); return -123456789012345678n; } }
  );
  say("with-big", Array.from(r).map(String).join(","));
}

// 6b. TypedArray.prototype.map with custom species (hits `with m.hold(o)` in ta_map, and `args_at` holds BigInt element `x`)
{
  const a = new BigInt64Array([7n, 8n, 9n]);
  const m = a.map((x, i) => {
    pressure();
    return x + BigInt(i) * 100n;
  });
  say("map-big-hold", Array.from(m).map(String).join(","));
}

// 7. TypedArray.prototype.set: holds `o` (freshly boxed object, e.g. from string or object) across element getters and valueOf().
{
  const a = new Uint16Array(5);
  a.set(
    {
      get length() { pressure(); return 3; },
      get 0() { pressure(); return { valueOf() { pressure(); return 11; } }; },
      get 1() { pressure(); return { valueOf() { pressure(); return 22; } }; },
      get 2() { pressure(); return { valueOf() { pressure(); return 33; } }; },
    },
    { valueOf() { pressure(); return 1; } }
  );
  const b = new Uint8Array(4);
  b.set("123", { valueOf() { pressure(); return 1; } });
  say("set", Array.from(a).join(","), Array.from(b).join(","));
}

// 8. TypedArray.prototype.map, filter, reduce, reduceRight, find, findLast, forEach, every, some:
//    holds `o`, `kept_list`, `args_at` (including freshly allocated BigInt elements and accumulator!).
{
  const big = new BigInt64Array([10n, 20n, 30n, 40n, 50n]);
  const mapped = big.map((x, i) => {
    pressure();
    return { valueOf() { pressure(); return x * 2n + BigInt(i); } };
  });
  const filtered = big.filter((x) => {
    pressure();
    return x >= 20n && x <= 40n;
  });
  const found = big.find((x) => { pressure(); return x === 30n; });
  const foundLast = big.findLast((x) => { pressure(); return x < 45n; });
  const red = big.reduce((acc, x, i) => { pressure(); return acc + x + BigInt(i); });
  const redR = big.reduceRight((acc, x, i) => { pressure(); return acc - x + BigInt(i); }, 1000n);
  say("cb-big", Array.from(mapped).map(String).join(","), Array.from(filtered).map(String).join(","), String(found), String(foundLast), String(red), String(redR));
}

// 9. TypedArray.prototype.sort and toSorted with comparator on BigInt64Array (holds q, la, lb, args_at!)
{
  const big = new BigInt64Array([50n, 10n, 40n, 20n, 30n, 15n, 35n, 25n, 45n, 5n, 60n, 0n]);
  const ts = big.toSorted((a, b) => {
    pressure();
    return a < b ? -1 : a > b ? 1 : 0;
  });
  big.sort((a, b) => {
    pressure();
    return a > b ? -1 : a < b ? 1 : 0;
  });
  say("sort-big", Array.from(ts).map(String).join(","), Array.from(big).map(String).join(","));
}

// 10. TypedArray.prototype.toLocaleString: holds `l` list of strings across custom toLocaleString calls.
{
  const old = Number.prototype.toLocaleString;
  Number.prototype.toLocaleString = function () {
    pressure();
    return "N(" + this + ")";
  };
  try {
    const a = new Int32Array([1, -2, 30]);
    say("locale", a.toLocaleString());
  } finally {
    Number.prototype.toLocaleString = old;
  }
}

// 11. ArrayBuffer.prototype.slice with custom species returning a new ArrayBuffer while GC runs.
{
  class SubAB extends ArrayBuffer {}
  const b = new SubAB(16);
  new Uint8Array(b).set([1, 2, 3, 4, 5, 6, 7, 8]);
  const s = b.slice(
    { valueOf() { pressure(); return 2; } },
    { valueOf() { pressure(); return 6; } }
  );
  say("ab-slice-sub", s instanceof SubAB, Array.from(new Uint8Array(s)).join(","));
}

// 12. DataView constructor and get/set with GC in offset/value/littleEndian conversions.
{
  const b = new ArrayBuffer(32);
  const dv = new DataView(
    b,
    { valueOf() { pressure(); return 4; } },
    { valueOf() { pressure(); return 24; } }
  );
  dv.setBigInt64(
    { valueOf() { pressure(); return 8; } },
    { valueOf() { pressure(); return -0x1122334455667788n; } },
    true
  );
  const got = dv.getBigInt64({ valueOf() { pressure(); return 8; } }, true);
  say("dv-gc", dv.byteOffset, dv.byteLength, got.toString(16));
}

// 13. TextDecoder stream options getter causing GC and holding leftover bytes across calls.
{
  const dec = new TextDecoder();
  const c1 = dec.decode(new Uint8Array([0xf0, 0x9f]), { get stream() { pressure(); return true; } });
  pressure();
  const c2 = dec.decode(new Uint8Array([0x98, 0x80]), { get stream() { pressure(); return false; } });
  say("td-stream-gc", c1.length, c2 === "😀");
}

// 14. TypedArray.prototype.subarray with custom species: holds freshly materialized `b` (ArrayBuffer)
//     across species lookup (`get constructor`, `get Symbol.species`) that triggers GC!
{
  class SubU8 extends Uint8Array {
    static get [Symbol.species]() {
      pressure();
      return SubU8;
    }
  }
  const u = new SubU8([11, 22, 33, 44, 55, 66]); // has no buffer yet; subarray calls buf_of(r) before species()!
  const sub = u.subarray(1, 5);
  say("subarray-species-buf", sub instanceof SubU8, Array.from(sub).join(","), sub.buffer === u.buffer);
}

console.log(out.join("\n"));
