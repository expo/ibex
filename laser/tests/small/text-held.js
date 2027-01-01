// Comprehensive GC-hold tests: every single `hold` in mine/s/text.lsr must fail
// in GC=2 mode if removed! Each test creates a fresh heap string/object that ONLY
// exists as a local variable in text.lsr across a JS callback that triggers GC + allocates.

const junk = () => {
  let a = [];
  for (let i = 0; i < 40; i++) a.push("junk_" + i + "_" + (i * 7));
  return a.length;
};
const fresh = (s) => ("_" + s + "_").slice(1, -1); // fresh heap string, not interned or held elsewhere
const coerceNum = (v) => ({ valueOf() { junk(); return v; } });
const coerceStr = (v) => ({ toString() { junk(); return fresh(v); } });
const coerceObjStr = (v) => ({ toString() { junk(); return fresh(v); } });

const out = [];

// 1. new String(x) — holds nt (if custom new.target with getter prototype) and s across prototype_for
{
  const Sub = new Proxy(function () {}, {
    get(target, prop, recv) {
      if (prop === "prototype") { junk(); return String.prototype; }
      return Reflect.get(target, prop, recv);
    }
  });
  // `s` is fresh from coerceStr, must survive Sub.prototype getter!
  const boxed = Reflect.construct(String, [coerceStr("hello_ctor")], Sub);
  out.push("ctor:" + boxed.valueOf());

  // Also test nt held across a0.toString() (nested Reflect.construct overwrites W.newt!)
  function Inner() {}
  const sub2 = new Proxy(function () {}, {
    get(target, prop, recv) {
      if (prop === "prototype") { junk(); return String.prototype; }
      return Reflect.get(target, prop, recv);
    }
  });
  const boxed2 = Reflect.construct(String, [{
    toString() {
      // Nested constructor overwrites W.newt AND triggers GC!
      Reflect.construct(String, ["inner"], Inner);
      junk();
      return fresh("outer_val");
    }
  }], sub2);
  out.push("ctor2:" + boxed2.valueOf());
}

// 2. String.raw — holds o, r, l across elem_at / to_text
{
  const makeRaw = () => {
    const arr = {
      get length() { junk(); return 3; },
      get 0() { junk(); return coerceStr("rawA"); },
      get 1() { junk(); return coerceStr("rawB"); },
      get 2() { junk(); return coerceStr("rawC"); },
    };
    return { get raw() { junk(); return arr; } };
  };
  out.push("raw:" + String.raw(makeRaw(), coerceStr("sub1"), coerceStr("sub2")));
}

// 3. String.prototype.at / charAt / charCodeAt / codePointAt — holds s across arg ToNumber
out.push("at:" + String.prototype.at.call(coerceStr("abcdef"), coerceNum(-2)));
out.push("charAt:" + String.prototype.charAt.call(coerceStr("abcdef"), coerceNum(3)));
out.push("charCodeAt:" + String.prototype.charCodeAt.call(coerceStr("abcdef"), coerceNum(4)));
out.push("codePointAt:" + String.prototype.codePointAt.call(coerceStr("a😀b"), coerceNum(1)));

// 4. slice / substring / substr — holds s across a0 and a1 ToNumber
out.push("slice:" + String.prototype.slice.call(coerceStr("0123456789"), coerceNum(2), coerceNum(-2)));
out.push("substring:" + String.prototype.substring.call(coerceStr("0123456789"), coerceNum(7), coerceNum(3)));
out.push("substr:" + String.prototype.substr.call(coerceStr("0123456789"), coerceNum(-6), coerceNum(4)));

// 5. concat — holds s, each short-path part t (<=8 args), and long-path list l (>8 args)
out.push("concat_short:" + String.prototype.concat.call(
  coerceStr("S0"), coerceStr("S1"), coerceStr("S2"), coerceStr("S3")
));
out.push("concat_long:" + String.prototype.concat.call(
  coerceStr("L0"),
  coerceStr("L1"), coerceStr("L2"), coerceStr("L3"), coerceStr("L4"),
  coerceStr("L5"), coerceStr("L6"), coerceStr("L7"), coerceStr("L8"),
  coerceStr("L9"), coerceStr("L10")
));

// 6. repeat — holds s across count ToNumber
out.push("repeat:" + String.prototype.repeat.call(coerceStr("xy"), coerceNum(3)));

// 7. padStart / padEnd — holds s across maxLength ToLength and fillString ToString
out.push("padStart:" + String.prototype.padStart.call(coerceStr("hi"), coerceNum(7), coerceStr("+-")));
out.push("padEnd:" + String.prototype.padEnd.call(coerceStr("hi"), coerceNum(7), coerceStr("+-")));

