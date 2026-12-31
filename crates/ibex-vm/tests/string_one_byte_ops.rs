//! Direct paths for one-byte text, checked against definitions written in JavaScript.
//! @ref LLP 0007.020#2.6 — replace, pad, trim, case and concat without UTF-16 copies

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};

fn eval(src: &str) -> String {
    let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig { fuel_budget: 2_000_000_000, ..VmConfig::default() }).expect("vm");
    let _ = vm.run_module(ibc).expect("run");
    let v = vm.get_global("__out");
    vm.format_value(v)
}

#[test]
fn one_byte_text_operations_match_their_definitions() {
    let out = eval(
        r#"
        // One unit at a time, so that nothing here takes the paths under test.
        const units = s => { const out = []; for (let i = 0; i < s.length; i++) out.push(s.charCodeAt(i)); return out; };
        const text = list => { let s = ""; for (const u of list) s += String.fromCharCode(u); return s; };
        const same = (a, b) => {
            if (a.length !== b.length) return false;
            for (let i = 0; i < a.length; i++) if (a.charCodeAt(i) !== b[i]) return false;
            return true;
        };
        const at = (s, p, from) => {
            outer: for (let i = from; i + p.length <= s.length; i++) {
                for (let j = 0; j < p.length; j++) if (s[i + j] !== p[j]) continue outer;
                return i;
            }
            return -1;
        };
        const replace = (s, p, r, all) => {
            const out = []; let end = 0;
            for (let i = at(s, p, 0); i >= 0; i = all && p.length ? at(s, p, i + p.length) : -1) {
                out.push(...s.slice(end, i), ...r); end = i + p.length;
            }
            out.push(...s.slice(end)); return out;
        };
        const pad = (s, n, f, start) => {
            const fill = []; while (f.length && s.length + fill.length < n) fill.push(f[fill.length % f.length]);
            return start ? [...fill, ...s] : [...s, ...fill];
        };
        const space = u => u >= 9 && u <= 13 || u === 32 || u === 160;
        const trim = (s, a, b) => {
            let i = 0, j = s.length;
            while (a && i < j && space(s[i])) i++;
            while (b && j > i && space(s[j - 1])) j--;
            return s.slice(i, j);
        };
        const lower = s => s.map(u => u >= 65 && u <= 90 ? u + 32 : u), upper = s => s.map(u => u >= 97 && u <= 122 ? u - 32 : u);
        const long = "Ab c-".repeat(5000), bad = [];
        const words = ["", "a", "aa", "aaa", " \tb a\u00a0", "Mixed Case-9", "\u00e9-\u00ff", "\u0100a", "x".repeat(127) + "Y", " " + "y".repeat(128), long, " " + long + "\n", "  \u00e9" + long + " "];
        const check = (name, got, want) => { if (!same(got, want)) bad.push(name); };
        for (const s of words) {
            const u = units(s);
            check("trim", s.trim(), trim(u, true, true));
            check("trimStart", s.trimStart(), trim(u, true, false));
            check("trimEnd", s.trimEnd(), trim(u, false, true));
            if (u.every(c => c < 128)) { check("lower", s.toLowerCase(), lower(u)); check("upper", s.toUpperCase(), upper(u)); }
            for (const p of ["a", "aa", " ", "-", "Ab", "\u00e9", "\u0100", "zz"]) for (const r of ["", "a", "aaa", "\u00ff", "\u0100", "$", "x$x"]) {
                check("replace " + p + r, s.replace(p, r), replace(u, units(p), units(r), false));
                check("replaceAll " + p + r, s.replaceAll(p, r), replace(u, units(p), units(r), true));
            }
            for (const n of [-1, NaN, 0, 5, 127, 128, 129, 30000]) for (const f of ["", " ", "ab", "a\u00e9b", "\u00e9b", "\u0100"]) {
                check("padStart", s.padStart(n, f), pad(u, n, units(f), true));
                check("padEnd", s.padEnd(n, f), pad(u, n, units(f), false));
            }
            check("padEnd default", s.padEnd(140), pad(u, 140, [32], false));
            for (const t of words.slice(0, 11)) check("concat", s.concat(t, "", "z"), [...u, ...units(t), 122]);
        }
        // Special replacement patterns, coercion order and the size limit still apply.
        const log = [], spy = (n, v) => ({ toString() { log.push(n); return v; } });
        const special = "a-b".replaceAll("-", "[$&$`$'$$]") + "aXa".replace("X", (m, i, all) => m + i + all) + "ab".replaceAll("", "-") + "ab".replace("", "-");
        const coerced = "a1".concat(spy("x", "p"), spy("y", "q")) + "a1".replace(spy("s", "1"), spy("r", "2")) + log;
        let limit; try { "a".padEnd(1e9); } catch (e) { limit = e.name; }
        globalThis.__out = [bad.slice(0, 5), special, coerced, limit].join("|");
    "#,
    );
    assert_eq!(out, "|a[-ab$]baX1aXaa-a-b--ab|a1pqa2x,y,s,r|RangeError");
}

#[test]
fn short_matches_of_wide_text_equal_plain_strings() {
    let out = eval(
        r#"
        const wide = "\u2713 one two \u00e9t\u00e9 1 " + "w".repeat(128) + " " + "v".repeat(129) + " \u0100b", seen = new Map();
        for (const w of wide.match(/[^ ]+/g).concat(wide.split(/ /))) seen.set(w, (seen.get(w) ?? 0) + 1);
        const keys = ["\u2713", "one", "two", "\u00e9t\u00e9", "1", "w".repeat(128), "v".repeat(129), "\u0100b"];
        globalThis.__out = keys.map(k => seen.get(k)).join() + seen.size + /(\d) (w+)/.exec(wide)[1].codePointAt(0);
    "#,
    );
    assert_eq!(out, "2,2,2,2,2,2,2,2849");
}

