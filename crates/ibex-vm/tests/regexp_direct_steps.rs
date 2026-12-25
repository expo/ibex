//! The direct steps of `matchAll` and of function replacers, where scripts can replace a method.
//! @ref LLP 0007.020#2.6 — scans, iterator steps and one-byte results

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};

fn eval(src: &str) -> String {
    eval_with(src, 2_000_000_000)
}

fn eval_with(src: &str, fuel_budget: u64) -> String {
    let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
    let mut vm = Vm::new(VmConfig { lockdown: false, fuel_budget, ..VmConfig::default() }).expect("vm");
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

// @ref LLP 0003#2 — the shortcut for an unchanged expression. The expected line is Node's.
#[test]
fn match_all_starts_like_the_ordinary_algorithm() {
    let out = eval(
        r#"
        const log = [];
        const walk = it => { const seen = []; for (const m of it) seen.push(m[0] + m.index); return seen.join(); };
        // The iterator copies the expression with its lastIndex and leaves the original alone.
        const re = /\d/g; re.lastIndex = 2;
        const it = "1a2b3".matchAll(re); re.lastIndex = 5;
        log.push(walk(it), re.lastIndex, walk("aab".matchAll(/a/gy)), walk("a\u00e9b".matchAll(/./gu)));
        re.lastIndex = -3; log.push(walk("1a2".matchAll(re)), re.lastIndex);
        re.lastIndex = "1"; log.push(walk("1a2".matchAll(re)), typeof re.lastIndex);
        // Its state stays writable when frozen and stays in place when properties come and go.
        log.push(walk(Object.freeze("a1b2".matchAll(/\d/g))));
        const busy = "a1b2".matchAll(/\d/g);
        for (let i = 0; i < 40; i++) busy["p" + i] = i;
        for (let i = 0; i < 40; i += 2) delete busy["p" + i];
        log.push(walk(busy), Object.keys(busy).length, Object.getOwnPropertyNames("".matchAll(/a/g)).length);
        const all = RegExp.prototype[Symbol.matchAll];
        log.push([...all.call(/a/, "aaa")].length, [...all.call(/1/g, 212)].length);
        try { "a".matchAll(/a/); } catch (e) { log.push(e.name); }
        // Garbage collections between steps move the text, the expression and the iterator.
        let kept = [], sum = 0;
        for (const m of "k1 k22 k333 ".repeat(40).matchAll(/k(\d+)/g)) {
            for (let i = 0; i < 4000; i++) kept = [kept.length, i + "x"];
            sum += +m[1];
        }
        log.push(sum);
        // Every method the shortcut skips is used again once it is replaced.
        const proto = RegExp.prototype, seen = [];
        const swap = (key, desc, run) => {
            const old = Object.getOwnPropertyDescriptor(proto, key);
            Object.defineProperty(proto, key, { configurable: true, ...desc(old) }); run(); Object.defineProperty(proto, key, old);
        };
        const run = () => seen.push(walk("a1".matchAll(/\d/g)));
        swap("flags", old => ({ get() { seen.push("flags"); return old.get.call(this); } }), run);
        swap(Symbol.matchAll, old => ({ value(s) { seen.push("all"); return old.value.call(this, s); } }), run);
        swap(Symbol.match, () => ({ get() { seen.push("match"); } }), run);
        swap("constructor", () => ({ get() { seen.push("ctor"); return undefined; } }), run);
        const species = Object.getOwnPropertyDescriptor(RegExp, Symbol.species);
        Object.defineProperty(RegExp, Symbol.species, { configurable: true, get() { seen.push("species"); return RegExp; } });
        run(); Object.defineProperty(RegExp, Symbol.species, species); run();
        log.push(seen.join("/"));
        globalThis.__out = log.join(" ");
        "#,
    );
    assert_eq!(
        out,
        "22,34 5 a0,a1 a0,é1,b2 10,22 -3 22 string 11,23 11,23 20 0 1 1 TypeError 14240 \
         flags/flags/11/all/11/match/match/11/ctor/11/species/11/11"
    );
}

// The expected line is Node's.
#[test]
fn match_all_notices_a_replaced_species_after_a_first_call() {
    let out = eval(
        r#"
        const found = [], walk = () => { try { return [..."aba".matchAll(/a/g)].map(m => m[0]).join(""); } catch (e) { return e.name; } };
        const old = Object.getOwnPropertyDescriptor(RegExp, Symbol.species);
        const set = desc => { found.push(walk()); Object.defineProperty(RegExp, Symbol.species, { configurable: true, ...desc }); found.push(walk()); };
        // The first call caches the check of RegExp.prototype, which a change of RegExp itself need not end.
        set({ value: function () { return /b/g; } });
        set({ value: () => /b/g });
        set({ value: undefined });
        Object.defineProperty(RegExp, Symbol.species, old);
        found.push(walk(), delete RegExp[Symbol.species], walk());
        globalThis.__out = found.join(" ");
        "#,
    );
    assert_eq!(out, "aa b b TypeError TypeError aa aa true aa");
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

// The expected text is Node's. Without a fuel limit the interpreter tries the direct call first.
#[test]
fn template_replacements_agree_with_and_without_the_direct_call() {
    let src = r##"
        const out = [], say = f => { try { out.push(JSON.stringify(f())); } catch (e) { out.push(e.name); } };
        const re = /(\w)(\d+)?-?/g, one = /b+/;
        for (const to of ["", "x", "[$&]", "$1$2$3", "$$$`$'", "$<n>$", "π"]) for (const text of ["", "a1-b22", "bb", "é1b", "日b1"]) {
            re.lastIndex = 2;
            say(() => [text.replace(re, to), re.lastIndex, text.replace(one, to), text.replace(/(?<n>b)/, to), text.replace(/b/y, to)]);
        }
        say(() => " a b \n".replace(/^\s+|\s+$/g, "_") + "/usr//".replace(/\/+$/, ""));
        const odd = /b/; odd.lastIndex = { valueOf() { out.push("index"); return 0; } };
        say(() => "abc".replace(odd, "x"));
        const froze = Object.freeze(/b/g);
        say(() => "abc".replace(froze, "x"));
        const own = /b/; own.exec = () => null;
        say(() => "abc".replace(own, "x"));
        const exec = RegExp.prototype.exec;
        RegExp.prototype.exec = function (s) { out.push("exec"); return exec.call(this, s); };
        say(() => "abc".replace(/b/, "x"));
        RegExp.prototype.exec = exec;
        say(() => "abc".replace(/b/, "x"));
        RegExp.prototype[Symbol.replace] = () => "mine";
        say(() => "abc".replace(/b/, "x"));
        globalThis.__out = out.join(" ");
        "##;
    let expected = r##"["",0,"","",""] ["",0,"a1-22","a1-22","a1-b22"] ["",0,"","b","b"] ["é",0,"é1","é1","é1b"] ["日",0,"日1","日1","日b1"] ["",0,"","",""] ["xx",0,"a1-x22","a1-x22","a1-b22"] ["xx",0,"x","xb","xb"] ["éxx",0,"é1x","é1x","é1b"] ["日x",0,"日x1","日x1","日b1"] ["",0,"","",""] ["[a1-][b22]",0,"a1-[b]22","a1-[b]22","a1-b22"] ["[b][b]",0,"[bb]","[b]b","[b]b"] ["é[1][b]",0,"é1[b]","é1[b]","é1b"] ["日[b1]",0,"日[b]1","日[b]1","日b1"] ["",0,"","",""] ["a1$3b22$3",0,"a1-$1$2$322","a1-b$2$322","a1-b22"] ["b$3b$3",0,"$1$2$3","b$2$3b","$1$2$3b"] ["é1$3b$3",0,"é1$1$2$3","é1b$2$3","é1b"] ["日b1$3",0,"日$1$2$31","日b$2$31","日b1"] ["",0,"","",""] ["$b22$a1-",0,"a1-$a1-2222","a1-$a1-2222","a1-b22"] ["$b$b",0,"$","$bb","$bb"] ["é$éb$é1",0,"é1$é1","é1$é1","é1b"] ["日$日",0,"日$日11","日$日11","日b1"] ["",0,"","",""] ["$<n>$$<n>$",0,"a1-$<n>$22","a1-b$22","a1-b22"] ["$<n>$$<n>$",0,"$<n>$","b$b","$<n>$b"] ["é$<n>$$<n>$",0,"é1$<n>$","é1b$","é1b"] ["日$<n>$",0,"日$<n>$1","日b$1","日b1"] ["",0,"","",""] ["ππ",0,"a1-π22","a1-π22","a1-b22"] ["ππ",0,"π","πb","πb"] ["éππ",0,"é1π","é1π","é1b"] ["日π",0,"日π1","日π1","日b1"] "_a b_/usr" index "axc" TypeError "abc" exec "axc" "axc" "mine""##;
    assert_eq!(eval_with(src, u64::MAX), expected);
    assert_eq!(eval(src), expected);
}
