//! Two-stage `.ibc` bytecode verifier:
//!   1. `verify_module_header` — O(1) eager file-structure & table bounds check at load.
//!   2. `verify_function` — lazy per-function instruction stream check on first call.
//!
//! @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch — two-stage verifier
//! @ref LLP 0002#1-core-principle-verify-what-justifies-unsafe-and-security-not-the-entire-js-library — Target 2 verifier soundness

use crate::format::{
    HEADER_SIZE, IBC_FLAG_DEBUG_FUNC_FILE, IBC_FLAG_FUNC_PACKAGES, IBC_FLAG_HAS_DEBUG, IBC_MAGIC,
    IBC_VERSION, IbcHeader, ModuleView, rd_u16, rd_u32,
};
use crate::manifest::{IBC_FLAG_CAP_MANIFEST, verify_cap_manifest};
use crate::opcode::Opcode;
use crate::spec::{
    DEFINE_FLAGS_END, DEFINE_KIND_MASK, ERROR_KIND_COUNT, OperandKind, TYPEOF_TAG_IS_OBJECT,
    TYPEOF_TAG_NEGATE,
};
pub use crate::verify_core::{UpvalDemands, is_allowed_call_builtin};
use crate::verify_core::{
    CellCheckResult, JsValCheckResult, RegType, UpvalMask, check_builtin_window, check_call_window,
    check_cell_operand_kind, check_exc_handler_bounds, check_js_val_operand_kind,
    check_jump_target_in_bounds, check_num_regs_and_params, check_reg_in_bounds, check_table_range,
    is_valid_put_own_by_slot_obj, join_reg_type_core,
};
use std::collections::VecDeque;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct VerifyError {
    pub kind: &'static str,
    pub detail: String,
}

impl VerifyError {
    pub(crate) fn new(kind: &'static str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

impl core::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ibc verify ({}): {}", self.kind, self.detail)
    }
}

impl std::error::Error for VerifyError {}

/// Stage 1: O(1) eager header and section bounds verification at module load.
///
/// When compiled with `laser-bc-stage1` (and outside Miri), delegates Stage 1 structural header,
/// string-pool, exception-table, function-table, debug-table, `CapManifest`, and SLP template
/// verification to the Lean-certified Laser Stage 1 kernel (`ibc_header` + `ibc_manifest` +
/// `std.utf8`), followed by the Verus-verified `verify_core::check_table_range` conjunction on
/// `consts` and `code` (exact conjunction: rejects if either fails; preserves first-error
/// precedence on rejection). Under `--no-default-features` or Miri, runs the pure-Rust oracle
/// [`verify_module_header_rust`].
pub fn verify_module_header(bytes: &[u8]) -> Result<ModuleView<'_>, VerifyError> {
    #[cfg(all(feature = "laser-bc-stage1", not(miri)))]
    {
        verify_module_header_laser(bytes)
    }
    #[cfg(not(all(feature = "laser-bc-stage1", not(miri))))]
    {
        verify_module_header_rust(bytes)
    }
}

/// Returns `true` when `len` fits in Laser's `u32` slice length (`len <= u32::MAX`).
#[cfg(all(feature = "laser-bc-stage1", not(miri)))]
#[inline]
pub(crate) const fn laser_stage1_len_fits_u32(len: usize) -> bool {
    len <= u32::MAX as usize
}

/// Laser Stage 1 `.ibc` header & section verifier (`ibc_header` + `ibc_manifest` + `std.utf8`,
/// 100% Lean-certified no-trap IR, `0` checks emitted) with post-`Ok` Verus `check_table_range`
/// conjunction on `consts` and `code` and graceful Rust fallback for slices exceeding `u32::MAX`.
#[cfg(all(feature = "laser-bc-stage1", not(miri)))]
pub fn verify_module_header_laser(bytes: &[u8]) -> Result<ModuleView<'_>, VerifyError> {
    use crate::laser_stage1::ibc_header::{self, LaserError};

    // Laser slices are `u32`-indexed; delegate >4 GiB buffers directly to the Rust oracle rather
    // than trapping on `len > u32::MAX` (`LLP 0025.000 Step 10.2`).
    if !laser_stage1_len_fits_u32(bytes.len()) {
        return verify_module_header_rust(bytes);
    }

    match ibc_header::verify_ibc_header(bytes) {
        Ok(h) => {
            let header = IbcHeader {
                magic: IBC_MAGIC,
                version: IBC_VERSION,
                flags: h.flags as u16,
                num_functions: h.num_functions,
                entry_func: h.entry_func,
                strings_off: h.strings_off,
                num_strings: h.num_strings,
                consts_off: h.consts_off,
                num_consts: h.num_consts,
                obj_tmpls_off: h.obj_tmpls_off,
                num_obj_tmpls: h.num_obj_tmpls,
                arr_tmpls_off: h.arr_tmpls_off,
                num_arr_tmpls: h.num_arr_tmpls,
                funcs_off: h.funcs_off,
                code_off: h.code_off,
                code_len: h.code_len,
                exc_off: h.exc_off,
                num_exc: h.num_exc,
            };
            // Retain the Verus-verified `verify_core::check_table_range` proof gate on `consts` &
            // `code` post-`Ok(hdr)` (exact conjunction: reject if either fails, while preserving
            // Laser's first-error precedence!).
            check_range(
                bytes.len(),
                header.consts_off,
                header.num_consts,
                8,
                "consts",
            )?;
            check_range(bytes.len(), header.code_off, header.code_len, 1, "code")?;
            Ok(ModuleView { bytes, header })
        }
        Err(LaserError::Fail(code)) => Err(map_laser_stage1_err(code)),
        Err(trap) => Err(VerifyError::new(
            "header.laser_trap",
            format!("unexpected Laser Stage 1 trap: {trap:?}"),
        )),
    }
}

