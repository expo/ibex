use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn apply_methods_keep_the_forwarded_frame_with_finite_grants() {
    let ibc = compile_js(
        r#"
        function leaf(x) { return x + 1; }
        function viaReflect(f, receiver, args) { return Reflect.apply(f, receiver, args); }
        function viaApply(f, receiver, args) { return f.apply(receiver, args); }
        const a = new Proxy(leaf, { apply: viaReflect });
        const b = new Proxy(leaf, { apply: viaApply });
        let sum = 0;
        for (let i = 0; i < 12; ++i) sum += [i].map(a)[0] + [i].map(b)[0];
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"viaReflect", b"viaApply"], &[(&[], "156")]);
}

#[test]
fn spread_method_call_preserves_forwarded_callback_fuel() {
    let ibc = compile_js(
        r#"
        function method(callback, x) { return callback(x) }
        function wrap(receiver, args) { return receiver.call(x => x + 1, ...args) }
        let sum = 0;
        for (let i = 0; i < 7; i++) sum += wrap({call: method}, [i]);
        try { wrap({call() { throw 3 }}, []); } catch (e) { sum += e; }
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"wrap"], &[(&[], "31")]);
}

#[test]
fn bound_method_preserves_receiver_arguments_and_entry_fuel() {
    let ibc = compile_js(
        r#"
        function add(first, second) {
            if (second < 0) throw this.base;
            return this.base + first + second;
        }
        function invoke(box, value) { return box.method(value); }
        const box = { method: add.bind({base: 5}, 3) };
        let sum = 0;
        for (let i = 0; i < 6; i++) sum += invoke(box, i);
        try { invoke(box, -1); } catch (e) { sum += e; }
        print(sum);
        "#,
    );
    assert_selected_fuel_parity(&ibc, &[b"invoke"], &[(&[], "68")]);
}

#[test]
fn named_native_calls_preserve_lookup_coercions_and_fuel() {
    let ibc = compile_js(include_str!("../fixtures/named_native.js"));
    let generated = ibex_aot::emit_c_module(&ibc).unwrap();
    for id in ["BID_STRING_CTOR", "BID_ARRAY_IS_ARRAY", "BID_MATH_MAX"] {
        assert!(generated.contains(&format!("if (_nbid == {id} &&")));
    }
    assert_selected_fuel_parity(
        &ibc,
        &[b"identityText", b"actualArray", b"maximum", b"longer"],
        &[
            (&[], "ab|-13|converted|false|false|true|true|true|TypeError|4|Infinity|-5|0|-Infinity|NaN|11|5|ab"),
            (&["--no-lockdown"], "ab|-13|converted|false|false|true|true|true|TypeError|4|Infinity|-5|0|-Infinity|NaN|11|5|ab|60|60|true|false|abab"),
        ],
    );
}
