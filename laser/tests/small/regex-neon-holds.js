// Comprehensive GC-hold verification tests: every single `m.hold` / `m.hold_two` in
// mine/s/regex.lsr is exercised with freshly-allocated, otherwise-unreferenced heap objects
// and heavy GC churn in user callbacks / getters / valueOf / toString / Symbol.species so
// that disabling ANY individual `hold` causes a crash or wrong output under GC=2 & SLICES=2.

function churn(n = 250) {
  let a = [];
  for (let i = 0; i < n; i++) a.push("g_" + i + "_" + "Z".repeat(24));
  return a[n - 1].length;
}
function freshStr(prefix, body) {
  return (prefix + body + "_tail").slice(prefix.length, prefix.length + body.length);
}

const results = [];

// 1. s_re_exec / s_re_test / re_match_inner / re_replace_inner sticky-usual:
//    Exercise m.hold(s) in s_re_exec, s_re_test (both usual with ToLength(lastIndex) and non-usual),
//    re_match_inner (usual with non-global ToLength(lastIndex) and non-usual), and m.hold(w) in sticky-usual replace!
{
  let r = new RegExp("hello (\\w+)", "g");
  r.lastIndex = { valueOf() { churn(); return 2; } };
  let arg = { toString() { return freshStr("0123456789", "xxhello world"); } };
  let m = r.exec(arg);
  results.push("exec_hold:" + m[0] + ":" + m[1] + ":" + r.lastIndex);

  let r2 = new RegExp("world", "y");
  r2.lastIndex = { valueOf() { churn(); return 6; } };
  let arg2 = { toString() { return freshStr("0123456789", "hello world!"); } };
  results.push("test_hold_usual:" + r2.test(arg2));

  let r3 = new RegExp("world", "y");
  r3.lastIndex = { valueOf() { churn(); return 6; } };
  let arg3 = { toString() { return freshStr("0123456789", "hello world!"); } };
  results.push("match_hold_usual:" + String.prototype.match.call(arg3, r3)[0]);

  let r4 = new RegExp("world", "y");
  r4.lastIndex = { valueOf() { churn(); return 6; } };
  let arg4 = { toString() { return freshStr("0123456789", "hello world!"); } };
  let rep4 = { toString() { return freshStr("aaaaaaaaaa", "UNIVERSE"); } };
  results.push("rep_sticky_w_hold:" + RegExp.prototype[Symbol.replace].call(r4, arg4, rep4));
}

// 2. exec_any line 551: m.hold_two(v, s) across field(v, "exec") getter & call(fv, v, [s])
{
  let o = {
    get exec() {
      churn();
      return (str) => { churn(); return str.includes("needle") ? ["needle"] : null; };
    }
  };
  let s = { toString() { return freshStr("aaaaaaaaaa", "haystack_needle_end"); } };
  results.push("exec_any_hold:" + RegExp.prototype.test.call(o, s));
}

// 3. re_match_inner lines 684 (s), 692 (l), 697 (y)
{
  let calls = 0;
  let o = {
    lastIndex: 0,
    get flags() { churn(); return "gu"; },
    exec(str) {
      churn();
      calls++;
      if (calls === 1) {
        return {
          get 0() { churn(); return { toString() { churn(); return "first_" + str.slice(0, 4); } }; }
        };
      }
      if (calls === 2) {
        return {
          get 0() { churn(); return { toString() { churn(); return ""; } }; }
        };
      }
      return null;
    }
  };
  let m = RegExp.prototype[Symbol.match].call(o, { toString() { return freshStr("pppppppppp", "abcdef_long_string"); } });
  results.push("match_holds:" + m.join("|"));
}

// 4. s_re_matchall lines 720 (s), 749 (c), 751 (f), 754 (q)
//    Make `c` a freshly created constructor returned from Symbol.species getter (unreferenced elsewhere!),
//    `f` a freshly created flags string returned from flags getter,
//    `q` a freshly created matcher object returned from `new c(...)`,
//    and churn inside flags getter, constructor, lastIndex getter, and q.lastIndex setter!
{
  let base = {
    constructor: {
      get [Symbol.species]() {
        churn();
        return function FreshCtor(re, fl) {
          churn();
          return {
            _fl: fl,
            _li: 0,
            set lastIndex(v) { churn(); this._li = v; },
            get lastIndex() { churn(); return this._li; },
            exec(str) {
              churn();
              if (this._li === 3) { this._li = 99; return [str.slice(3, 8) + "_" + this._fl]; }
              return null;
            }
          };
        };
      }
    },
    get flags() { churn(); return freshStr("xxxxxxxxxx", "gi"); },
    get lastIndex() { churn(); return { valueOf() { churn(); return 3; } }; }
  };
  let it = RegExp.prototype[Symbol.matchAll].call(base, { toString() { return freshStr("zzzzzzzzzz", "012alpha89"); } });
  let out = [];
  for (let x of it) out.push(x[0]);
  results.push("matchall_holds:" + out.join(","));
}

