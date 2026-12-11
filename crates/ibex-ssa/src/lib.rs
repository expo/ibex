//! `ibex-ssa` — Shared pure-Rust Speculative CFG-SSA Compiler Core (`LLP 0029`).
//!
//! Compiles verified `.ibc` bytecode + `FeedbackSnapshot` through one unified CFG-SSA pipeline:
//!   `build -> rules -> prove/opt -> [sink] -> lir -> check -> arch/{x86_64, aarch64}`
//!
//! Drives **two** thin output backends over the exact same IR, optimizer, and verifier:
//! - **Arm A (`driver_obj`):** Zero-Clang build-time ELF64 / Mach-O `.o` emitter (iOS-legal, 0 ms warmup).
//! - **Arm B (`driver_jit`, `#[cfg(feature = "jit")]`):** Opt-in runtime W^X JIT with live `Pic4`
//!   feedback (`0 B` linked in default/Exact3/iOS builds).

pub mod abi;
pub mod arch;
pub mod build;
pub(crate) mod build_calls;
pub(crate) mod build_cfg;
pub(crate) mod build_inline;
pub(crate) mod build_inline_cfg;
pub(crate) mod build_inline_extra;
pub(crate) mod build_inline_helpers;
pub mod check;
pub mod driver_obj;
pub mod hir;
pub mod lir;
#[cfg(feature = "jit")]
pub(crate) mod osr;
pub mod prove;
pub(crate) mod prove_loops;
pub mod rules;
pub(crate) mod rules_phi;
pub mod sink;
pub mod snapshot;

#[cfg(feature = "jit")]
pub mod driver_jit;

use arch::{CompiledCode, TargetArch};
use build::{BuildConfig, BuildError, build_hir};
use check::{VerifyError, check_hir, check_lir};
use hir::HirFunction;
use ibex_bc::format::ModuleView;
use lir::LirFunction;
use snapshot::FeedbackSnapshot;

#[derive(Clone, Debug)]
pub struct CompileConfig {
    pub target: TargetArch,
    pub build: BuildConfig,
    /// Enable speculative optimization passes (`rules` + `prove`/GVN/LICM).
    pub optimize: bool,
    /// Enable Phase 1B-2 allocation sinking (`sink.rs`).
    pub alloc_sinking: bool,
    /// Enable ARMv8.3 `FJCVTZS` single-cycle JS `ToInt32` on `aarch64` (Apple Silicon).
    pub aarch64_jscvt: bool,
    /// Always run `check_hir` + `check_lir` symbolic verification (always on in debug builds).
    pub verify_always: bool,
    /// Go-style `-d=clobberdead`: poison `jit_root_stack` slots on return to catch stale root reads.
    pub clobber_dead: bool,
}

impl Default for CompileConfig {
    fn default() -> Self {
        Self {
            target: TargetArch::HOST,
            build: BuildConfig::default(),
            optimize: true,
            alloc_sinking: true,
            aarch64_jscvt: true,
            verify_always: cfg!(debug_assertions),
            clobber_dead: cfg!(debug_assertions),
        }
    }
}

#[derive(Debug)]
pub enum CompileError {
    Build(BuildError),
    Verify(VerifyError),
    Codegen(String),
}

impl core::fmt::Display for CompileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Build(e) => write!(f, "build: {e:?}"),
            Self::Verify(e) => write!(f, "{e}"),
            Self::Codegen(s) => write!(f, "codegen: {s}"),
        }
    }
}

/// Compile one `.ibc` function through the complete SSA pipeline for the HOST runtime JIT
/// (only emits host-arch machine code so runtime JIT binaries never link dead cross-arch encoders!).
#[cfg(feature = "jit")]
pub fn compile_function_host_detailed(
    view: &ModuleView<'_>,
    fn_id: u32,
    snap: &FeedbackSnapshot,
    cfg: CompileConfig,
) -> Result<(HirFunction, LirFunction, CompiledCode), CompileError> {
    let (hir, lir) = build_and_opt_lir(view, fn_id, snap, &cfg)?;
    #[cfg(target_arch = "x86_64")]
    let code = arch::x86_64::emit_x86_64(&hir, &lir).map_err(CompileError::Codegen)?;
    #[cfg(target_arch = "aarch64")]
    let code = arch::aarch64::emit_aarch64(&hir, &lir, cfg.aarch64_jscvt)
        .map_err(CompileError::Codegen)?;
    Ok((hir, lir, code))
}