/// Pure helper mapping Laser Stage 1 `IbcErr` discriminant `code` to the exact `VerifyError.kind`
/// string produced by [`verify_module_header_rust`].
///
/// Exhaustively matches every `IbcErr` variant via generated `IbcErr::from_tag(code)` so adding
/// any new variant in `ibc_header.lsr` is a compile-time error until mapped here!
#[cfg(all(feature = "laser-bc-stage1", not(miri)))]
#[inline]
pub(crate) fn map_laser_stage1_err(code: u32) -> VerifyError {
    use crate::laser_stage1::ibc_header::IbcErr;

    // On 64-bit targets, Rust's `usize::checked_mul(stride <= 28)` on `u32` counts never overflows
    // `usize` and instead fails the `end > bytes.len()` bounds check (`"header.bounds"`).
    // On 32-bit targets, `u32 * stride` overflows `usize` (`"header.overflow"`).
    let overflow_kind = if cfg!(target_pointer_width = "64") {
        "header.bounds"
    } else {
        "header.overflow"
    };

    let kind: &'static str = match IbcErr::from_tag(code) {
        Some(IbcErr::HeaderTruncated) => "header.truncated",
        Some(IbcErr::HeaderMagic) => "header.magic",
        Some(IbcErr::HeaderVersion) => "header.version",
        Some(IbcErr::HeaderFlags) => "header.flags",
        Some(IbcErr::HeaderEntry) => "header.entry",
        Some(IbcErr::HeaderPoolLimit) => "header.pool_limit",
        Some(IbcErr::HeaderOverflow) => overflow_kind,
        Some(IbcErr::HeaderBounds) => "header.bounds",
        Some(IbcErr::StringsEntry) => "strings.entry",
        Some(IbcErr::StringsUtf16Align) => "strings.utf16_align",
        Some(IbcErr::ExcFuncId) => "exc.func_id",
        Some(IbcErr::ExcOrder) => "exc.order",
        Some(IbcErr::ExcDecode) => "exc.decode",
        Some(IbcErr::ExcCount) => "exc.count",
        Some(IbcErr::ExcReg) => "exc.reg",
        Some(IbcErr::ExcOverflow) => "exc.overflow",
        Some(IbcErr::ExcTotal) => "exc.total",
        Some(IbcErr::FuncsOverflowIdx) => "funcs.overflow_idx",
        Some(IbcErr::DebugTruncated) => "debug.truncated",
        Some(IbcErr::DebugBounds) => "debug.bounds",
        Some(IbcErr::DebugFlags) => "debug.flags",
        Some(IbcErr::DebugSourceFile) => "debug.source_file",
        Some(IbcErr::DebugFuncSourceFile) => "debug.func_source_file",
        Some(IbcErr::ManifestTruncated) => "manifest.truncated",
        Some(IbcErr::ManifestBounds) => "manifest.bounds",
        Some(IbcErr::ManifestProfile) => "manifest.profile",
        Some(IbcErr::ManifestUtf8) => "manifest.utf8",
        Some(IbcErr::ObjTmplEntry) => "obj_tmpls.entry",
        Some(IbcErr::ObjTmplKey) => "obj_tmpls.key",
        Some(IbcErr::ObjTmplStr) => "obj_tmpls.str",
        Some(IbcErr::ArrTmplEntry) => "arr_tmpls.entry",
        Some(IbcErr::ArrTmplStr) => "arr_tmpls.str",
        // Stage 2 variants (not produced by `verify_ibc_header`, explicitly enumerated for exhaustiveness):
        Some(
            IbcErr::FuncId
            | IbcErr::FuncNameStr
            | IbcErr::FuncPkgStr
            | IbcErr::FuncRegs
            | IbcErr::FuncParams
            | IbcErr::FuncUpvals
            | IbcErr::FuncEntryUpvals
            | IbcErr::FuncCode
            | IbcErr::FuncEmpty
            | IbcErr::InstOpcode
            | IbcErr::InstTruncated
            | IbcErr::InstReg
            | IbcErr::InstCallWindow
            | IbcErr::InstBuiltinWindow
            | IbcErr::InstConst
            | IbcErr::InstStr
            | IbcErr::InstObjTmpl
            | IbcErr::InstArrTmpl
            | IbcErr::InstFn
            | IbcErr::InstIc
            | IbcErr::InstUpval
            | IbcErr::InstImm
            | IbcErr::InstForbiddenBuiltin
            | IbcErr::FuncFallthrough
            | IbcErr::InstJumpTarget
            | IbcErr::FuncExc
            | IbcErr::CfgTypeConflict
            | IbcErr::ArenaOom
            | IbcErr::CapOperand
            | IbcErr::CapPackage
            | IbcErr::CapUndeclared
            | IbcErr::FuncTooLarge
            | IbcErr::CfgFuelExhausted
            | IbcErr::InstCellType
            | IbcErr::InstCellEscape
            | IbcErr::InstUpvalType
            | IbcErr::InstClosureUninit
            | IbcErr::InstClosureType
            | IbcErr::InstObjectType,
        )
        | None => "header.unknown_err",
    };
    VerifyError::new(kind, format!("laser stage1 rejected ({kind}, code={code})"))
}

