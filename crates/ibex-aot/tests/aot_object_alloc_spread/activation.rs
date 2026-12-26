//! @ref LLP 0037.000#93 — arbitrary calls can rebind a cached method in place.
use super::*;
use ibex_aot::analyze::{DecodedOp::*, analyze_function};

const SOURCE: &str = r#"
let sentinel=-1;
class Reader {
    constructor() {
        this.a=1; this.b=2; this.c=3; this.d=4; this.e=5; this.f=6;
        this.pos=0; this.saved=sentinel;
        this.view=new DataView(new ArrayBuffer(160)); this.stack=new Stack();
    }
    read(){const b=this.view.getUint8(this.pos); this.pos++; return b}
    peek(){if(this.saved===sentinel)this.saved=this.read(); return this.saved}
    reset(){this.saved=sentinel}
}
class Stack {
    constructor(){this.items=[{n:2}]; this.at=0}
    get length(){return this.at+1}
    top(){return this.items[this.at]}
}
function scan(r,hook) {
    let total=0;
    outer: for(let i=0;i<100;i++){
        total+=r.peek();
        hook(i,r);
        r.reset();
        const s=r.stack;
        while(s.length>0) {
            const row=s.top();
            total+=row.n;
            if (row.n) continue outer;
            throw 11;
        }
        break;
    }
    return total;
}
let calls=0;
const read=Reader.prototype.read, reset=Reader.prototype.reset;
const top=Stack.prototype.top, byte=DataView.prototype.getUint8;
function change(i,r) {
    // More than one nursery on a 4 MiB heap. Keep the receiver's shape.
    if(i===8)for(let j=0;j<192;j++)r.a=new Array(1024).fill(j);
    if(i===17)Reader.prototype.read=function(){calls++;return 37};
    if(i===22)Reader.prototype.read=read;
    if(i===25)Reader.prototype.reset=function(){calls++;this.saved=78};
    if(i===30)Reader.prototype.reset=reset;
    if(i===34)DataView.prototype.getUint8=function(){calls++;return 71};
    if(i===40)DataView.prototype.getUint8=byte;
    if(i===42)Stack.prototype.top=function(){calls++;return {n:9}};
    if(i===45)Stack.prototype.top=top;
    if(i===48)sentinel=-21;
    if(i===53)r.view=new DataView(new ArrayBuffer(128));
    if(i===56)r.view.setUint8(r.pos,88);
    if(i===64)Object.defineProperty(r.stack,"length",{get(){calls++;return 1},configurable:true});
    if(i===74)Object.defineProperty(r.stack,"length",{get(){throw 72},configurable:true});
}
for(let n=0;n<6;n++){
    const r=new Reader();
    try{print(scan(r,n===5?change:()=>{}))}catch(e){print(e)}
    print(r.pos,r.saved,calls);
}
"#;

