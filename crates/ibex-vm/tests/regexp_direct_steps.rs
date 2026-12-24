//! The direct steps of `matchAll` and of function replacers, where scripts can replace a method.
//! @ref LLP 0007.020#2.6 — scans, iterator steps and one-byte results

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};

fn eval(src: &str) -> String {
    let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig { lockdown: false, fuel_budget: 2_000_000_000, ..VmConfig::default() }).expect("vm");
    let _ = vm.run_module(ibc).expect("run");
    let v = vm.get_global("__out");
    vm.format_value(v)
}

#[test]
fn match_all_notices_replaced_methods() {
    let out = eval(
        r#"
        const log = [];
        const walk = it => { const seen = []; for (const m of it) seen.push(m[0] + m.index); return seen.join(); };
        log.push(walk("a1b22".matchAll(/\d+/g)), walk("aéb".matchAll(/(?:)/gu)));
        const own = RegExp.prototype.exec;
        let calls = 0;
        const it = "a1b22".matchAll(/\d+/g);
        RegExp.prototype.exec = function (s) { calls++; return own.call(this, s); };
        log.push(walk(it), calls);
        RegExp.prototype.exec = own;
        class Loud extends RegExp { exec(s) { calls += 10; return super.exec(s); } }
        log.push(walk("a1b22".matchAll(new Loud("\\d+", "g"))), calls);
        const proto = Object.getPrototypeOf(it), next = proto.next;
        proto.next = function () { calls += 100; return next.call(this); };
        log.push(walk("a1b22".matchAll(/\d+/g)), calls);
        proto.next = next;
        const done = "a1".matchAll(/\d/g);
        const first = done.next(), last = done.next();
        log.push(first.value[0], first.done, last.value, last.done, done.next().done);
        try { next.call({}); } catch (e) { log.push(e.name); }
        globalThis.__out = log.join(" ");
        "#,
    );
    assert_eq!(out, "11,223 0,1,2,3 11,223 3 11,223 33 11,223 333 1 false  true true TypeError");
}

#[test]
fn function_replacers_widen_only_when_a_piece_needs_it() {
    let out = eval(
        r#"
        const log = [], text = "one two one";
        log.push(text.replaceAll("one", (m, at, s) => m + at + s.length));
        log.push(text.replaceAll("one", (m, at) => at ? "é" : "✓"), text.replace("one", () => "\ud83d"));
        log.push(text.replaceAll("one", () => null), text.replaceAll("one", () => ({ toString: () => 1.5 })));
        log.push(text.replace(/(o)ne/g, (m, o, at) => at ? "✓" : o), text.replaceAll("no", () => "x"));
        log.push("aa".replaceAll("a", () => "").length, "é1é".replaceAll("é", () => "ÿ"));
        // Matches are found first, and each callback can allocate enough to move the text.
        let kept = [];
        log.push(text.replaceAll("one", () => { for (let i = 0; i < 20000; i++) kept = [kept.length, i + "x"]; return "1"; }));
        try { text.replaceAll("one", () => { throw new Error("stop"); }); } catch (e) { log.push(e.message); }
        try { text.replaceAll("one", () => Symbol()); } catch (e) { log.push(e.name); }
        globalThis.__out = log.join("|") === [
            "one011 two one811", "✓ two é", "\ud83d two one", "null two null", "1.5 two 1.5", "o two ✓", text,
            0, "ÿ1ÿ", "1 two 1", "stop", "TypeError"].join("|");
        "#,
    );
    assert_eq!(out, "true");
}