/// Independent pure-Rust Stage 1 `.ibc` header verifier (active under `--no-default-features`,
/// Miri, >4 GiB slices, and as the reference oracle in differential parity tests).
pub fn verify_module_header_rust(bytes: &[u8]) -> Result<ModuleView<'_>, VerifyError> {
    if bytes.len() < HEADER_SIZE {
        return Err(VerifyError::new(
            "header.truncated",
            "artifact smaller than header",
        ));
    }
    let magic: [u8; 4] = bytes[0..4].try_into().unwrap();
    if magic != IBC_MAGIC {
        return Err(VerifyError::new("header.magic", "invalid IBC magic"));
    }
    let version = rd_u16(bytes, 4);
    if version != IBC_VERSION {
        return Err(VerifyError::new(
            "header.version",
            format!("unsupported IBC version {version}"),
        ));
    }
    let header = IbcHeader {
        magic,
        version,
        flags: rd_u16(bytes, 6),
        num_functions: rd_u32(bytes, 8),
        entry_func: rd_u32(bytes, 12),
        strings_off: rd_u32(bytes, 16),
        num_strings: rd_u32(bytes, 20),
        consts_off: rd_u32(bytes, 24),
        num_consts: rd_u32(bytes, 28),
        obj_tmpls_off: rd_u32(bytes, 32),
        num_obj_tmpls: rd_u32(bytes, 36),
        arr_tmpls_off: rd_u32(bytes, 40),
        num_arr_tmpls: rd_u32(bytes, 44),
        funcs_off: rd_u32(bytes, 48),
        code_off: rd_u32(bytes, 52),
        code_len: rd_u32(bytes, 56),
        exc_off: rd_u32(bytes, 60),
        num_exc: rd_u32(bytes, 64),
    };

    let known_flags = IBC_FLAG_HAS_DEBUG
        | IBC_FLAG_DEBUG_FUNC_FILE
        | IBC_FLAG_CAP_MANIFEST
        | IBC_FLAG_FUNC_PACKAGES;
    if (header.flags & !known_flags) != 0 {
        return Err(VerifyError::new(
            "header.flags",
            format!("unknown header flags 0x{:04x}", header.flags),
        ));
    }
    if header.num_functions == 0 || header.entry_func >= header.num_functions {
        return Err(VerifyError::new("header.entry", "entry_func out of bounds"));
    }
    if header.num_consts > 65536 || header.num_obj_tmpls > 65536 || header.num_arr_tmpls > 65536 {
        return Err(VerifyError::new(
            "header.pool_limit",
            "constant or template pool count exceeds u16 index space",
        ));
    }
    crate::pack::verify_strings(bytes, &header)?;
    check_range(
        bytes.len(),
        header.consts_off,
        header.num_consts,
        8,
        "consts",
    )?;
    check_range(bytes.len(), header.code_off, header.code_len, 1, "code")?;
    crate::pack_meta::verify_exc(bytes, &header)?;
    let funcs_end = crate::pack_meta::verify_funcs(bytes, &header)?;

    let has_debug = (header.flags & IBC_FLAG_HAS_DEBUG) != 0;
    let has_func_file = (header.flags & IBC_FLAG_DEBUG_FUNC_FILE) != 0;
    let has_cap_manifest = (header.flags & IBC_FLAG_CAP_MANIFEST) != 0;
    if has_func_file && !has_debug {
        return Err(VerifyError::new(
            "debug.flags",
            "IBC_FLAG_DEBUG_FUNC_FILE requires IBC_FLAG_HAS_DEBUG",
        ));
    }
    let section_end = if has_debug {
        crate::pack_meta::verify_debug(bytes, &header, funcs_end)?
    } else {
        funcs_end
    };
    if has_cap_manifest {
        verify_cap_manifest(bytes, section_end)?;
    }

    let view = ModuleView { bytes, header };
    for oid in 0..header.num_obj_tmpls {
        let oid16 = u16::try_from(oid)
            .map_err(|_| VerifyError::new("obj_tmpls.count", "num_obj_tmpls exceeds u16::MAX"))?;
        view.validate_obj_template(oid16)
            .map_err(|kind| VerifyError::new(kind, format!("object template {oid} invalid")))?;
    }
    for aid in 0..header.num_arr_tmpls {
        let aid16 = u16::try_from(aid)
            .map_err(|_| VerifyError::new("arr_tmpls.count", "num_arr_tmpls exceeds u16::MAX"))?;
        view.validate_arr_template(aid16)
            .map_err(|kind| VerifyError::new(kind, format!("array template {aid} invalid")))?;
    }

    Ok(view)
}

fn check_range(
    total: usize,
    off: u32,
    count: u32,
    stride: usize,
    name: &'static str,
) -> Result<(), VerifyError> {
    if check_table_range(total, off, count, stride).is_none() {
        let overflow = (count as usize)
            .checked_mul(stride)
            .and_then(|span| (off as usize).checked_add(span))
            .is_none();
        if overflow {
            return Err(VerifyError::new(
                "header.overflow",
                format!("{name} size overflow"),
            ));
        }
        return Err(VerifyError::new(
            "header.bounds",
            format!("{name} table exceeds file length"),
        ));
    }
    Ok(())
}

#[path = "verify_cache.rs"]
mod verify_cache;
pub use verify_cache::VerifyCache;
use verify_cache::{CachedDemands, FxU32Map};

/// Stage 2: Lazy per-function instruction verification called on first invocation of `func_id`.
///
/// Guarantees:
/// - Every opcode is valid and ends inside `code`.
/// - Every register index is `< num_regs` (and call argument windows stay in bounds).
/// - Every jump target lands on a valid instruction boundary inside `code`.
/// - Every string/const/template/function/IC/upvalue index is in bounds.
/// - Every typed heap operand (`LoadCell`, `StoreCell`, `SetClosureUpval`, `PutOwnBySlot`)
///   receives a statically proved cell/closure/object operand and matching capture layout.
/// - The last instruction terminates control flow (`Ret`, `RetUndef`, `Throw`, `Jmp`, `Jmp32`).
pub fn verify_function(module: &ModuleView<'_>, func_id: u32) -> Result<(), VerifyError> {
    verify_function_inner(module, func_id, None).map(|_| ())
}

/// Like [`verify_function`], but reuses converged child-closure `UpvalDemands` in `cache`
/// across functions within the same immutable `.ibc` module (eliminating O(depth * N)
/// re-decoding of nested closures while preserving identical accept/reject semantics).
pub fn verify_function_cached(
    module: &ModuleView<'_>,
    func_id: u32,
    cache: &mut VerifyCache,
) -> Result<(), VerifyError> {
    verify_function_demands_cached(module, func_id, cache).map(|_| ())
}

/// Like [`verify_function_cached`], also returning the verified function's converged
/// [`UpvalDemands`] (which upvalue indices are required to hold `UpvalCell`s vs JS values).
pub fn verify_function_demands_cached(
    module: &ModuleView<'_>,
    func_id: u32,
    cache: &mut VerifyCache,
) -> Result<UpvalDemands, VerifyError> {
    verify_function_inner(module, func_id, Some(cache))
}