#[test]
fn string_replace_str_fast_path_and_edge_cases() {
    let out = eval(
        r#"
        const out = [];
        const s = "  /api/v1/users/profile?tab=settings  ";
        out.push(s.replace("/v1/", "/v2/").trim());
        out.push(s.replace("/v9/", "/v2/").trim());
        out.push("abc".replace("", "X"));
        out.push("ab".replace("b", ""));
        out.push("a".replace("a", ""));
        out.push("hello world".replace("world", "$&$&"));
        out.push("hello world".replace("world", "$$"));
        out.push("abc".replace("b", "$`|$'"));
        out.push("héllo".replace("é", "e"));
        out.push("hello".replace("e", "€"));
        out.push("abc".replace("b"));
        out.push("aaa".replace("a", "b"));
        // Verify long strings and fuel parity.
        const longS = "x".repeat(500) + "NEEDLE" + "y".repeat(500);
        out.push(longS.replace("NEEDLE", "OK").length);
        globalThis.__out = out.join("|");
    "#,
    );
    assert_eq!(
        out,
        "/api/v2/users/profile?tab=settings|/api/v1/users/profile?tab=settings|Xabc|a||hello worldworld|hello $|aa|cc|hello|h€llo|aundefinedc|baa|1002"
    );
}

#[test]
fn date_now_c_fast_path_respects_host_clocks() {
    use ibex_vm::host::HostClock;
    let src = "let s = 0; for (let i = 0; i < 64; i++) s = Date.now(); globalThis.__out = s;";
    let ibc = compile_source(src, &CompileOptions::default()).unwrap();

    // System clock returns realistic epoch ms.
    let mut vm = Vm::new(VmConfig::default()).unwrap();
    vm.run_module(ibc.clone()).unwrap();
    let sys_ms = vm.get_global("__out").as_f64().unwrap();
    assert!(sys_ms >= 1_700_000_000_000.0, "expected system epoch ms, got {sys_ms}");

    // Switching to Fixed via set_host_clock disables the C system-clock fast path.
    vm.set_host_clock(HostClock::Fixed(1_234_567_890));
    vm.run_module(ibc.clone()).unwrap();
    assert_eq!(vm.get_global("__out").as_f64(), Some(1_234_567_890.0));

    // Direct mutation of host_env.clock is also respected at dispatch entry.
    vm.host_env.clock = HostClock::Fixed(42);
    vm.run_module(ibc.clone()).unwrap();
    assert_eq!(vm.get_global("__out").as_f64(), Some(42.0));

    // Switching back to System re-enables the C fast path.
    vm.set_host_clock(HostClock::System);
    vm.run_module(ibc).unwrap();
    assert!(vm.get_global("__out").as_f64().unwrap() >= sys_ms);

    // Mid-run clock mutations from an external native (both via host_env_mut() and direct
    // host_env.clock writes) must immediately take effect on Date.now() within the same run.
    fn clock_mutator(
        vm: &mut Vm,
        _this: ibex_value::Value,
        _args: &[ibex_value::Value],
        op_id: u16,
    ) -> Result<ibex_value::Value, ibex_value::Value> {
        match op_id {
            0 => vm.host_env_mut().clock = HostClock::Fixed(42),
            1 => vm.host_env.clock = HostClock::Fixed(99),
            _ => vm.host_env.clock = HostClock::System,
        }
        Ok(ibex_value::Value::UNDEFINED)
    }
    let mod_id = ibex_vm::host::register_external_native(&mut vm, clock_mutator);
    for (name, op_id) in [("freezeMut", 0u16), ("freezeDirect", 1u16), ("unfreeze", 2u16)] {
        let f = ibex_vm::host::alloc_external_native_fn(&mut vm, name, mod_id, op_id).unwrap();
        vm.set_global(name, ibex_value::Value::from_object(f)).unwrap();
    }

    let mid_src = r#"
        const t0 = Date.now();
        freezeMut();
        const a = Date.now() + "," + new Date().getTime();
        freezeDirect();
        const b = Date.now() + "," + new Date().getTime();
        unfreeze();
        const t1 = Date.now();
        globalThis.__out = a + "|" + b + "|" + (t1 >= t0);
    "#;
    let mid_ibc = compile_source(mid_src, &CompileOptions::default()).unwrap();
    vm.run_module(mid_ibc).unwrap();
    let mid_out = vm.get_global("__out");
    assert_eq!(vm.format_value(mid_out), "42,42|99,99|true");
}

#[test]
fn leaf_getter_this_field_handles_inline_overflow_deleted_and_poly() {
    let out = eval(
        r#"
        class Box {
          constructor(v) { this._v = v; }
          get val() { return this._v; }
        }
        const a = new Box(10);
        const b = new Box(20);
        b.extra = 1; // different shape (polymorphic)
        let sum = 0;
        for (let i = 0; i < 100; i++) sum += a.val;
        a._v = 15;
        const afterMut = a.val;
        const poly = b.val;
        delete a._v;
        const afterDel = String(a.val);
        const own = { _v: 7, get val() { return this._v; } };
        let ownSum = 0;
        for (let i = 0; i < 100; i++) ownSum += own.val;
        // Overflow property beyond inline slots.
        const big = new Box(1);
        for (let i = 0; i < 40; i++) big["k" + i] = i;
        Object.defineProperty(big, "k39g", { get() { return this.k39; } });
        const ovf = big.k39g + big.k39g;
        globalThis.__out = [sum, afterMut, poly, afterDel, ownSum, ovf].join(",");
    "#,
    );
    assert_eq!(out, "1000,15,20,undefined,700,78");
}
