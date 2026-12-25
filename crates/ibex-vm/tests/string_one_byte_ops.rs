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