fn verify_function_inner(
    module: &ModuleView<'_>,
    func_id: u32,
    mut cache: Option<&mut VerifyCache>,
) -> Result<UpvalDemands, VerifyError> {
    enum FastResult {
        Done(UpvalDemands),
        NeedChildren(Box<DecodedFunction>),
    }
    // Fast zero-copy path: borrow `STRUCT_SCRATCH` across Pass 1-3 AND Pass 4 whenever
    // `func_id` needs no uncached child closure decoding (covers FastLeaf, all leaf
    // functions, and parents whose children are already cached).
    let step = STRUCT_SCRATCH.with(|cell| -> Result<FastResult, VerifyError> {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = StructScratchGuard(&mut borrowed);
            let meta = verify_function_structure_into_scratch(module, func_id, guard.0)?;
            if !meta.needs_type_analysis {
                if meta.num_upvalues > 0
                    && let Some(c) = cache.as_deref_mut()
                {
                    c.set(func_id, UpvalDemands::default(), false);
                }
                return Ok(FastResult::Done(UpvalDemands::default()));
            }
            if guard.0.closure_targets.is_empty() {
                let view = guard.0.as_view(meta, module);
                let demands =
                    verify_types::analyze_single_borrowed(module, func_id, &view, None)?;
                if meta.num_upvalues > 0
                    && let Some(c) = cache.as_deref_mut()
                {
                    c.set(func_id, demands, false);
                }
                return Ok(FastResult::Done(demands));
            }
            if let Some(c) = cache.as_deref()
                && guard
                    .0
                    .closure_targets
                    .iter()
                    .all(|&tid| tid != func_id && c.get(tid).is_some())
            {
                let view = guard.0.as_view(meta, module);
                let demands =
                    verify_types::analyze_single_borrowed(module, func_id, &view, Some(c))?;
                if meta.num_upvalues > 0
                    && let Some(c) = cache.as_deref_mut()
                {
                    c.set(func_id, demands, false);
                }
                return Ok(FastResult::Done(demands));
            }
            Ok(FastResult::NeedChildren(Box::new(
                guard.0.clone_decoded(meta),
            )))
        } else {
            let mut local = StructScratch::default();
            let meta = verify_function_structure_into_scratch(module, func_id, &mut local)?;
            if !meta.needs_type_analysis {
                if meta.num_upvalues > 0
                    && let Some(c) = cache.as_deref_mut()
                {
                    c.set(func_id, UpvalDemands::default(), false);
                }
                return Ok(FastResult::Done(UpvalDemands::default()));
            }
            Ok(FastResult::NeedChildren(Box::new(
                local.clone_decoded(meta),
            )))
        }
    })?;
    match step {
        FastResult::Done(d) => Ok(d),
        FastResult::NeedChildren(decoded) => {
            verify_types::verify_heap_operands(module, func_id, &decoded, cache)
        }
    }
}

// @ref LLP 0007.012#23-per-module-upvaldemands-cache--sparse-bitset-dataflow-verifyrs-modules_rtrs — compact instruction-boundary index
/// Instruction starts in a 64-byte block and the index of its first instruction.
#[derive(Default, Clone, Copy)]
struct BoundaryBlock {
    starts: u64,
    first_index: u32,
}

#[derive(Default)]
struct InstructionBoundaries(Vec<BoundaryBlock>);

impl InstructionBoundaries {
    #[cfg(test)]
    fn new(byte_len: usize) -> Self {
        let mut out = Self::default();
        out.reset(byte_len);
        out
    }

    #[cfg(test)]
    fn reset(&mut self, byte_len: usize) {
        let blocks = byte_len.div_ceil(64);
        self.0.clear();
        self.0.resize(blocks, BoundaryBlock::default());
    }

    fn build_from_pcs(&mut self, byte_len: usize, inst_pcs: &[u32]) {
        let blocks = byte_len.div_ceil(64);
        self.0.clear();
        self.0.resize(blocks, BoundaryBlock::default());
        let mut cur_b = usize::MAX;
        let mut cur_starts = 0u64;
        let mut cur_first = 0u32;
        for (idx, &pc) in inst_pcs.iter().enumerate() {
            let b = (pc as usize) >> 6;
            let bit = 1u64 << (pc & 63);
            if b != cur_b {
                if cur_b != usize::MAX {
                    self.0[cur_b] = BoundaryBlock {
                        first_index: cur_first,
                        starts: cur_starts,
                    };
                }
                cur_b = b;
                cur_first = idx as u32;
                cur_starts = bit;
            } else {
                cur_starts |= bit;
            }
        }
        if cur_b != usize::MAX {
            self.0[cur_b] = BoundaryBlock {
                first_index: cur_first,
                starts: cur_starts,
            };
        }
    }

    #[cfg(test)]
    #[inline(always)]
    fn insert(&mut self, pc: usize, index: u32) {
        let block = &mut self.0[pc >> 6];
        if block.starts == 0 {
            block.first_index = index;
        }
        block.starts |= 1u64 << (pc & 63);
    }

    #[inline(always)]
    fn index(&self, pc: usize) -> Option<usize> {
        let block = *self.0.get(pc >> 6)?;
        let bit = 1u64 << (pc & 63);
        (block.starts & bit != 0)
            .then(|| (block.first_index + (block.starts & (bit - 1)).count_ones()) as usize)
    }
}

#[derive(Clone, Copy)]
struct BoundariesRef<'a>(&'a [BoundaryBlock]);

impl BoundariesRef<'_> {
    #[inline(always)]
    fn index(&self, pc: usize) -> Option<usize> {
        let block = *self.0.get(pc >> 6)?;
        let bit = 1u64 << (pc & 63);
        (block.starts & bit != 0)
            .then(|| (block.first_index + (block.starts & (bit - 1)).count_ones()) as usize)
    }
}

#[derive(Clone, Copy)]
struct StructureMeta {
    num_regs: usize,
    num_upvalues: u16,
    needs_type_analysis: bool,
    has_put_own_by_slot: bool,
    has_cap_resolve: bool,
    has_jumps: bool,
    num_leaders: usize,
    single_block: bool,
    code_off: u32,
    code_len: u32,
    package_str: u32,
}

#[derive(Clone, Copy)]
struct DecodedView<'a> {
    num_regs: usize,
    needs_type_analysis: bool,
    has_put_own_by_slot: bool,
    has_cap_resolve: bool,
    has_jumps: bool,
    num_leaders: usize,
    package_str: u32,
    code: &'a [u8],
    inst_pcs: &'a [u32],
    boundaries: BoundariesRef<'a>,
    leader_id: &'a [u32],
    handlers: &'a [(usize, usize, usize, u8)],
}

#[derive(Default)]
struct StructScratch {
    boundaries: InstructionBoundaries,
    jumps: Vec<(usize, isize)>,
    inst_pcs: Vec<u32>,
    raw_handlers: Vec<crate::format::ExceptionHandler>,
    leader_id: Vec<u32>,
    closure_targets: Vec<u32>,
    handlers: Vec<(usize, usize, usize, u8)>,
}

const STRUCT_BOUNDARIES_CAP_LIMIT: usize = 512;
const STRUCT_JUMPS_CAP_LIMIT: usize = 1024;
const STRUCT_INST_PCS_CAP_LIMIT: usize = 4096;