// 8. indexOf / lastIndexOf / includes / startsWith / endsWith — holds s across arg0 ToString, and holds both s and t across arg1 ToNumber!
out.push("indexOf:" + String.prototype.indexOf.call(coerceStr("ab_cd_cd_ef"), coerceStr("cd"), coerceNum(4)));
out.push("lastIndexOf:" + String.prototype.lastIndexOf.call(coerceStr("ab_cd_cd_ef"), coerceStr("cd"), coerceNum(5)));
out.push("includes:" + String.prototype.includes.call(coerceStr("ab_cd_ef"), coerceStr("cd"), coerceNum(2)));
out.push("startsWith:" + String.prototype.startsWith.call(coerceStr("ab_cd_ef"), coerceStr("cd"), coerceNum(3)));
out.push("endsWith:" + String.prototype.endsWith.call(coerceStr("ab_cd_ef"), coerceStr("cd"), coerceNum(5)));

// 9. match / search / matchAll (with_re) — holds s across pattern ToString, holds rv across Symbol method get & call
{
  out.push("match:" + String.prototype.match.call(coerceStr("foo123bar"), coerceStr("\\d+"))[0]);
  out.push("search:" + String.prototype.search.call(coerceStr("foo123bar"), coerceStr("123")));
  out.push("matchAll:" + [...String.prototype.matchAll.call(coerceStr("a1b2c3"), coerceStr("\\d"))].map(x => x[0]).join(","));
  // Specifically test holding `rv` across `get(rv, Symbol.match)` via a getter on RegExp.prototype[Symbol.match]!
  const origMatch = RegExp.prototype[Symbol.match];
  Object.defineProperty(RegExp.prototype, Symbol.match, {
    configurable: true,
    get() { junk(); return origMatch; }
  });
  out.push("match_rv_hold:" + String.prototype.match.call(coerceStr("abc789def"), coerceStr("\\d+"))[0]);
  Object.defineProperty(RegExp.prototype, Symbol.match, {
    configurable: true, writable: true, value: origMatch
  });
}

// 10. split — holds s across limit ToUint32 and separator ToString
out.push("split:" + String.prototype.split.call(coerceStr("aa::bb::cc::dd"), coerceStr("::"), coerceNum(3)).join("|"));

// 11. expand ($<name>) — holds l, t, s, named, caps, and what across named group property getter & ToString!
{
  // Case A: non-empty prefix before $<first>, $& (what), $1 (caps), $`/$' (s), $<second> (named), and trailing literal (t)
  const makeCustomRe = () => ({
    [Symbol.replace]: RegExp.prototype[Symbol.replace],
    exec(str) {
      if (this.done) return null;
      this.done = true;
      const r = [fresh("MATCHED_WHAT"), fresh("CAP1_VAL")];
      r.index = 2;
      r.groups = {
        get first() { junk(); return coerceStr("G1_VAL"); },
        get second() { junk(); return coerceStr("G2_VAL"); },
      };
      return r;
    }
  });
  const res = String.prototype.replace.call(
    coerceStr("xxMATCHED_WHATyy"),
    makeCustomRe(),
    coerceStr("PRE[$<first>|$&|$1|$`|$'|$<second>]POST")
  );
  out.push("expand_named:" + res);
}

// 12. replace / replaceAll — holds s across search ToString, holds s & t across replace ToString,
//     holds s, t, l across functional replacer calls and return ToString!
out.push("replace_str:" + String.prototype.replace.call(
  coerceStr("hello world world"), coerceStr("world"), coerceStr("earth")
));
out.push("replaceAll_str:" + String.prototype.replaceAll.call(
  coerceStr("hello world world"), coerceStr("world"), coerceStr("[$&]")
));
out.push("replace_fn:" + String.prototype.replace.call(
  coerceStr("aa_bb_aa"), coerceStr("aa"), (m, p, whole) => {
    junk();
    return coerceStr(m.toUpperCase() + "@" + p + "/" + whole.length);
  }
));
out.push("replaceAll_fn:" + String.prototype.replaceAll.call(
  coerceStr("aa_bb_aa_cc_aa"), coerceStr("aa"), (m, p, whole) => {
    junk();
    return coerceStr(m.toUpperCase() + "@" + p);
  }
));
// Functional replace returning a fresh object whose toString() runs GC (tests l, t, s held across return ToString)
out.push("replace_fn_ret_obj:" + String.prototype.replaceAll.call(
  coerceStr("xx11xx22xx"), coerceStr("xx"), (m, p) => ({
    toString() { junk(); return fresh(m.toUpperCase() + ":" + p); }
  })
));

// 13. normalize — holds s across form ToString
out.push("normalize:" + String.prototype.normalize.call(coerceStr("e\u0301"), coerceStr("NFC")).length);

// 14. localeCompare — holds s across that ToString
out.push("localeCompare:" + Math.sign(String.prototype.localeCompare.call(coerceStr("apple"), coerceStr("banana"))));

console.log(out.join("\n"));
