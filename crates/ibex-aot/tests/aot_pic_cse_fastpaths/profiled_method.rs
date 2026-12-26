//! @ref LLP 0037.000#91 — require both kinds of hit before method replacement.
use super::*;

pub(super) fn check(src: &str) {
    let ibc = compile_js(src);
    let owner = find_fn_id(&ibc, "invokeSmall");
    let feedback = PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ic_kinds: BTreeMap::from([((owner, 0), IcFeedbackKind::MonoProtoInline)]),
        ..Default::default()
    };
    let emit = EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ordinary: true,
        ..Default::default()
    };
    let code = emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(extract_fn_body(&code, owner).contains("!aot_profiled_method("));
    let dir = TempDir::new("profiled_method");
    let bin = dir.path().join("call").with_extension(EXE_EXTENSION);
    let trace = code.replace(
        "*out = PTAG_OBJECT | sv;",
        r#"fputs((uint8_t)e->kind_epoch == PIC_PROTO_INLINE ? "method inline\n" : "method overflow\n", stderr);
                *out = PTAG_OBJECT | sv;"#,
    );
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success()
            && events.contains("method inline")
            && events.contains("method overflow"),
        "{events}"
    );
    for stress in [false, true] {
        assert_eq!(
            run_aot_bin(&bin, stress, None),
            run_interpreted(&ibc, stress)
        );
    }
    assert_eq!(
        run_aot_bin(&bin, false, Some(31)),
        run_step_fuel_interp(&ibc, 31)
    );
}

// @ref LLP 0037.000#233 — start at the read after the previous effect.
// Make a first-way miss, an in-place type change and a throwing getter
// take distinct paths through the same compiled body.
#[test]
fn restart_at_guarded_read() {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    use ibex_aot::pgo_feedback::ValueFeedback as V;
    const MODE: &str = "straight";
    if std::env::var("IBEX_AOT_IBEX4_GUARDS").as_deref() != Ok(MODE) {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "profiled_method::restart_at_guarded_read"])
            .env("IBEX_AOT_IBEX4_GUARDS", MODE)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        return;
    }
    let ibc = compile_js(
        r#"
function body() {
    let before=0, after=0, gets=0, note="hit", fallback="caught";
    function read(row) {
        ++before;
        try {
            row=row.item;
            ++after;
            return note + ":" + String(row);
        } catch (e) { return fallback + e; }
    }
    let paired=0;
    function pair(row){++paired; return row.p.x + row.q;}
    function number(row) { return 1/row.rate; }
    function loop(row) {
        let text="";
        for(let i=0;i<5;i++){
            const x=row.item;
            text+=x;
            if (i===1) Object.defineProperty(row, "item", {get(){
                if (++gets === 3) throw "stop";
                return "!";
            }});
        }
        return text;
    }
    try { loop({item:"a"}); } catch (e) { print(e,gets); }
    if (gets!==3) throw "replayed";
    function Thing(x) {
        this.a=1; this.b=2; this.c=3; this.d=4;
        this.e=5; this.f=6; this.g=7; this.h=8;
        this.item=x;
    }
    for (let i=0;i<35;i++){
        const value = i === 30 ? -0 : "tag";
        if (read(new Thing(value)) !== "hit:"+String(value)) throw "slot";
    }
    const a={item:"s"}, b={p:{x:5},q:3};
    for(let i=0;i<30;i++) {
        if(read(a)!=="hit:s" || pair(b)!==8) throw "warm";
    }
    for(const v of [null, true, 4, 1.25, undefined, "again", {a:1}]) {
        a.item=v;
        print(read(a));
    }
    Object.defineProperty(a,"item",{get(){++gets;throw 41;}});
    print(read(a));
    print(read(Object.create({item:"proto"})));
    print(read({}));
    b.p={x:19.5};
    print(pair(b));
    const rate={rate:1.5};
    for (const n of [2,-0,0,1.25,NaN,"4"]) {
        rate.rate=n;
        print(number(rate));
    }
    print(before,after,gets,paired);
}
body();
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let mut fb = PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for name in ["read", "pair", "number", "loop"] {
        let f = find_fn_id(&ibc, name);
        let ana = analyze_function(&view, f).unwrap();
        for op in &ana.insts {
            if let DecodedOp::GetById { ic, atom, .. } = op.op {
                let result = match view.string_entry(atom.into()).unwrap().raw {
                    b"item" => V::STRING,
                    b"p" => V::PLAIN,
                    b"rate" => V::SMI | V::NUMBER,
                    _ => V::SMI,
                };
                fb.ic_kinds.insert((f, ic), IcFeedbackKind::MonoOwnInline);
                fb.values.insert(
                    (f, op.pc as u32),
                    V {
                        first: V::PLAIN,
                        result,
                        hits: 2048,
                        ..Default::default()
                    },
                );
            }
        }
    }
    let emit = EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ordinary: true,
        ..Default::default()
    };
    let code = emit_c_module_with_options(&ibc, &emit).unwrap();
    assert!(code.matches("/* guarded own read */").count() >= 4);
    let loop_id = find_fn_id(&ibc, "loop");
    assert!(!extract_fn_body(&code, loop_id).contains("/* guarded own read */"));
    let trace = code.replace(
        "goto ib4_get_done_",
        "fputs(\"guard hit\\n\",stderr); goto ib4_get_done_",
    );
    let dir = TempDir::new("guarded_read");
    let bin = dir.path().join(MODE).with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let log = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && log.matches("guard hit").count() > 90,
        "{log}"
    );
    for stress in [false, true] {
        assert_eq!(
            run_aot_bin(&bin, stress, None),
            run_interpreted(&ibc, stress)
        );
    }
    for step in [1, 3, 31] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(step)),
            run_step_fuel_interp(&ibc, step)
        );
    }
}