impl StructScratch {
    fn trim(&mut self) {
        self.boundaries.0.clear();
        if self.boundaries.0.capacity() > STRUCT_BOUNDARIES_CAP_LIMIT {
            self.boundaries.0 = Vec::new();
        }
        self.jumps.clear();
        if self.jumps.capacity() > STRUCT_JUMPS_CAP_LIMIT {
            self.jumps = Vec::new();
        }
        self.inst_pcs.clear();
        if self.inst_pcs.capacity() > STRUCT_INST_PCS_CAP_LIMIT {
            self.inst_pcs = Vec::new();
        }
        self.raw_handlers.clear();
        if self.raw_handlers.capacity() > STRUCT_BOUNDARIES_CAP_LIMIT {
            self.raw_handlers = Vec::new();
        }
        self.leader_id.clear();
        if self.leader_id.capacity() > STRUCT_INST_PCS_CAP_LIMIT {
            self.leader_id = Vec::new();
        }
        self.closure_targets.clear();
        if self.closure_targets.capacity() > STRUCT_BOUNDARIES_CAP_LIMIT {
            self.closure_targets = Vec::new();
        }
        self.handlers.clear();
        if self.handlers.capacity() > STRUCT_BOUNDARIES_CAP_LIMIT {
            self.handlers = Vec::new();
        }
    }

    #[inline]
    fn as_view<'a>(&'a self, meta: StructureMeta, module: &'a ModuleView<'a>) -> DecodedView<'a> {
        let code_start = (module.header.code_off as usize) + (meta.code_off as usize);
        let code = &module.bytes[code_start..code_start + (meta.code_len as usize)];
        DecodedView {
            num_regs: meta.num_regs,
            needs_type_analysis: meta.needs_type_analysis,
            has_put_own_by_slot: meta.has_put_own_by_slot,
            has_cap_resolve: meta.has_cap_resolve,
            has_jumps: meta.has_jumps,
            num_leaders: meta.num_leaders,
            package_str: meta.package_str,
            code,
            inst_pcs: &self.inst_pcs,
            boundaries: BoundariesRef(if meta.single_block {
                &[]
            } else {
                &self.boundaries.0
            }),
            leader_id: &self.leader_id,
            handlers: &self.handlers,
        }
    }

    fn clone_decoded(&self, meta: StructureMeta) -> DecodedFunction {
        if !meta.needs_type_analysis {
            return DecodedFunction {
                meta,
                inst_pcs: Vec::new(),
                boundaries: InstructionBoundaries::default(),
                leader_id: Vec::new(),
                closure_targets: Vec::new(),
                handlers: Vec::new(),
            };
        }
        DecodedFunction {
            meta,
            inst_pcs: self.inst_pcs.clone(),
            boundaries: if meta.single_block {
                InstructionBoundaries::default()
            } else {
                InstructionBoundaries(self.boundaries.0.clone())
            },
            leader_id: self.leader_id.clone(),
            closure_targets: self.closure_targets.clone(),
            handlers: self.handlers.clone(),
        }
    }
}

struct StructScratchGuard<'a>(&'a mut StructScratch);

impl Drop for StructScratchGuard<'_> {
    fn drop(&mut self) {
        self.0.trim();
    }
}

std::thread_local! {
    static STRUCT_SCRATCH: std::cell::RefCell<StructScratch> =
        std::cell::RefCell::new(StructScratch::default());
}

#[cfg(test)]
#[allow(dead_code)]
enum StructureResult {
    FastLeaf {
        num_regs: usize,
        num_upvalues: u16,
    },
    NeedsTypes(DecodedFunction),
}

struct DecodedFunction {
    meta: StructureMeta,
    inst_pcs: Vec<u32>,
    boundaries: InstructionBoundaries,
    leader_id: Vec<u32>,
    closure_targets: Vec<u32>,
    handlers: Vec<(usize, usize, usize, u8)>, // (try_start, try_end, handler_idx, exc_reg)
}

impl DecodedFunction {
    #[inline]
    fn as_view<'a>(&'a self, module: &'a ModuleView<'a>) -> DecodedView<'a> {
        let code_start = (module.header.code_off as usize) + (self.meta.code_off as usize);
        let code = &module.bytes[code_start..code_start + (self.meta.code_len as usize)];
        DecodedView {
            num_regs: self.meta.num_regs,
            needs_type_analysis: self.meta.needs_type_analysis,
            has_put_own_by_slot: self.meta.has_put_own_by_slot,
            has_cap_resolve: self.meta.has_cap_resolve,
            has_jumps: self.meta.has_jumps,
            num_leaders: self.meta.num_leaders,
            package_str: self.meta.package_str,
            code,
            inst_pcs: &self.inst_pcs,
            boundaries: BoundariesRef(&self.boundaries.0),
            leader_id: &self.leader_id,
            handlers: &self.handlers,
        }
    }
}

#[cfg(test)]
use verify_specs::verify_spec;

#[cfg(test)]
fn verify_function_structure(
    module: &ModuleView<'_>,
    func_id: u32,
) -> Result<DecodedFunction, VerifyError> {
    with_verified_structure(module, func_id, |meta, scratch| {
        Ok(scratch.clone_decoded(meta))
    })
}

#[cfg(test)]
fn verify_function_structure_opt(
    module: &ModuleView<'_>,
    func_id: u32,
) -> Result<StructureResult, VerifyError> {
    STRUCT_SCRATCH.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = StructScratchGuard(&mut borrowed);
            let meta = verify_function_structure_into_scratch(module, func_id, guard.0)?;
            if !meta.needs_type_analysis {
                Ok(StructureResult::FastLeaf {
                    num_regs: meta.num_regs,
                    num_upvalues: meta.num_upvalues,
                })
            } else {
                Ok(StructureResult::NeedsTypes(guard.0.clone_decoded(meta)))
            }
        } else {
            let mut local = StructScratch::default();
            let meta = verify_function_structure_into_scratch(module, func_id, &mut local)?;
            if !meta.needs_type_analysis {
                Ok(StructureResult::FastLeaf {
                    num_regs: meta.num_regs,
                    num_upvalues: meta.num_upvalues,
                })
            } else {
                Ok(StructureResult::NeedsTypes(local.clone_decoded(meta)))
            }
        }
    })
}