// 5. s_it_next_match line 811 (y): hold `y` across y[0], ToString(y[0]), lastIndex get/set, then return y!
{
  let n = 0;
  let fakeCtor = function () {
    return {
      _li: 0,
      get lastIndex() { churn(); return this._li; },
      set lastIndex(v) { churn(); this._li = v; },
      exec(s) {
        churn();
        if (n++ < 2) {
          return { get 0() { churn(); return ""; }, tag: "k" + n };
        }
        return null;
      }
    };
  };
  let holder = { constructor: { [Symbol.species]: fakeCtor }, flags: "gu", lastIndex: 0 };
  let it = RegExp.prototype[Symbol.matchAll].call(holder, "a😀b");
  let out = [];
  for (let v of it) out.push(v.tag);
  results.push("it_next_hold:" + out.join(","));
}

// 6. re_search_inner lines 850 (s), 852 (old), 856 (y)
//    `old` is a freshly allocated object returned from `lastIndex` getter (not held anywhere else!),
//    `y` is a freshly allocated match object returned from `exec` (not held anywhere else!) whose `index` is read AFTER lastIndex is restored!
{
  let curLi = null;
  let restoredTag = "";
  let firstRead = true;
  let o = {
    get lastIndex() {
      churn();
      if (firstRead) { firstRead = false; return { tag: "fresh_old_li" }; }
      return curLi;
    },
    set lastIndex(v) {
      churn();
      curLi = v;
      if (v && typeof v === "object") restoredTag = v.tag;
    },
    exec(str) {
      churn();
      curLi = 42;
      return { get index() { churn(); return str.length + 7; } };
    }
  };
  let idx = RegExp.prototype[Symbol.search].call(o, { toString() { return freshStr("qqqqqqqqqq", "search_target_text"); } });
  results.push("search_holds:" + idx + ":" + restoredTag);
}

// 7. replace_by_fn8 lines 1175 (l), 1179 (match slice), 1180 (a, s)
{
  let s7a = { toString() { return freshStr("0000000000", "foo bar baz qux foo bar"); } };
  let r7a = RegExp.prototype[Symbol.replace].call(/[a-z]+/g, s7a, (m, i, str) => {
    churn();
    return { toString() { churn(); return m.toUpperCase() + i + str.length; } };
  });
  results.push("rep_fn8_holds:" + r7a.slice(0, 28));
}

// 8. re_replace_inner usual lines 1257 (s), 1262 (w), 1309 (l), 1326 (captures), 1328 (a0, s), 1331 (groups)
{
  let s8 = { toString() { return freshStr("1111111111", "k1=v1 k2=v2 k3=v3"); } };
  let r8 = RegExp.prototype[Symbol.replace].call(/(?<k>\w+)=(?<v>\w+)/g, s8, (m, g1, g2, idx, str, grp) => {
    churn();
    for (let i = 0; i < 30; i++) new RegExp("tmp_" + i + "_" + idx, "g").test("tmp_" + i);
    return { toString() { churn(); return m + "|" + g1 + ":" + g2 + "@" + idx + "/" + grp.k + "=" + grp.v + "#" + str.length; } };
  });
  results.push("rep_usual_fn_holds:" + r8.slice(0, 44));
}

// 9. re_replace_inner non-usual lines 1257 (s), 1262 (w), 1364 (l), 1371 (all), 1391 (t),
//    1405 (zk), 1410 (p, s), 1411 (gnames for fn), 1419 (gnames for expand), 1421 (e)
{
  function makeCustom() {
    let step = 0;
    return {
      lastIndex: 0,
      get flags() { churn(); return "g"; },
      get global() { churn(); return true; },
      exec(str) {
        churn();
        step++;
        if (step === 1) return {
          length: 2,
          get 0() { churn(); return { toString() { churn(); return freshStr("2222222222", "aa"); } }; },
          get 1() { churn(); return { toString() { churn(); return freshStr("3333333333", "A1"); } }; },
          get index() { churn(); return 1; },
          get groups() {
            churn();
            return {
              get x() { churn(); return { toString() { churn(); return freshStr("4444444444", "GX"); } }; },
              get y() { churn(); return { toString() { churn(); return freshStr("5555555555", "GY"); } }; }
            };
          }
        };
        if (step === 2) return {
          length: 2,
          get 0() { churn(); return "bb"; },
          get 1() { churn(); return "B1"; },
          get index() { churn(); return 5; },
          get groups() {
            churn();
            return { get x() { churn(); return "HX"; }, get y() { churn(); return "HY"; } };
          }
        };
        return null;
      }
    };
  }
  let sObj = { toString() { return freshStr("6666666666", "0aa34bb78"); } };
  let wObj = { toString() { churn(); return freshStr("7777777777", "($1/$<x>+$<y>)"); } };
  let r9a = RegExp.prototype[Symbol.replace].call(makeCustom(), sObj, wObj);
  let r9b = RegExp.prototype[Symbol.replace].call(makeCustom(), sObj, (m, g1, idx, str, grp) => {
    churn();
    return { toString() { churn(); return m + "+" + g1 + "+" + idx + "+" + str.length + "+" + grp.x; } };
  });
  results.push("rep_nonusual_holds:" + r9a + "|" + r9b);
}