fn build_and_opt_lir(
    view: &ModuleView<'_>,
    fn_id: u32,
    snap: &FeedbackSnapshot,
    cfg: &CompileConfig,
) -> Result<(HirFunction, LirFunction), CompileError> {
    let mut hir = build_hir(view, fn_id, snap, &cfg.build).map_err(CompileError::Build)?;
    if cfg.verify_always {
        check_hir(&hir).map_err(CompileError::Verify)?;
    }
    let opt_on = cfg.optimize && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
    if opt_on {
        rules::run_rules(&mut hir);
        let inl1 = build_inline::run_post_ssa_leaf_inlining(&mut hir, view, snap);
        // Run 2-way polymorphic callback inlining BEFORE `run_post_ssa_cfg_inlining` so a default-param
        // `upval_closures` fallback (`defaultCompare`) never shadows `snap.param_closures_poly2`!
        let inl3 = build_inline_extra::run_post_ssa_poly2_callback_inlining(&mut hir, view, snap);
        let inl2 = build_inline_cfg::run_post_ssa_cfg_inlining(&mut hir, view, snap, &cfg.build.despec_pcs);
        if inl1 + inl2 + inl3 > 0 {
            rules::run_rules(&mut hir);
        }
    }
    // Evaluate HIR profitability AFTER post-SSA leaf & CFG inlining (so helpers like Delaunator's
    // `_addTriangle` whose 3 `_link` calls inline away to 0 calls pass cleanly!).
    let meta_code_len = view
        .function_meta(fn_id)
        .map_or(0, |m| m.code_len);
    if !cfg.build.skip_profitability
        && !build_cfg::is_hir_worth_compiling(&hir, meta_code_len, hir.num_bc_regs as usize)
    {
        return Err(CompileError::Build(BuildError::NotWorthCompiling));
    }
    let lir = optimize_and_lower_lir(&mut hir, view, snap, cfg)?;
    Ok((hir, lir))
}

/// Shared optimization (`prove`/GVN/LICM/`sink`), LIR register allocation, and verification tail
/// used by both entry compilation and selective loop-header OSR (`osr.rs`).
pub(crate) fn optimize_and_lower_lir(
    hir: &mut HirFunction,
    _view: &ModuleView<'_>,
    _snap: &FeedbackSnapshot,
    cfg: &CompileConfig,
) -> Result<LirFunction, CompileError> {
    let opt_on = cfg.optimize && std::env::var("IBEX_SSA_NO_OPT").as_deref() != Ok("1");
    if opt_on && hir.entry_bc_pc != 0 {
        rules::run_rules(hir);
    }
    // Adaptive pass schedule (`LLP 0030.001` §2.1): loop-free functions skip `prove x2`/LICM/sink!
    let has_loop = hir.blocks.iter().any(|b| match b.term {
        hir::Terminator::Jump { is_backedge, .. } => is_backedge,
        hir::Terminator::Branch { then_backedge, else_backedge, .. } => {
            then_backedge || else_backedge
        }
        _ => false,
    });
    if opt_on {
        if cfg.verify_always {
            check_hir(hir).map_err(CompileError::Verify)?;
        }
        if std::env::var("IBEX_SSA_NO_PROVE").as_deref() != Ok("1") {
            if has_loop {
                let live_insts = hir.insts.iter().filter(|i| !i.dead).count();
                prove::run_prove_and_opt(hir);
                rules::run_rules(hir);
                // Only run the second prove+LICM pass on compact/numeric loops (skip on huge 800+ inst dispatchers!).
                if live_insts <= 800 {
                    prove::run_prove_and_opt(hir);
                    rules::run_rules(hir);
                    prove::run_gvn_and_bce_only(hir);
                    sink::vectorize_u8_sum_loops(hir);
                }
            } else {
                // Lightweight single-pass GVN + `GuardObjShape` cap-hoist for loop-free methods
                // (`Counter.step`, `writeU8`, `readU8`, etc.): collapses 6+ redundant `GuardObjShape(this)`
                // checks into 1 and forwards `this.pos` loads across `StoreObjSlot` in ~5 µs!
                prove::run_gvn_and_bce_only(hir);
                rules::run_rules(hir);
            }
            if cfg.verify_always {
                check_hir(hir).map_err(CompileError::Verify)?;
            }
        }
        if has_loop && cfg.alloc_sinking && std::env::var("IBEX_SSA_NO_SINK").as_deref() != Ok("1") {
            let sunk = sink::run_allocation_sinking(hir);
            if sunk > 0 && cfg.verify_always {
                check_hir(hir).map_err(CompileError::Verify)?;
            }
        }
    }
    let max_fp = match cfg.target {
        TargetArch::X86_64 => lir::NUM_ALLOC_FP_X64,
        TargetArch::Aarch64 => lir::NUM_ALLOC_FP_ARM64,
    };
    let lir = lir::allocate_registers_for_target(hir, cfg.clobber_dead, max_fp);
    if cfg.verify_always {
        check_lir(hir, &lir).map_err(CompileError::Verify)?;
    }
    Ok(lir)
}

/// Compile one `.ibc` function through the complete SSA pipeline and return its `HirFunction`,
/// `LirFunction`, and `CompiledCode`.
pub fn compile_function_detailed(
    view: &ModuleView<'_>,
    fn_id: u32,
    snap: &FeedbackSnapshot,
    cfg: CompileConfig,
) -> Result<(HirFunction, LirFunction, CompiledCode), CompileError> {
    let (hir, lir) = build_and_opt_lir(view, fn_id, snap, &cfg)?;
    let code = match cfg.target {
        TargetArch::X86_64 => arch::x86_64::emit_x86_64(&hir, &lir),
        TargetArch::Aarch64 => arch::aarch64::emit_aarch64(&hir, &lir, cfg.aarch64_jscvt),
    }
    .map_err(CompileError::Codegen)?;
    Ok((hir, lir, code))
}

/// Compile one `.ibc` function directly to `CompiledCode`.
pub fn compile_function(
    view: &ModuleView<'_>,
    fn_id: u32,
    snap: &FeedbackSnapshot,
    cfg: CompileConfig,
) -> Result<CompiledCode, CompileError> {
    let (_, _, code) = compile_function_detailed(view, fn_id, snap, cfg)?;
    Ok(code)
}
