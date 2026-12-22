#![cfg(not(feature = "jit"))]

use super::super::{tests::count, *};
use crate::{
    CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
};

// Each store feeds the following read. Reusing a descriptor must still reload the element.
const PAIR: &str = "a[j] = a[i] * 2; a[i] = a[j] * 3;";

fn compile(body: &str) -> (HirFunction, LirFunction, CompiledCode) {
    let source = format!("function scale(a,i,j,n,hook) {{ {body} }}");
    let bc = ibex_compile::compile_source(
        &source,
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    let cfg = CompileConfig {
        target: TargetArch::Aarch64,
        build: BuildConfig {
            skip_profitability: true,
            ..Default::default()
        },
        verify_always: true,
        ..Default::default()
    };
    compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap()
}

fn probes(code: &CompiledCode) -> Vec<usize> {
    code.bytes[..code.hot_len]
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, bytes)| {
            let word = u32::from_le_bytes(*bytes);
            // Both local probes are out of line, after the hot body.
            (word >> 26 == 0b100101).then_some(4 * (i + (word & 0x03ff_ffff) as usize))
        })
        .collect()
}

#[test]
fn aliased_scale_reloads_after_each_store_and_recovers_at_the_failing_write() {
    let (mut hir, lir, code) = compile(&PAIR.repeat(5));
    let calls = probes(&code);
    assert_eq!(calls.len(), 20);
    assert_ne!(calls[0], calls[1]);
    assert!(
        calls
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| pair == &calls[..2])
    );

    let (hot, cold) = code.bytes.split_at(code.hot_len);
    assert_eq!(count(hot, |a| a.cmp_w_imm(0, 1)), 10);
    assert_eq!(
        count(cold, |a| {
            a.ldr_x(X_TMP, X_TMP, JitHelperId::CompactPutByVal as u32 * 8);
            a.blr(X_TMP);
            a.ldr_x(X_CAGE, X_VM, VM_OFF_CAGE_BASE as u32);
            a.ldp_x_post(X_FP_REG, X_LR, X_SP, 16);
            a.ret();
        }),
        1
    );
    assert_eq!(count(cold, |a| a.stp_x_pre(X_FP_REG, X_LR, X_SP, -16)), 1);
    let mut stores = Vec::new();
    for inst in hir.insts.iter().filter(|i| !i.dead) {
        if let HirOp::PutByVal { deopt, .. } = inst.op {
            assert_eq!(hir.deopts[deopt as usize].bc_pc, inst.bc_pc);
            stores.push((inst.bc_pc, deopt as usize));
        }
    }
    assert_eq!(stores.len(), 10);
    // The preceding write has already committed and must never be replayed.
    assert_ne!(stores[9].0, stores[8].0);
    hir.deopts[stores[9].1].bc_pc = stores[8].0;
    let guarded = emit_aarch64(&hir, &lir, false).unwrap();
    assert_eq!(probes(&guarded).len(), 19);
}

#[test]
fn guest_call_clears_both_cached_views_before_a_possible_transfer() {
    let half = PAIR.repeat(2);
    let (_, lir, code) = compile(&format!("do {{ {half} hook(a); {half} }} while (--n > 0);"));
    assert_eq!(probes(&code).len(), 16);
    // The outgoing arguments move SP. Both the read and the write owner must
    // be cleared relative to FP even when the receiver itself stays alive.
    let saved = exit::SavedPairs::new(&lir.val_loc, lir.used_fp_mask);
    let mut buf = CodeBuf::new();
    let mut a = Arm64Asm::new(&mut buf);
    a.sub_x_imm(X_TMP, X_FP_REG, saved.below_fp() + 2 * SIZE);
    a.str_x(X_ZR, X_TMP, 0);
    a.str_x(X_ZR, X_TMP, SIZE);
    a.ldr_x(X_TMP, X_VM, VM_OFF_JIT_HELPERS as u32);
    a.ldr_x(X_TMP, X_TMP, JitHelperId::CompactCallNoleaf as u32 * 8);
    a.blr(X_TMP);
    assert!(
        code.bytes
            .windows(buf.hot.len())
            .step_by(4)
            .any(|w| w == buf.hot)
    );
}

