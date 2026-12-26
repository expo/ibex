//! @ref LLP 0037.000#102 — the unselected wrapper remains a guest continuation.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn forwarding_across_a_string_switch_retains_the_effectful_call() {
    let ibc = compile_ts(
        r#"
        function consume(s, k, n, inc) {
            s.writes++;
            for(let i=0;i<n;i++) s.obj={v:s.obj.v+inc};
            if(n<0) throw k;
            return s.obj.v;
        }
        function other(s, k, n, inc) { s.writes += 10; return -inc; }
        function factory(fn) {
            return function forward(s,k,n,inc,extra) {
                switch(k) {
                    case "a": case "two": break;
                    case "x": case "y": case "zz": case "four": case "tiny":
                    case "up": case "z": case "zzz": case "twelve": case "long": return extra;
                    default: if(k.indexOf("-")!==-1) return -1;
                }
                return fn(s,k,n,inc);
            };
        }
        function invoke(f,s,k,n) {
            const before=s.writes;
            try { return f(s,k,n,2,40)+before; }
            catch(err) { return "caught "+err; }
        }
        const s={writes:0,obj:{v:0}};
        const good=factory(consume), swapped=factory(other);
        for(const k of ["new","new","a","two","x","x\0","four","toolong1","a-b","cat","a"]) {
          console.log(invoke(good,s,k,k==="cat"?-1:5));
        }
        console.log(invoke(swapped,s,"new",1),s.writes,s.obj.v);
        const orig = String.prototype.indexOf;
        String.prototype.indexOf = function() { s.writes+=100; return 0; };
        console.log(invoke(good,s,"new",1),s.writes,s.obj.v);
        Object.defineProperty(String.prototype,"indexOf",{configurable:true,get() {
            s.writes+=1000; throw "hook";
        }});
        console.log(invoke(good,s,"new",1),invoke(good,s,"two",2),s.writes,s.obj.v);
        Object.defineProperty(String.prototype,"indexOf",{value:orig});
"#,
    );
    let (expected, fuel) = interpret_with_lockdown(&ibc, false);
    assert_eq!(
        expected,
        "10\n21\n32\n43\n44\n54\n45\n65\n5\ncaught cat\n77\n6 18 70\n17 118 70\ncaught hook 1192 1119 74"
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&i| {
                view.string_to_rust(view.function_meta(i).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let wrapper = id("forward");
    let mut mask = vec![true; view.header.num_functions as usize];
    mask[wrapper as usize] = false;
    // Train the common edge only. The other closure has the same wrapper
    // ID and a different child, so checking just the incoming call is unsafe.
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for (caller, callee) in [(id("invoke"), wrapper), (wrapper, id("consume"))] {
        let f = analyze_function(&view, caller).unwrap();
        let call = f
            .insts
            .iter()
            .find(|i| matches!(i.op, DecodedOp::Call { .. }))
            .unwrap();
        profile
            .mono_calls
            .insert((caller, (call.pc + call.len - 1) as u32), (callee, 4096));
    }
    let opts = EmitOptions {
        compile_mask: Some(mask),
        ..Default::default()
    };
    let site = "_cst = ibex_dispatch_call_aot(vm, _nxt, next,";
    let baseline = emit_c_module_with_options(&ibc, &opts).unwrap();
    assert!(!baseline.contains(site));
    let opts = EmitOptions {
        pgo_feedback: Some(Arc::new(profile)),
        ..opts
    };
    let code = emit_c_module_with_options(&ibc, &opts).unwrap();
    assert_eq!(code.matches(site).count(), 1);
    // Compare observable output and prove a throwing child really entered
    // the optimized route. Correct fallback alone would pass a black-box test.
    let trace = code
        .replace(site, &format!("fputs(\"forwarded\\n\", stderr); {site}"))
        .replace(
            "forwarded = 1;",
            "if (_cst == DISPATCH_THROW) fputs(\"threw\\n\", stderr); forwarded = 1;",
        );
    run_linked(&ibc, &trace, &expected, fuel, |err| {
        assert!(
            err.lines().filter(|&line| line == "forwarded").count() >= 2,
            "{err}"
        );
        assert_eq!(
            err.lines().filter(|&line| line == "threw").count(),
            1,
            "{err}"
        );
    });
}

#[test]
fn ownership_proof_expires_before_the_callback() {
    let ibc = compile_ts(
        r#"
        function visit(source, own, receive) {
          for (const k in source) {
            if (own.call(source, k)) {
              const value = source[k];
              receive(source, k, value);
            }
          }
        }
        const own = Object.prototype.hasOwnProperty;
        const data = { a: 1, b: 2, c: 3 };
        let output = "";
        function observe(obj, key, v) { output += key+v; }
        function mutate(obj, key, v) {
          observe(obj,key,v);
          if (key === "a") { delete obj.b; obj.c=9; obj.d=4; }
        }
        visit(data,own,observe);
        visit(data,own,observe);
        visit(data,own,mutate);
        visit(data,own,observe);
        let calls=0;
        const hook = { call(s,k) { calls++; return k!=="c"; } };
        visit(data,hook,observe);
        const custom = Object.create({ proto: 99 });
        custom.a=7;
        visit(custom,own,observe);
        try {
          visit({ a: 1, get bad() { calls++; throw "getter"; } },own,observe);
        } catch (e) { output += e; }
        try {
          visit(data,own,()=>{ calls++; throw "callback"; });
        } catch (e) { output += e; }
        console.log(output,calls);
"#,
    );
    let (expected, fuel) = interpret_with_lockdown(&ibc, false);
    assert_eq!(expected, "a1b2c3a1b2c3a1c9a1c9d4a1d4a7a1gettercallback 5");
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let target = (0..view.header.num_functions)
        .find(|&i| {
            view.string_to_rust(view.function_meta(i).unwrap().name_str)
                .as_deref()
                == Some("visit")
        })
        .unwrap();
    let entry = view.header.entry_func;
    let f = analyze_function(&view, entry).unwrap();
    let call = f
        .insts
        .iter()
        .find(|inst| matches!(inst.op, DecodedOp::Call3 { .. }))
        .unwrap();
    let mut profile = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    profile
        .mono_calls
        .insert((entry, (call.pc + call.len - 1) as u32), (target, 4096));
    let opts = EmitOptions {
        pgo_feedback: Some(Arc::new(profile)),
        ordinary: true,
        ..Default::default()
    };
    let code = emit_c_module_with_options(&ibc, &opts).unwrap();
    let site = "&field)) {";
    assert_eq!(code.matches(site).count(), 1);
    let trace = code.replace(site, &format!("{site} fputs(\"field\\n\",stderr);"));
    run_linked(&ibc, &trace, &expected, fuel, |err| {
        assert!(
            err.lines().filter(|&line| line == "field").count() >= 3,
            "{err}"
        );
    });
}

fn run_linked(ibc: &[u8], trace: &str, expected: &str, fuel: u64, check_hits: impl Fn(&str)) {
    let dir = TempDir::new("tail_dispatch");
    let bin = dir.path().join("tail").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for (step, stress) in [(0, "0"), (0, "1"), (1, "0"), (13, "0"), (31, "1")] {
        let mut cmd = Command::new(&bin);
        if step != 0 {
            cmd.arg("--step-fuel").arg(step.to_string());
        }
        let res = cmd
            .env("IBEX_GC_STRESS", stress)
            .args(["--no-lockdown", "--print-fuel"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(
            res.status.success() && !err.contains("runtime error"),
            "{err}"
        );
        assert_eq!(
            String::from_utf8_lossy(&res.stdout).trim(),
            expected,
            "{err}"
        );
        assert_eq!(parse_fuel(&err), (fuel, fuel.checked_div(step)), "{err}");
        if step == 0 && stress == "0" {
            check_hits(&err);
        }
    }
    for grant in [fuel, fuel + 1] {
        let res = Command::new(&bin)
            .args(["--no-lockdown", "--fuel", &grant.to_string()])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&res.stderr);
        assert_eq!(res.status.success(), grant > fuel, "{err}");
        if grant == fuel {
            assert!(err.contains("budget exceeded"), "{err}");
        } else {
            assert_eq!(String::from_utf8_lossy(&res.stdout).trim(), expected);
        }
    }
}

// @ref LLP 0037.000#106 — eager cell capture beside an ordinary string.
#[test]
fn captured_cell_follows_writes_and_relocation() {
    let ibc = compile_ts(
        r#"
        function make(tag: string) {
            let current = {value: 1};
            function update(i: number) { current = {value: i + 1}; }
            function read(n: number, cb: any) {
                let x = 0;
                for (let i = 0; i < n; i++) { cb(i); x += current.value; }
                return tag + x;
            }
            return [read, update];
        }
        const a = make("a"), b = make("b");
        console.log(a[0](12,a[1]), b[0](6,a[1]), a[0](4,b[1]));
        "#,
    );
    let (expected, fuel) = interpret_with_lockdown(&ibc, false);
    assert_eq!(expected, "a78 b6 a24");
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = (0..view.header.num_functions)
        .find(|&i| {
            view.string_to_rust(view.function_meta(i).unwrap().name_str)
                .as_deref()
                == Some("read")
        })
        .unwrap();
    let ordinary = EmitOptions { ordinary: true, ..Default::default() };
    let code = emit_c_module_with_options(&ibc, &ordinary).unwrap();
    let (_, body) = code.split_once(&format!("ibex_aot_fn_{id}_body(")).unwrap();
    let (body, _) = body.split_once("\n}").unwrap();
    let cell = "PTAG_CELL | (uint64_t)(_sv & ~STAG_MASK)";
    assert!(body.contains(cell));
    let trace = code.replace(
        body,
        &body.replace(cell, &format!("(fprintf(stderr, \"cell hit\\n\"), {cell})")),
    );
    run_linked(&ibc, &trace, &expected, fuel, |err| {
        assert_eq!(err.lines().filter(|&line| line == "cell hit").count(), 3);
    });
}

// @ref LLP 0037.000#106 — the classifier chooses a decoder, never a replacement value.
#[test]
fn identity_decoder_preserves_all_payload_bits() {
    let ibc = compile_ts(
        r#"
        function make(key) { return function classify(o) { return o.kind === key; }; }
        const a = Symbol("same"), b = Symbol("same");
        const match = make(a), str = make("x"), yes = make(true);
        const obj = {kind: a};
        console.log(match(obj), match({kind:b}));
        obj.kind = b;
        console.log(match(obj), str({kind:"x"}), yes({kind:false}), yes({kind:true}));
        "#,
    );
    let (expected, fuel) = interpret_with_lockdown(&ibc, false);
    assert_eq!(expected, "true false\nfalse true false true");
    let ordinary = EmitOptions { ordinary: true, ..Default::default() };
    let mut code = emit_c_module_with_options(&ibc, &ordinary).unwrap();
    assert!(code.contains(" = aot_unpack_identity(cage, _sv);"));
    // Host capabilities can't be synthesized by a JS fixture. Cover both
    // discriminator states at each payload bit and with all bits set.
    code.push_str(
        r#"
__attribute__((constructor)) static void check_identity_payloads(void) {
    for (uint32_t bit = 0; bit <= 29; ++bit) {
        uint32_t id = bit == 29 ? 0x0fffffffu : bit == 28 ? 0u : (1u << bit);
        uint32_t sv = (id << 4) | STAG_SYM_OR_CAP;
        if (aot_unpack_identity(NULL, sv) != (ETAG_SYMBOL | id) ||
            aot_unpack_identity(NULL, sv | 8u) != (ETAG_HOST_CAP | id)) __builtin_trap();
    }
    if (aot_unpack_identity(NULL, SV_TRUE) != ETAG_TRUE ||
        aot_unpack_identity(NULL, SV_FALSE) != ETAG_FALSE) __builtin_trap();
    fprintf(stderr, "identity checked\n");
}
"#,
    );
    run_linked(&ibc, &code, &expected, fuel, |err| {
        assert!(err.contains("identity checked"));
    });
}
