use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn edit_distance_rows_preserve_stores_lookups_and_backedge_fuel() {
    let source = include_str!("../fixtures/edit_distance_row.js");
    let ibc = compile_js(source);
    let call = " = ibex_aot_edit_row(vm, cage,";
    assert_eq!(
        ibex_aot::emit_c_module(&ibc).unwrap().matches(call).count(),
        1
    );
    for changed in [
        source.replace("previous + j + 1", "previous + j + 2"),
        source.replace(
            "const different =",
            "minimum = Number(minimum); const different =",
        ),
        source
            .replace("return minimum;", "return minimum + last;")
            .replace("for (let j", "let last = 0; for (let j")
            .replace("if (distance", "last = insert; if (distance"),
    ] {
        assert!(
            !ibex_aot::emit_c_module(&compile_js(&changed))
                .unwrap()
                .contains(call)
        );
    }
    let locked = "1/0/3|1/0/2|0/1/1|NaN/1/2|2/2/2|-1/1/undefined|0/0/0|3/3/3|1";
    let unlocked = format!("{locked}|stop|3|1|21|0");
    assert_selected_fuel_parity(
        &ibc,
        &[b"update"],
        &[(&[], locked), (&["--no-lockdown"], &unlocked)],
    );
}

#[test]
fn ascii_prefix_preserves_code_units_stores_and_backedge_fuel() {
    let ibc = compile_js(include_str!("../fixtures/ascii_prefix.js"));
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    for (name, expected) in [
        ("countBytes", true),
        ("putBytes", true),
        ("liveTemp", false),
        ("skipAhead", false),
    ] {
        let id = (0..view.header.num_functions)
            .find(|&id| {
                let function = view.function_meta(id).unwrap();
                view.string_entry(function.name_str)
                    .is_some_and(|s| s.raw == name.as_bytes())
            })
            .unwrap();
        let signature = format!("_fn_{id}_body(VmState");
        let body = c
            .split_once(&signature)
            .unwrap()
            .1
            .split("\n}")
            .next()
            .unwrap();
        assert_eq!(
            body.contains("ibex_aot_ascii_prefix(vm,"),
            expected,
            "{name}"
        );
    }
    const BASE: &str = concat!(
        "0/3/0/0,|1/4/65/1,65|7/10/700/7,103|8/11/420/8,56|",
        "4/6/324/5,99|4/5/248/4,120|6/5/256/6,57010|303/306/29694/303,99|263/265/25445/264,233|",
        "8|0,0,0,65,66|4|,65,66,67|4|0=97,1=98,2=99,3=100|",
        "6|5|0,7,128,7,7|8|5|0,66,66,66,66|4|4|8|",
        "64,65,66,67,66|6|0,65,66|3|0|7",
    );
    let unlocked = format!("{BASE}|6|4|7,128,7,7|8|4|4|97,98,99,100|8|4|4");
    assert_selected_fuel_parity(
        &ibc,
        &[b"countBytes", b"putBytes", b"liveTemp", b"skipAhead"],
        &[(&[], BASE), (&["--no-lockdown"], &unlocked)],
    );
}

#[test]
fn ascii_decode_preserves_push_spread_flushes_and_fuel() {
    let source = include_str!("../fixtures/ascii_decode.js");
    let ibc = compile_js(source);
    let call = " = ibex_aot_append_ascii(vm,";
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(c.matches(call).count(), 1);
    assert!(c.contains("if (!ibex_aot_try_char_apply(vm,"));
    for changed in [
        source.replace("byte & 128", "byte & 64"),
        source.replace("units.push(byte);", "units.push(byte + 1);"),
        source.replace("units.length >= flushAt", "units.length > flushAt"),
    ] {
        assert!(!ibex_aot::emit_c_module(&compile_js(&changed)).unwrap().contains(call));
    }
    let locked = "ABCDE?|?ABCDE?|?Z|FG|HI|20|256|K|1";
    let unlocked = format!("{locked}|BCD|3|other");
    assert_selected_fuel_parity(
        &ibc,
        &[b"readText", b"spread"],
        &[(&[], locked), (&["--no-lockdown"], &unlocked)],
    );
}

#[test]
fn string_search_checks_receiver_and_reloads_overridden_methods() {
    let ibc = compile_js(r#"
        function money(n) { return n.toFixed(2); }
        function find(s, x) { return s.indexOf(x); }
        function has(s, x) { return s.includes(x); }
        const out = [];
        for (const s of ["", "café", "a\0b", "雪!", "x".repeat(513)]) {
            out.push(find(s, ""), has(s, "é"), find(s, "\0"), has(s, "!"));
        }
        out.push(find([1, 4], 4), has([3], 3), has("abc", {toString() { return "bc"; }}));
        try { has("abc", /b/); } catch (e) { out.push(e.name); }
        out.push(money(3.125));
        if (!Object.isFrozen(String.prototype)) {
            const fixed = Number.prototype.toFixed;
            Number.prototype.toFixed = function () { return 49; };
            out.push(money(3.125));
            Number.prototype.toFixed = fixed;
            String.prototype.includes = String.prototype.indexOf;
            out.push(has("abc", "c"));
            const original = String.prototype.indexOf;
            String.prototype.indexOf = original.bind("abc");
            out.push(find("zz", "b"));
            String.prototype.indexOf = original;
            Object.defineProperty(String.prototype, "includes", {get() { return () => 17; }});
            out.push(has("abc", "z"));
        }
        print(out.join("|"));
    "#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    for bid in ["BID_STRING_INCLUDES", "BID_STRING_INDEX_OF"] {
        assert!(code.contains(&format!("if (_nbid == {bid} &&")));
    }
    assert!(code.contains("inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, &ics["));
    let base = "0|false|-1|false|0|true|-1|false|0|false|1|false|0|false|-1|true|0|false|-1|false|1|true|true|TypeError|3.13";
    let unlocked = format!("{base}|49|2|1|17");
    assert_selected_fuel_parity(&ibc, &[b"find", b"has", b"money"], &[(&[], base), (&["--no-lockdown"], &unlocked)]);
}