#[test]
fn loop_selects_both_probes_even_with_just_two_store_sites() {
    let (_, _, code) = compile(&format!("do {{ {PAIR} }} while (--n > 0);"));
    assert_eq!(probes(&code).len(), 4);
    assert_eq!(count(&code.bytes, |a| a.fcvt_s_d(D_SCR0, D_SCR0)), 0);
}

// @ref LLP 0037.000#37 — a short transform can amortize both probes
// without a loop. The same counts split by a helper cannot.
#[test]
fn two_interleaved_outputs_share_float32_probes() {
    let x = "a[0] = i[0]*j[0] - i[1]*j[1];";
    let y = "a[1] = i[2]*j[2] - i[3]*j[3];";
    let (_, _, code) = compile(&format!("{x} {y}"));
    let sites = probes(&code);
    assert_eq!(sites.len(), 10);
    assert_eq!(&sites[..5], &sites[5..]);
    assert_ne!(sites[0], sites[4]);
    assert_eq!(
        count(&code.bytes, |a| {
            a.ldr_s_scaled(D_SCR0, BASE, X_SCR3);
            a.fcvt_d_s(D_SCR0, D_SCR0);
        }),
        1
    );
    assert_eq!(
        count(&code.bytes, |a| {
            a.fcvt_s_d(D_SCR0, D_SCR0);
            a.str_s_scaled(D_SCR0, BASE, X_SCR3);
        }),
        1
    );
    for body in [
        format!("{x} hook(); {y}"),
        format!("{x} a[1] = (i[2]*j[2] - i[3]*j[3]) % n;"),
        format!("{x} a[1] = i[2]*j[2] - i[3];"),
        format!("{x} hook[1] = i[2]*j[2] - i[3]*j[3];"),
        "a[0]=i[0]*j[0]-i[1]*j[1]-i[2]*j[2]-i[3]*j[3]; a[1]=n;".into(),
    ] {
        assert!(probes(&compile(&body).2).is_empty(), "{body}");
    }
}

#[test]
fn small_leaf_needs_a_run_on_one_receiver() {
    let body = "a[i] = a[j] * 2;";
    let (_, _, leaf) = compile(&body.repeat(3));
    assert_eq!(probes(&leaf).len(), 6);
    let (_, _, short) = compile(&body.repeat(2));
    assert!(probes(&short).is_empty());
    let (_, _, calls) = compile(&format!(
        "do {{ {} }} while (--n > 0);",
        format!("{body} hook(a);").repeat(3)
    ));
    assert!(probes(&calls).is_empty());
    let (_, _, split) = compile("a[i]=a[j]*2; hook[i]=a[j]*3; a[i]=a[j]*4;");
    assert!(probes(&split).is_empty());
}

// @ref LLP 0037.000#38 — count independent work on both sides of
// a call. The checked code is shared, while its cached owners expire.
#[test]
fn charge_each_call_once_and_each_complete_run_once() {
    let run = "a[0]=i[0]*n; a[1]=i[1]*n; a[2]=i[2]*n;";
    let call = "hook(a);";
    let emit = |body: &str| probes(&compile(body).2);
    let sites = emit(&format!("{run}{call}{run}"));
    assert_eq!(sites.len(), 12);
    assert_eq!(sites[..6], sites[6..]);
    assert_eq!(emit(&format!("{run}{call}{run}{call}{run}")).len(), 18);
    for body in [
        format!("{run}{call}{call}{run}"),
        format!("{run}{run}{call}"),
        format!("{run}{call} a[0]=i[0]*n; const t=typeof n; a[1]=i[1]*n; a[2]=i[2]*n; return t;"),
        format!("{run}{call} a[0]=i[0]*n; const t=!n; a[1]=i[1]*n; a[2]=i[2]*n; return t;"),
        format!("{run}{call} j[0]=i[0]*n; a[0]=n; a[1]=i[1]*n; a[2]=i[2]*n;"),
    ] {
        assert!(emit(&body).is_empty(), "{body}");
    }
}
