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