#[test]
fn recheck_layout_after_effects() {
    let ibc = compile_js(SOURCE);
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
    let f = analyze_function(&view, id("scan")).unwrap();
    let mut fb = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    let mut edges = f.insts.iter().filter(|i| matches!(i.op, CallProp0 { .. }));
    for callee in ["peek", "reset", "top"] {
        let i = edges.next().unwrap();
        fb.mono_calls
            .insert((f.fn_id, (i.pc + i.len - 1) as u32), (id(callee), 1000));
    }
    for ic in [0, 2] {
        fb.ic_kinds
            .insert((id("peek"), ic), ibex_aot::IcFeedbackKind::MonoOwnOverflow);
    }
    let opts = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(fb)),
        ordinary: true,
        ..Default::default()
    };
    let mut code = ibex_aot::emit_c_module_with_options(&ibc, &opts).unwrap();
    // Count visits within the activation where the hook mutates the receiver.
    let start = code.find("ActAdvance act_").unwrap();
    code.insert_str(start, r#"fputs("scan\n",stderr); "#);
    for op in ["advance", "reset", "index"] {
        let site = format!("act_{op}(vm,fp,");
        let Some(begin) = code.find(&site) else {
            panic!("{site}: {:?}", f.insts)
        };
        let offset = begin + code[begin..].find("goto after_act_").unwrap();
        code.insert_str(offset, &format!("fprintf(stderr,\"{op}\\n\"); "));
        if op == "advance" {
            let guard = code[..begin].rfind("if (budget>").unwrap();
            code.insert_str(guard, r#"fprintf(stderr, "turn %llu\n", (unsigned long long)ibex_aot_layout_epoch(vm)); "#);
        }
    }
    let bind = code.find("if (!act_bind_advance(").unwrap();
    code.insert_str(bind, r#"fputs("bind\n",stderr); "#);
    let tmp = TempDir::new("activation");
    let bin = tmp.path().join("trial");
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{code}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    check_hits(&compare(&bin, &ibc, None));
    for grant in [5, 19, 61, 128, 511] {
        compare(&bin, &ibc, Some(grant));
    }
    // Stress forces the generic fallback. The normal run above exercises
    // collections between actual hits, with the same activation still live.
    for stress in [false, true] {
        assert_eq!(
            run_aot_bin(&bin, stress, None, false),
            run_interpreted(&ibc, stress, false)
        );
    }
}

fn metric(log: &str, key: &str) -> u64 {
    log.split_whitespace()
        .find_map(|word| word.strip_prefix(key)?.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {log}"))
}

fn compare(bin: &Path, ibc: &[u8], step: Option<u64>) -> String {
    let mut cmd = Command::new(bin);
    cmd.args([
        "--no-lockdown",
        "--max-heap-mb",
        "4",
        "--stats",
        "--print-fuel",
    ]);
    if let Some(grant) = step {
        cmd.arg("--step-fuel").arg(grant.to_string());
    }
    let out = cmd.output().unwrap();
    let log = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{log}");
    let grant = step.unwrap_or(u64::MAX);
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        max_heap_bytes: 4 * 1024 * 1024,
        fuel_budget: grant,
        ..Default::default()
    })
    .unwrap();
    let printed = Arc::new(Mutex::new(Vec::new()));
    let sink = printed.clone();
    vm.print_sink = Some(Box::new(move |s| sink.lock().unwrap().push(s.to_owned())));
    vm.load_module(ibc.to_vec()).unwrap();
    let mut result = vm.run_loaded_module_stepped().unwrap();
    let mut pauses = 0;
    while matches!(result, RunOutcome::OutOfFuel) {
        pauses += 1;
        result = vm.resume_with_fuel(grant).unwrap();
    }
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        printed.lock().unwrap().join("\n"),
        "{step:?}"
    );
    assert_eq!(metric(&log, "fuel_spent="), vm.fuel_spent(), "{step:?}");
    if step.is_some() {
        assert!(pauses > 0);
        assert_eq!(metric(&log, "pauses="), pauses, "{step:?}");
    }
    log
}

fn check_hits(log: &str) {
    // modules_rt/verified.rs assigns these leaf roles only on Apple arm64.
    // Elsewhere the linked binary must take the generic path.
    if !cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
        assert!(
            !log.lines()
                .any(|line| matches!(line, "advance" | "reset" | "index"))
        );
        return;
    }
    for op in ["advance", "reset", "index"] {
        assert!(
            log.lines().filter(|line| *line == op).count() > 350,
            "{op}: {log}"
        );
    }
    let scans: Vec<_> = log.split("scan\n").skip(1).collect();
    assert_eq!(scans.len(), 6);
    let changed = scans[5];
    let turns: Vec<_> = changed.split("turn ").skip(1).collect();
    assert_eq!(turns.len(), 75, "{changed}");
    let hit = |i: usize, op: &str| turns[i].lines().any(|line| line == op);
    // The allocation burst separates two generations within the same scan.
    assert!(metric(log, "minor_gcs=") > 0);
    assert_ne!(turns[8].lines().next(), turns[9].lines().next());
    assert!(hit(8, "advance") && hit(9, "bind"), "{changed}");

    // Replacing just the DataView also invalidates the binding.
    assert!(hit(54, "bind"), "{changed}");

    // Before and after the changed methods, including the new sentinel and view.
    for range in [
        0..8,
        10..17,
        23..25,
        31..34,
        41..42,
        45..48,
        49..53,
        54..56,
        57..64,
    ] {
        assert!(
            range
                .clone()
                .any(|i| ["advance", "reset", "index"].iter().all(|op| hit(i, op))),
            "{range:?}: {changed}"
        );
    }
    // The hook runs after peek and before reset and top. A changed read
    // first affects the next iteration. The replacement getter finally throws.
    for (op, range) in [
        ("advance", 18..23),
        ("reset", 25..30),
        ("advance", 35..41),
        ("index", 42..45),
        ("index", 64..75),
    ] {
        assert!(
            range.clone().all(|i| !hit(i, op)),
            "{op}, {range:?}: {changed}"
        );
    }
}