#[test]
fn indexed_predicate_preserves_property_access_and_call_fuel() {
    let source = include_str!("../fixtures/unit_predicate.js");
    let ibc = compile_js(source);
    let marker = " = (int)u64_to_f64(unit);";
    assert!(ibex_aot::emit_c_module(&ibc).unwrap().contains(marker));
    for changed in [
        source.replace("charCodeAt(0)", "charCodeAt(1)"),
        source.replace("n === 95", "n"),
        source.replace(
            "return accepts(s[i]);",
            "const c = s[i]; return accepts(c) && c;",
        ),
    ] {
        assert!(
            !ibex_aot::emit_c_module(&compile_js(&changed))
                .unwrap()
                .contains(marker)
        );
    }
    let base = "true|true|false|false|false|false|true|true|TypeError|TypeError|TypeError|TypeError|TypeError|true|false|stop|3";
    let locked = format!("{base}|locked");
    let unlocked = format!("{base}|true|4");
    assert_selected_fuel_parity(
        &ibc,
        &[b"accepts", b"scan"],
        &[(&[], &locked), (&["--no-lockdown"], &unlocked)],
    );
}

#[test]
fn exec_mask_misses_preserve_last_index_and_resolved_method() {
    let ibc = compile_js(r#"
        function probe(re, s) {
            const m = re.exec(s);
            return m === null ? -1 : m.index;
        }
        const re = /[!%]/, g = /[!%]/g, sticky = /[!%]/y;
        re.lastIndex = 5;
        g.lastIndex = 1;
        sticky.lastIndex = 1;
        const out = [];
        for (const s of ["", "abc", "0123", "01234", "abcd!", "0%23", "é", "雪!"]) {
            out.push(probe(re, s));
        }
        out.push(re.lastIndex, probe(g, "!a!"), g.lastIndex, probe(g, "a"), g.lastIndex);
        out.push(probe(sticky, "a!"), sticky.lastIndex, probe(/[xZ]/, "abcdZ"));
        let calls = 0;
        const obj = {get exec() {++calls; return s => ({index:s.length});}};
        out.push(probe(obj, "ab"), calls, probe({exec:re.exec.bind(/c/)}, "abc"));
        out.push(probe(re, {toString(){++calls;return "!";}}), calls);
        if (!Object.isFrozen(RegExp.prototype)) {
            const orig = RegExp.prototype.exec;
            RegExp.prototype.exec = () => ({index:42});
            out.push(probe(re, "abc"));
            RegExp.prototype.exec = orig;
        }
        print(out.join("|"));
    "#);
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(code.contains("&& aot_exec_miss(vm, cage, _tv,"));
    let base = "-1|-1|-1|-1|4|1|-1|1|5|2|3|-1|0|1|2|4|2|1|2|0|2";
    let unlocked = format!("{base}|42");
    assert_selected_fuel_parity(&ibc, &[b"probe"], &[(&[], base), (&["--no-lockdown"], &unlocked)]);
}

#[test]
fn short_string_scans_preserve_boundaries_case_and_first_match() {
    let source = r#"
        function scan(value, part) {
            const lower = value.toLowerCase();
            return [lower, lower.indexOf(part), lower.includes(part)];
        }
        for (const n of [0,1,14,15,16,17,30,31,32,33,127,241,255,256,257,511,512]) {
            const prefix = "A".repeat(n);
            for (const part of ["az","azaa","azzza","azzzzzzzzzzzzzza"]) {
                const expected = "a".repeat(n) + part + part;
                const actual = scan(prefix + part + part, part);
                if (actual[0] !== expected || actual[1] !== n || !actual[2]) throw "missed";
                const none = scan(prefix + "zzxa", "azza");
                if (none[1] !== -1 || none[2]) throw "false match";
            }
        }
        print(scan("ABCDEFGHIJKLMNOPQRéÎ", "éî").join("/"));
        print(scan("ABCDEFGH🙂ABCDEFZ", "z").join("/"));
        print(scan("a".repeat(16) + "B", "").join("/"));
    "#;
    let ibc = compile_js(source);
    let expected =
        "abcdefghijklmnopqréî/18/true\nabcdefgh🙂abcdefz/16/true\naaaaaaaaaaaaaaaab/0/true";
    assert_selected_fuel_parity(&ibc, &[b"scan"], &[(&[], expected)]);
}

// @ref LLP 0004#literal-initialization-and-string-addition — only
// the non-string primitive goes through numeric formatting.
#[test]
fn mixed_string_operands_retain_unpaired_units() {
    let bytes = compile_js(
        r#"
        function units(s, n) {
            let result = "";
            for (let i=0; i<s.length; ++i) result += s[i];
            const a = result + " " + n, b = n + result;
            print(a.charCodeAt(1), b.charCodeAt(5), a.length, b.length);
        }
        const hi = String.fromCharCode(0xd803), lo = String.fromCharCode(0xdf02);
        units("a" + hi + "b" + lo, 31);
        "#,
    );
    assert_selected_fuel_parity(&bytes, &[b"units"], &[(&[], "55299 57090 7 6")]);
}