fn with_verified_structure<R>(
    module: &ModuleView<'_>,
    func_id: u32,
    f: impl FnOnce(StructureMeta, &StructScratch) -> Result<R, VerifyError>,
) -> Result<R, VerifyError> {
    STRUCT_SCRATCH.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut() {
            let guard = StructScratchGuard(&mut borrowed);
            let meta = verify_function_structure_into_scratch(module, func_id, guard.0)?;
            f(meta, guard.0)
        } else {
            let mut local = StructScratch::default();
            let meta = verify_function_structure_into_scratch(module, func_id, &mut local)?;
            f(meta, &local)
        }
    })
}

fn validate_jumps(
    func_id: u32,
    code_len: usize,
    jumps: &[(usize, isize)],
    boundaries: &InstructionBoundaries,
    mut on_target: impl FnMut(usize),
) -> Result<(), VerifyError> {
    for &(src, rel) in jumps {
        let Some(tgt) = check_jump_target_in_bounds(src, rel, code_len) else {
            return Err(VerifyError::new(
                "inst.jump_target",
                format!("fn {func_id} pc {src}: invalid jump target"),
            ));
        };
        let Some(target_idx) = boundaries.index(tgt) else {
            return Err(VerifyError::new(
                "inst.jump_target",
                format!("fn {func_id} pc {src}: invalid jump target {tgt}"),
            ));
        };
        on_target(target_idx);
    }
    Ok(())
}

fn validate_handlers(
    raw_handlers: &[crate::format::ExceptionHandler],
    code_len: usize,
    nr: usize,
    boundaries: &InstructionBoundaries,
    mut on_handler: impl FnMut(usize, usize, usize, u8),
) -> Result<(), VerifyError> {
    for h in raw_handlers {
        let s = h.try_start as usize;
        let e = h.try_end as usize;
        let hp = h.handler_pc as usize;
        let exc_reg_u8 = u8::try_from(h.exc_reg).ok().filter(|&r| (r as usize) < nr);
        let Some(exc_reg) = exc_reg_u8 else {
            return Err(VerifyError::new(
                "func.exc",
                "exception register out of bounds",
            ));
        };
        let hidx = if check_exc_handler_bounds(s, e, hp, code_len, exc_reg, nr)
            && boundaries.index(s).is_some()
            && (e >= code_len || boundaries.index(e).is_some())
        {
            boundaries.index(hp)
        } else {
            None
        };
        let Some(hidx) = hidx else {
            return Err(VerifyError::new(
                "func.exc",
                "invalid exception handler offsets",
            ));
        };
        on_handler(s, e, hidx, exc_reg);
    }
    Ok(())
}

fn verify_function_structure_into_scratch(
    module: &ModuleView<'_>,
    func_id: u32,
    scratch: &mut StructScratch,
) -> Result<StructureMeta, VerifyError> {
    verify_function_structure_with_exc(module, func_id, scratch, None)
}

