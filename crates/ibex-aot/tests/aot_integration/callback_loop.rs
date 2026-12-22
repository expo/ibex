//! @ref LLP 0037.000#226 — exercise the live dispatch and its scalar continuation.
use super::*;

#[test]
fn invariant_callback_keeps_order_and_exact_suspensions() {
    if std::env::var("IBEX_AOT_IBEX4").as_deref() != Ok("restart") {
        let run = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "callback_loop::invariant_callback_keeps_order_and_exact_suspensions",
                "--nocapture",
            ])
            .env("IBEX_AOT_IBEX4", "restart")
            .output()
            .unwrap();
        assert!(
            run.status.success() && String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{run:?}"
        );
        return;
    }
    let ibc = compile_js(
        r#"
        function first(a,i) { return a[i]*1.25+0.375 }
        function second(a,i) { return a[i]+i }
        function third(a,i) { return a[i]-i }
        function fourth(a,i) { return a[i]*2 }
        function fifth(a,i) { return a[i]/2 }
        function fold(a,k) {
            const f=table[k];
            let sum=0;
            for (let i=0; i<a.length; ++i) sum+=f(a,i);
            return sum;
        }
        const table=[first,second,third,fourth,fifth];
        const a=new Float64Array(128);
        a.fill(1);
        print(fold(a,0),fold(a,1),fold(a,2),fold(a,3),fold(a,4));
        table[0]=third;
        print(fold(a,0));
        let hits=0, getters=0;
        function effect(a,i) {
            ++hits;
            table[0]=first;
            if (i===33) throw i;
            return a[i];
        }
        table[0]=effect;
        try { fold(a,0); } catch (e) { print(e,hits); }
        print(fold(a,0));
        const proxy=new Proxy(fourth, {apply(f,t,args){ ++hits; return f(args[0],args[1]); }});
        table[3]=proxy;
        print(fold(a,3),hits);
        const o={get length(){ ++getters; return 2 },0:4,1:8};
        print(fold(o,4),getters);
        print(fold(new Float32Array([4,8]),4));
        const short=new Float64Array([4,8]);
        print(fold(short,4),fold(new Float64Array(0),1));
        a[0]=NaN;
        print(Number.isNaN(fold(a,0)));
        const sparse=new Float64Array(8192);
        sparse.fill(1); sparse[40]=1e20; sparse[41]=-1e20;
        print(fold(sparse,0));
    "#,
    );
    let expected = run_interpreted(&ibc);
    assert_eq!(
        expected.0,
        "208 8256 -8000 256 64\n-8000\n33 34\n208\n256 162\n6 3\n6\n6 0\ntrue\n13243.75"
    );
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(code.matches("ordered callback fold").count(), 1);
    // Check that the optimized arm ran, including when an entry was rebound.
    let trace = code.replace(
        "budget -= 2u * _n;",
        "fprintf(stderr, \"fold %u\\n\",_n); budget -= 2u * _n;",
    );
    let dir = TempDir::new("fold");
    let bin = dir.path().join("trace").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    for grant in [None, Some("127")] {
        let mut cmd = Command::new(&bin);
        if let Some(grant) = grant {
            cmd.args(["--step-fuel", grant]);
        }
        let output = cmd
            .env("IBEX_GC_STRESS", "0")
            .arg("--print-fuel")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), expected.0);
        let (fuel, pauses) = parse_fuel_from_stderr(&log);
        assert_eq!(fuel, expected.1);
        if grant.is_some() {
            assert_eq!(pauses, Some(fuel / 127));
        }
        let lengths: Vec<u64> = log
            .lines()
            .filter_map(|l| l.strip_prefix("fold "))
            .map(|n| n.parse::<u64>().unwrap())
            .collect();
        let folded = lengths.iter().sum::<u64>();
        if grant.is_some() {
            // A suspended call may finish in the interpreter. The compiled
            // prefix must fit its slice and leave the header resumable.
            assert!(
                folded >= 128 && lengths.iter().all(|&n| (14..=63).contains(&n)),
                "{log}"
            );
        } else {
            // Even the unlimited VM polls at a slice boundary. The scalar
            // backedge handles the iteration that triggers that poll.
            assert!(lengths.starts_with(&[128; 8]), "{log}");
            assert!((8191..=8192).contains(&(folded - 8 * 128)), "{log}");
        }
    }
    assert_selected_fuel_parity(
        &ibc,
        &[b"fold", b"first", b"second", b"third", b"fourth", b"fifth"],
        &[(&[], &expected.0)],
    );
}