// 10. re_split_inner lines 1504 (s), 1517 (l), 1519 (c), 1523 (f), 1526 (q), 1545 (y)
{
  let cnt = 0;
  let sp = {
    constructor: {
      get [Symbol.species]() {
        churn();
        return function FreshSplitCtor(pat, fl) {
          churn();
          return {
            _fl: fl,
            _li: 0,
            get lastIndex() { churn(); return this._li; },
            set lastIndex(v) { churn(); this._li = v; },
            exec(str) {
              churn();
              if (this._li === 2) {
                this._li = 4;
                return {
                  length: 3,
                  get 0() { churn(); return "::"; },
                  get 1() { churn(); return "C1_" + (++cnt) + "_" + fl; },
                  get 2() { churn(); return "C2"; }
                };
              }
              return null;
            }
          };
        };
      }
    },
    get flags() { churn(); return freshStr("8888888888", "i"); }
  };
  let parts = RegExp.prototype[Symbol.split].call(sp, { toString() { return freshStr("9999999999", "ab::cd::ef"); } }, { valueOf() { churn(); return 10; } });
  results.push("split_holds:" + parts.join("|"));
}

// 11. s_rx_direct lines 1593 (v, s), 1594 (x) — called via String.prototype.replace/split/match/search
//     Also ensures `v`, `s`, `x` are freshly created unreferenced heap values inside the expression!
{
  let r11 = freshStr("aaaaaaaaaa", "foo123bar456baz").replace(new RegExp("(\\d+)", "g"), function freshCb(m, g1) {
    churn();
    return "[" + g1 + "]";
  });
  let s11 = freshStr("bbbbbbbbbb", "foo123bar456baz").split(new RegExp("\\d+"), {
    valueOf() { churn(); return 2; }
  });
  results.push("rx_direct_holds:" + r11 + "|" + s11.join(","));
}

// 12. s_c_regexp lines 1612 (nt), 1626 (src), 1630 (fl), 1635 (proto), 1639 (s)
//     Create a fresh subclass whose `prototype` getter returns a fresh object (not stored elsewhere!)
//     and churn inside `source` getter, `flags` getter, `ToString(source)`, and `ToString(flags)`!
{
  let FreshSub = new Proxy(function () {}, {
    get(target, prop) {
      if (prop === "prototype") {
        churn();
        return Object.setPrototypeOf({ marker: "fresh_proto_ok" }, RegExp.prototype);
      }
      return target[prop];
    }
  });
  let patLike = {
    get [Symbol.match]() { churn(); return true; },
    get source() { churn(); return { toString() { churn(); return freshStr("bbbbbbbbbb", "foo(\\d+)"); } }; },
    get flags() { churn(); return { toString() { churn(); return freshStr("cccccccccc", "gi"); } }; }
  };
  let inst = Reflect.construct(RegExp, [patLike], FreshSub);
  results.push("ctor_holds:" + inst.marker + ":" + inst.source + ":" + inst.flags + ":" + inst.exec("FOO42")[1]);

  // Also test RegExp() without `new` where constructor check runs after is_regexp churn
  let patLike2 = {
    get [Symbol.match]() { churn(); return true; },
    get constructor() { churn(); return RegExp; }
  };
  results.push("ctor_same:" + (RegExp(patLike2) === patLike2));
}

// 13. s_re_compile line 1659 (s)
{
  let r = new RegExp("old");
  r.compile(
    { toString() { churn(); return freshStr("dddddddddd", "new(\\d+)"); } },
    { toString() { churn(); return freshStr("eeeeeeeeee", "g"); } }
  );
  results.push("compile_hold:" + r.exec("new99")[1]);
}

// 14. s_re_string line 1753 (s)
{
  let o = {
    get source() { churn(); return { toString() { churn(); return freshStr("ffffffffff", "src_payload_12345"); } }; },
    get flags() { churn(); return { toString() { churn(); return freshStr("gggggggggg", "gim"); } }; }
  };
  results.push("tostring_hold:" + RegExp.prototype.toString.call(o));
}

for (const line of results) console.log(line);