fn verify_function_structure_with_exc(
    module: &ModuleView<'_>,
    func_id: u32,
    scratch: &mut StructScratch,
    exc_cursor: Option<&mut crate::pack_meta::ExcDirCursor<'_>>,
) -> Result<StructureMeta, VerifyError> {
    let meta = module
        .function_meta_no_exc(func_id)
        .ok_or_else(|| VerifyError::new("func.id", format!("bad function id {func_id}")))?;
    if meta.name_str >= module.header.num_strings {
        return Err(VerifyError::new(
            "func.name_str",
            format!(
                "function name_str {} out of bounds (num_strings={})",
                meta.name_str, module.header.num_strings
            ),
        ));
    }
    if meta.package_str != u32::MAX && meta.package_str >= module.header.num_strings {
        return Err(VerifyError::new(
            "func.package_str",
            format!(
                "function package_str {} out of bounds (num_strings={})",
                meta.package_str, module.header.num_strings
            ),
        ));
    }
    if !check_num_regs_and_params(meta.num_regs, meta.num_params) {
        if meta.num_regs == 0 || meta.num_regs > 256 {
            return Err(VerifyError::new("func.regs", "num_regs must be in 1..=256"));
        }
        return Err(VerifyError::new(
            "func.params",
            "num_params exceeds num_regs",
        ));
    }
    if meta.num_upvalues > 255 {
        return Err(VerifyError::new(
            "func.upvals",
            format!("num_upvalues {} exceeds maximum 255", meta.num_upvalues),
        ));
    }
    if func_id == module.header.entry_func && meta.num_upvalues != 0 {
        return Err(VerifyError::new(
            "func.entry_upvals",
            "entry function cannot declare upvalues",
        ));
    }
    let code = module
        .function_code(&meta)
        .ok_or_else(|| VerifyError::new("func.code", "code range out of bounds"))?;
    if code.is_empty() {
        return Err(VerifyError::new("func.empty", "empty function code"));
    }

    // Pass 1: verify operands in reusable scratch. Instruction boundaries are built
    // lazily only if the function has jumps or exception handlers (~56% have neither).
    scratch.inst_pcs.clear();
    scratch.jumps.clear();
    scratch.closure_targets.clear();
    scratch.raw_handlers.clear();
    scratch.leader_id.clear();
    scratch.handlers.clear();
    let inst_pcs = &mut scratch.inst_pcs;
    let jumps = &mut scratch.jumps;
    let closure_targets = &mut scratch.closure_targets;
    let nr = meta.num_regs as usize;
    let limits: [u32; 8] = [
        u32::MAX,
        nr as u32,
        module.header.num_strings,
        meta.num_ics as u32,
        meta.num_upvalues as u32,
        module.header.num_consts,
        module.header.num_obj_tmpls,
        module.header.num_arr_tmpls,
    ];
    let mut pc = 0usize;
    let mut last_flags = 0u8;
    let mut needs_type_flags = 0u8;
    let mut has_cap_resolve = false;
    let code_len = code.len();

    while pc < code_len {
        inst_pcs.push(pc as u32);
        let b = code[pc];
        let fs = verify_specs::FAST_PASS1[b as usize];
        let len = fs.byte_len as usize;
        if (fs.flags & verify_specs::F1_SPECIAL) == 0 && pc + 6 <= code_len {
            let w: [u8; 6] = code[pc..pc + 6].try_into().unwrap();
            let u16_off = (fs.offs & 7).min(4) as usize;
            let u8_off = ((fs.offs >> 4) & 7).min(5) as usize;
            let u16_val = u16::from_le_bytes([w[u16_off], w[u16_off + 1]]) as u32;
            let ok = ((w[1] as u32) < limits[(fs.lim1 & 7) as usize])
                & ((w[2] as u32) < limits[(fs.lim2 & 7) as usize])
                & ((w[3] as u32) < limits[(fs.lim3 & 7) as usize])
                & (u16_val < limits[(fs.u16_lim & 7) as usize])
                & ((w[u8_off] as u32) < limits[(fs.u8_lim & 7) as usize]);
            if !ok {
                verify_specs::verify_one_inst_slow(
                    module,
                    func_id,
                    &meta,
                    nr,
                    code,
                    pc,
                    jumps,
                    closure_targets,
                    &mut needs_type_flags,
                    &mut has_cap_resolve,
                )?;
            }
            needs_type_flags |= fs.flags;
            last_flags = fs.flags;
            pc += len;
            continue;
        }
        // Inline fast paths for the highest-frequency special opcodes when in-bounds.
        if len != 0 && pc + len <= code_len {
            const OP_JMP: u8 = Opcode::Jmp as u8;
            const OP_JMP8: u8 = Opcode::Jmp8 as u8;
            const OP_JTRUE: u8 = Opcode::JTrue as u8;
            const OP_JFALSE: u8 = Opcode::JFalse as u8;
            const OP_JNULLISH: u8 = Opcode::JNullish as u8;
            const OP_JNOT_NULLISH: u8 = Opcode::JNotNullish as u8;
            const OP_JTRUE8: u8 = Opcode::JTrue8 as u8;
            const OP_JFALSE8: u8 = Opcode::JFalse8 as u8;
            const OP_JNULLISH8: u8 = Opcode::JNullish8 as u8;
            const OP_JNOT_NULLISH8: u8 = Opcode::JNotNullish8 as u8;
            const OP_JLESS8: u8 = Opcode::JLess8 as u8;
            const OP_JLESS_N8: u8 = Opcode::JLessN8 as u8;
            const OP_JLE_N8: u8 = Opcode::JLeN8 as u8;
            const OP_JSTRICT_EQ8: u8 = Opcode::JStrictEq8 as u8;
            const OP_JSTRICT_NEQ8: u8 = Opcode::JStrictNeq8 as u8;
            const OP_INC_AND_JLESS_N8: u8 = Opcode::IncAndJLessN8 as u8;
            const OP_JSTRICT_EQ_I8_8: u8 = Opcode::JStrictEqI8_8 as u8;
            const OP_JSTRICT_NEQ_I8_8: u8 = Opcode::JStrictNeqI8_8 as u8;
            const OP_NEW_CLOSURE: u8 = Opcode::NewClosure as u8;
            const OP_NEW_CLOSURE8: u8 = Opcode::NewClosure8 as u8;
            const OP_NEW_CLOSURE0: u8 = Opcode::NewClosure0 as u8;
            const OP_NEW_CLOSURE0_8: u8 = Opcode::NewClosure0_8 as u8;
            const OP_NEW_CLOSURE1: u8 = Opcode::NewClosure1 as u8;
            const OP_NEW_CLOSURE1_8: u8 = Opcode::NewClosure1_8 as u8;
            const OP_DEFINE_OWN: u8 = Opcode::DefineOwn as u8;
            const OP_CALL: u8 = Opcode::Call as u8;
            const OP_CONSTRUCT: u8 = Opcode::Construct as u8;
            const OP_GET_UPVALS: u8 = Opcode::GetUpvals as u8;
            let handled = match b {
                OP_JMP => {
                    let rel = i16::from_le_bytes([code[pc + 1], code[pc + 2]]) as isize;
                    jumps.push((pc, rel));
                    true
                }
                OP_JMP8 => {
                    jumps.push((pc, (code[pc + 1] as i8) as isize));
                    true
                }
                OP_JTRUE | OP_JFALSE | OP_JNULLISH | OP_JNOT_NULLISH
                    if (code[pc + 1] as usize) < nr =>
                {
                    let rel = i16::from_le_bytes([code[pc + 2], code[pc + 3]]) as isize;
                    jumps.push((pc, rel));
                    true
                }
                OP_JTRUE8 | OP_JFALSE8 | OP_JNULLISH8 | OP_JNOT_NULLISH8
                    if (code[pc + 1] as usize) < nr =>
                {
                    jumps.push((pc, (code[pc + 2] as i8) as isize));
                    true
                }
                OP_JLESS8
                | OP_JLESS_N8
                | OP_JLE_N8
                | OP_JSTRICT_EQ8
                | OP_JSTRICT_NEQ8
                | OP_INC_AND_JLESS_N8
                    if (code[pc + 1] as usize) < nr && (code[pc + 2] as usize) < nr =>
                {
                    jumps.push((pc, (code[pc + 3] as i8) as isize));
                    true
                }
                OP_JSTRICT_EQ_I8_8 | OP_JSTRICT_NEQ_I8_8 if (code[pc + 1] as usize) < nr => {
                    jumps.push((pc, (code[pc + 3] as i8) as isize));
                    true
                }
                OP_NEW_CLOSURE if (code[pc + 1] as usize) < nr => {
                    let target_fn = u16::from_le_bytes([code[pc + 2], code[pc + 3]]) as u32;
                    if let Some(target_upvals) = module.function_num_upvalues(target_fn)
                        && (code[pc + 4] as u16) >= target_upvals
                    {
                        if target_upvals > 0 {
                            closure_targets.push(target_fn);
                        }
                        true
                    } else {
                        false
                    }
                }
                OP_NEW_CLOSURE8 if (code[pc + 1] as usize) < nr => {
                    let target_fn = code[pc + 2] as u32;
                    if let Some(target_upvals) = module.function_num_upvalues(target_fn)
                        && (code[pc + 3] as u16) >= target_upvals
                    {
                        if target_upvals > 0 {
                            closure_targets.push(target_fn);
                        }
                        true
                    } else {
                        false
                    }
                }
                OP_NEW_CLOSURE0 | OP_NEW_CLOSURE0_8 if (code[pc + 1] as usize) < nr => {
                    let target_fn = if b == OP_NEW_CLOSURE0 {
                        u16::from_le_bytes([code[pc + 2], code[pc + 3]]) as u32
                    } else {
                        code[pc + 2] as u32
                    };
                    module.function_num_upvalues(target_fn) == Some(0)
                }
                OP_NEW_CLOSURE1 | OP_NEW_CLOSURE1_8 if (code[pc + 1] as usize) < nr => {
                    let (target_fn, uv_reg) = if b == OP_NEW_CLOSURE1 {
                        (
                            u16::from_le_bytes([code[pc + 2], code[pc + 3]]) as u32,
                            code[pc + 4] as usize,
                        )
                    } else {
                        (code[pc + 2] as u32, code[pc + 3] as usize)
                    };
                    if uv_reg < nr
                        && let Some(target_upvals) = module.function_num_upvalues(target_fn)
                        && target_upvals <= 1
                    {
                        if target_upvals > 0 {
                            closure_targets.push(target_fn);
                        }
                        true
                    } else {
                        false
                    }
                }
                OP_DEFINE_OWN => {
                    let flags = code[pc + 4];
                    (code[pc + 1] as usize) < nr
                        && (code[pc + 2] as usize) < nr
                        && (code[pc + 3] as usize) < nr
                        && flags < DEFINE_FLAGS_END
                        && (flags & DEFINE_KIND_MASK) != 3
                }
                OP_CALL | OP_CONSTRUCT
                    if (code[pc + 1] as usize) < nr
                        && check_call_window(code[pc + 2], code[pc + 3], nr) =>
                {
                    true
                }
                OP_GET_UPVALS => {
                    let dst = code[pc + 1] as usize;
                    let start = code[pc + 2] as usize;
                    let count = code[pc + 3] as usize;
                    dst < nr
                        && count != 0
                        && dst + count <= nr
                        && start + count <= 255
                        && start + count <= meta.num_upvalues as usize
                }
                _ => false,
            };
            if handled {
                needs_type_flags |= fs.flags;
                last_flags = fs.flags;
                pc += len;
                continue;
            }
        }
        let step = verify_specs::verify_one_inst_slow(
            module,
            func_id,
            &meta,
            nr,
            code,
            pc,
            jumps,
            closure_targets,
            &mut needs_type_flags,
            &mut has_cap_resolve,
        )?;
        last_flags = fs.flags;
        pc += step;
    }

    // Check function ends in a terminating instruction so dispatch cannot fall off end.
    if (last_flags & verify_specs::F1_TERMINATOR) == 0 {
        return Err(VerifyError::new(
            "func.fallthrough",
            format!("fn {func_id} falls off end without terminator"),
        ));
    }

    let needs_type_analysis = (needs_type_flags & verify_specs::F1_NEEDS_TYPES) != 0;
    let has_put_own_by_slot = (needs_type_flags & verify_specs::F1_PUT_OWN_BY_SLOT) != 0;
    let has_jumps = !scratch.jumps.is_empty();
    // Always consult the module's exc directory directly when the module contains any
    // exception handlers: runtime unwinding ignores the per-function `has_exc` flag bit,
    // so Stage 2 must not skip handler validation when a crafted module clears that bit.
    if module.header.num_exc != 0 {
        let decoded_ok = if let Some(cursor) = exc_cursor {
            cursor.decode_desc_into(func_id, &mut scratch.raw_handlers)
        } else {
            module.function_handlers_into(func_id, &mut scratch.raw_handlers)
        };
        decoded_ok.ok_or_else(|| VerifyError::new("func.exc", "missing handler"))?;
    }
    let has_exc = !scratch.raw_handlers.is_empty();
    if has_jumps || has_exc {
        scratch
            .boundaries
            .build_from_pcs(code.len(), &scratch.inst_pcs);
    }

    // Fast path: when Pass 4 type analysis is not needed, validate jump targets and exception
    // handlers in place using scratch buffers without cloning `DecodedFunction`.
    if !needs_type_analysis {
        if has_jumps {
            validate_jumps(func_id, code.len(), &scratch.jumps, &scratch.boundaries, |_| {})?;
        }
        if has_exc {
            validate_handlers(
                &scratch.raw_handlers,
                code.len(),
                nr,
                &scratch.boundaries,
                |_, _, _, _| {},
            )?;
        }
        return Ok(StructureMeta {
            num_regs: nr,
            num_upvalues: meta.num_upvalues,
            needs_type_analysis: false,
            has_put_own_by_slot: false,
            has_cap_resolve: false,
            has_jumps: false,
            num_leaders: 0,
            single_block: true,
            code_off: meta.code_off,
            code_len: meta.code_len,
            package_str: meta.package_str,
        });
    }

    let single_block = !has_jumps && !has_exc;
    let leader_id = &mut scratch.leader_id;
    if !single_block {
        leader_id.resize(scratch.inst_pcs.len(), u32::MAX);
    }
    let mut num_leaders = 0usize;
    let mut mark_leader = |idx: usize| {
        if leader_id[idx] == u32::MAX {
            leader_id[idx] = num_leaders as u32;
            num_leaders += 1;
        }
    };
    if !single_block && !scratch.inst_pcs.is_empty() {
        mark_leader(0);
    }

    // Pass 2: verify every jump target lands on an instruction boundary.
    if has_jumps {
        validate_jumps(
            func_id,
            code.len(),
            &scratch.jumps,
            &scratch.boundaries,
            |target_idx| {
                mark_leader(target_idx);
            },
        )?;
    }

    // Pass 3: verify exception handlers.
    let handlers = &mut scratch.handlers;
    if has_exc {
        handlers.reserve(scratch.raw_handlers.len());
        validate_handlers(
            &scratch.raw_handlers,
            code.len(),
            nr,
            &scratch.boundaries,
            |s, e, hidx, exc_reg| {
                mark_leader(hidx);
                handlers.push((s, e, hidx, exc_reg));
            },
        )?;
    }

    Ok(StructureMeta {
        num_regs: nr,
        num_upvalues: meta.num_upvalues,
        needs_type_analysis: true,
        has_put_own_by_slot,
        has_cap_resolve,
        has_jumps,
        num_leaders,
        single_block,
        code_off: meta.code_off,
        code_len: meta.code_len,
        package_str: meta.package_str,
    })
}

#[path = "verify_specs.rs"]
mod verify_specs;

#[path = "verify_module.rs"]
mod verify_module;
pub use verify_module::verify_module_all;

#[path = "verify_types.rs"]
mod verify_types;

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
