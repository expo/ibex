use super::*;

#[test]
fn literal_branches_keep_strict_comparison_and_cold_loads() {
    let ibc = compile_js(
        r#"
        function tag(x) {
            switch (x) {
                case "a\0b": return 1;
                case "a\0c": return 2;
                case "a\0b": return 3;
                case '"\\??/': return 4;
                case "": return 5;
                case "é": return 6;
                default: return 0;
            }
        }
        function dispatch(x) {
            if (x === "0123456789abcdef0123456789abcdef") return -1;
            if (x === "0123456789abcdef0123456789abcdefg") return -2;
            let n = 0;
            for (let k = 0; k < 2; k++) {
                if (x !== "event_100") n++;
                switch (x) {
                    case "event_100": n += 10; break;
                    case "event_101": n += 20;
                    case "event_102": n += 30; break;
                    default: n += 40;
                }
            }
            return n;
        }
        function choose(x, b) {
            if (x === (b ? "first" : "second")) return 1;
            return 0;
        }
        const prefix = "0123456789abcdef", long = "x".repeat(20000) + "event_101";
        const cases = [prefix + prefix, prefix + prefix + "g", prefix + prefix + "h",
            prefix + "0123456789abcdeX", "a\0b", "a\0c", "a\0d", '"\\??/', "", "é", "event_100",
            "event_101", "event_102", "event_103", "event_" + 100, "Āevent_100".slice(1),
            long.slice(-9), long.slice(-10), "Ā".repeat(3), "Ā".repeat(32), 0, null, undefined, true,
            { toString() { throw 1; } }, Symbol("event_100"), new String("event_100")];
        // A jump can skip the adjacent load and leave "first" in the right operand.
        const out = [choose("second", true), choose("first", true), choose("second", false)];
        for (let i = 0; i < cases.length * 3; i++) {
            const x = cases[i % cases.length];
            out.push(tag(x), dispatch(x));
        }
        print(out.join(","));
        "#,
    );
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains(r#"\x61\x00\x62"#));
    assert!(c.contains(r#"\x65\x76\x65\x6e\x74\x5f\x31\x30\x30"#));
    check_stepped(&ibc, "literal-branches", true);
}

#[test]
fn single_unit_ordering_preserves_conversion_and_prefix_rules() {
    let ibc = compile_js(
        r#"
        function compare(x) {
            return [x < "m", x <= "m", x > "m", x >= "m", x >= "\0", x <= "é"].join("/");
        }
        function choose(x, b) { return x >= (b ? "a" : "z"); }
        let count = 0;
        const obj = { valueOf() { count++; return "m"; } };
        for (const x of ["", "\0", "a", "m", "ma", "n", "ÿ", "Ā", "😀",
                         "m".repeat(2000).slice(-1), 0, true, null, undefined, obj, new String("a")]) {
            print(compare(x), choose(x, true), choose(x, false));
        }
        print(count);
        try { compare(Symbol("a")); } catch (e) { print(e.name); }
        try { compare({ valueOf() { throw 17; } }); } catch (e) { print(e); }
        "#,
    );
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(c.contains("OFF_STR_INLINE_DATA] >= 109"));
    check_stepped(&ibc, "single-unit-ordering", true);
}
