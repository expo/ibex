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
use std::collections::{HashMap, VecDeque};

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

/// Fast deterministic bijective hasher for dense `u32` function indices (`0..num_functions`).
#[derive(Default, Clone)]
struct FxU32Hasher(u64);

impl core::hash::Hasher for FxU32Hasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ (b as u64)).wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline(always)]
    fn write_u32(&mut self, v: u32) {
        let x = (v as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = x ^ (x >> 32);
    }
}

type FxU32BuildHasher = core::hash::BuildHasherDefault<FxU32Hasher>;
type FxU32Map<V> = HashMap<u32, V, FxU32BuildHasher>;

/// Per-module memoization cache for converged child `UpvalDemands` across repeated
/// `verify_function_cached` calls on the same immutable `.ibc` module.
///
/// @ref LLP 0007.012#23-per-module-upvaldemands-cache--sparse-bitset-dataflow-verifyrs-modules_rtrs — per-module UpvalDemands cache & sparse RegState
#[derive(Debug, Default, Clone)]
pub struct VerifyCache {
    demands: FxU32Map<CachedDemands>,
}

#[derive(Debug, Clone, Copy)]
struct CachedDemands {
    demands: UpvalDemands,
    verified_child: bool,
}

impl VerifyCache {
    pub fn new(_num_functions: usize) -> Self {
        Self {
            demands: FxU32Map::default(),
        }
    }

    /// True for a child already checked in full during demand inference.
    /// Only valid for functions of the immutable module owning this cache.
    #[inline]
    pub fn verified_child(&self, fn_id: u32) -> bool {
        self.demands.get(&fn_id).is_some_and(|e| e.verified_child)
    }

    #[inline]
    fn get(&self, fn_id: u32) -> Option<UpvalDemands> {
        self.demands.get(&fn_id).map(|e| e.demands)
    }

    #[inline]
    fn set(&mut self, fn_id: u32, demands: UpvalDemands, verified_child: bool) {
        self.demands
            .insert(fn_id, CachedDemands { demands, verified_child });
    }
}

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

    fn reset(&mut self, byte_len: usize) {
        let blocks = byte_len.div_ceil(64);
        self.0.clear();
        self.0.resize(blocks, BoundaryBlock::default());
    }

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

// @ref LLP 0007.012#2.3 — Both passes need the opcode and length.
// Pass 1 checks a prefix of consecutive register bytes, then the remaining
// operands in wire order. Opcode-specific checks still see every immediate.
const SPEC_NEEDS_TYPES: u8 = 1;
const SPEC_EXTRA_CHECK: u8 = 2;

#[derive(Clone, Copy)]
struct VerifySpec {
    op: Opcode,
    byte_len: u8,
    registers: u8,
    count: u8,
    flags: u8,
    checks: [(OperandKind, u8); 2],
}

static VERIFY_SPECS: [Option<VerifySpec>; 256] = {
    let mut plans = [None; 256];
    let mut i = 0;
    while i < plans.len() {
        let byte = i as u8;
        i += 1;
        let Some(spec) = crate::spec::spec_for_byte(byte) else {
            continue;
        };
        let mut flags = 0u8;
        if matches!(
            spec.op,
            Opcode::PutOwnBySlot
                | Opcode::NewCell
                | Opcode::LoadCell
                | Opcode::StoreCell
                | Opcode::GetUpval
                | Opcode::GetUpvals
                | Opcode::NewClosure
                | Opcode::NewClosure8
                | Opcode::NewClosure1
                | Opcode::NewClosure1_8
                | Opcode::SetClosureUpval
        ) {
            flags |= SPEC_NEEDS_TYPES;
        }
        if matches!(
            spec.op,
            Opcode::GetUpvals
                | Opcode::JTypeOf
                | Opcode::JTypeOf8
                | Opcode::ThrowError
                | Opcode::ThrowError8
                | Opcode::IterClose
                | Opcode::DefineOwn
                | Opcode::CallBuiltin
        ) {
            flags |= SPEC_EXTRA_CHECK;
        }
        let mut plan = VerifySpec {
            op: spec.op,
            byte_len: spec.byte_len,
            registers: 0,
            count: 0,
            flags,
            checks: [(OperandKind::U8, 0); 2],
        };
        let mut j = 0;
        while j < spec.operands.len() {
            let operand = &spec.operands[j];
            if j == plan.registers as usize && operand.kind.is_single_reg() {
                assert!(operand.byte_offset as usize == j + 1 && operand.kind.byte_width() == 1);
                plan.registers += 1;
            } else if !matches!(
                operand.kind,
                OperandKind::U8
                    | OperandKind::U16
                    | OperandKind::I8
                    | OperandKind::I16
                    | OperandKind::I32
            ) {
                let k = plan.count as usize;
                assert!(k < plan.checks.len(), "Increase VerifySpec check capacity");
                plan.checks[k] = (operand.kind, operand.byte_offset);
                plan.count += 1;
            }
            j += 1;
        }
        plans[byte as usize] = Some(plan);
    }
    plans
};

#[inline]
fn verify_spec(byte: u8) -> Option<&'static VerifySpec> {
    VERIFY_SPECS[byte as usize].as_ref()
}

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

    // Pass 1: record valid instruction boundaries and verify operands in reusable scratch.
    scratch.boundaries.reset(code.len());
    scratch.inst_pcs.clear();
    scratch.jumps.clear();
    scratch.closure_targets.clear();
    scratch.raw_handlers.clear();
    scratch.leader_id.clear();
    scratch.handlers.clear();
    let boundaries = &mut scratch.boundaries;
    let inst_pcs = &mut scratch.inst_pcs;
    let jumps = &mut scratch.jumps;
    let closure_targets = &mut scratch.closure_targets;
    let mut pc = 0usize;
    let mut last_op = Opcode::RetUndef;
    let mut needs_type_analysis = false;
    let nr = meta.num_regs as usize;

    let chk_reg = |r: u8, pc: usize| -> Result<(), VerifyError> {
        if check_reg_in_bounds(r, nr) { Ok(()) } else {
            Err(VerifyError::new("inst.reg", format!("fn {func_id} pc {pc}: reg r{r} >= num_regs {nr}")))
        }
    };

    while pc < code.len() {
        boundaries.insert(pc, inst_pcs.len() as u32);
        inst_pcs.push(pc as u32);
        let spec = verify_spec(code[pc]).ok_or_else(|| {
            VerifyError::new(
                "inst.opcode",
                format!("fn {func_id} pc {pc}: unknown opcode 0x{:02x}", code[pc]),
            )
        })?;
        let op = spec.op;
        let len = spec.byte_len as usize;
        if pc + len > code.len() {
            return Err(VerifyError::new(
                "inst.truncated",
                format!("fn {func_id} pc {pc}: {op:?} truncated"),
            ));
        }
        let ins = &code[pc..pc + len];
        // @ref LLP 0005.002#step-1--const-rust-isa-descriptor-table--unified-decodeencode-in-cratesibex-bc — spec-driven Pass 1 bounds checks
        match spec.registers {
            0 => {}
            1 => chk_reg(ins[1], pc)?,
            2 => {
                chk_reg(ins[1], pc)?;
                chk_reg(ins[2], pc)?;
            }
            3 => {
                chk_reg(ins[1], pc)?;
                chk_reg(ins[2], pc)?;
                chk_reg(ins[3], pc)?;
            }
            n => {
                for &r in &ins[1..1 + n as usize] {
                    chk_reg(r, pc)?;
                }
            }
        }
        for &(kind, offset) in &spec.checks[..spec.count as usize] {
            let off = offset as usize;
            match kind {
                OperandKind::RegDst
                | OperandKind::RegSrc
                | OperandKind::RegInOut
                | OperandKind::RegCell
                | OperandKind::RegClosure => {
                    chk_reg(ins[off], pc)?;
                }
                OperandKind::CallBase => {
                    // Call window uses base (callee), base+1 (this), base+2..base+2+argc (args)
                    if !check_call_window(ins[off], ins[off + 1], nr) {
                        return Err(VerifyError::new(
                            "inst.call_window",
                            format!("fn {func_id} pc {pc}: call window overflows num_regs {nr}"),
                        ));
                    }
                }
                OperandKind::BuiltinBase => {
                    if !check_builtin_window(ins[off], ins[off + 1], nr) {
                        return Err(VerifyError::new(
                            "inst.builtin_window",
                            "builtin args overflow",
                        ));
                    }
                }
                OperandKind::ConstU16 => {
                    if (rd_u16(ins, off) as u32) >= module.header.num_consts {
                        return Err(VerifyError::new("inst.const", "f64 const out of bounds"));
                    }
                }
                OperandKind::StrU8 => {
                    if (ins[off] as u32) >= module.header.num_strings {
                        return Err(VerifyError::new("inst.str", "string id out of bounds"));
                    }
                }
                OperandKind::StrU16 => {
                    if (rd_u16(ins, off) as u32) >= module.header.num_strings {
                        return Err(VerifyError::new("inst.str", "string id out of bounds"));
                    }
                }
                OperandKind::StrU32 => {
                    if rd_u32(ins, off) >= module.header.num_strings {
                        return Err(VerifyError::new("inst.str", "string id out of bounds"));
                    }
                }
                OperandKind::AtomU8 => {
                    if (ins[off] as u32) >= module.header.num_strings {
                        return Err(VerifyError::new("inst.atom", "property atom out of bounds"));
                    }
                }
                OperandKind::AtomU16 => {
                    if (rd_u16(ins, off) as u32) >= module.header.num_strings {
                        return Err(VerifyError::new("inst.atom", "property atom out of bounds"));
                    }
                }
                OperandKind::ObjTmplU8 => {
                    if (ins[off] as u32) >= module.header.num_obj_tmpls {
                        return Err(VerifyError::new(
                            "inst.obj_tmpl",
                            "obj template out of bounds",
                        ));
                    }
                }
                OperandKind::ObjTmplU16 => {
                    if (rd_u16(ins, off) as u32) >= module.header.num_obj_tmpls {
                        return Err(VerifyError::new(
                            "inst.obj_tmpl",
                            "obj template out of bounds",
                        ));
                    }
                }
                OperandKind::ArrTmplU8 => {
                    if (ins[off] as u32) >= module.header.num_arr_tmpls {
                        return Err(VerifyError::new(
                            "inst.arr_tmpl",
                            "arr template out of bounds",
                        ));
                    }
                }
                OperandKind::ArrTmplU16 => {
                    if (rd_u16(ins, off) as u32) >= module.header.num_arr_tmpls {
                        return Err(VerifyError::new(
                            "inst.arr_tmpl",
                            "arr template out of bounds",
                        ));
                    }
                }
                OperandKind::FuncU8 | OperandKind::FuncU16 => {
                    let target_fn = if kind == OperandKind::FuncU8 {
                        ins[off] as u32
                    } else {
                        rd_u16(ins, off) as u32
                    };
                    let target_upvals = module.function_num_upvalues(target_fn).ok_or_else(|| {
                        VerifyError::new("inst.fn", "closure function id out of bounds")
                    })?;
                    match op {
                        Opcode::NewClosure if (ins[off + 2] as u16) < target_upvals => {
                            return Err(VerifyError::new(
                                "inst.upval",
                                "NewClosure allocates fewer upvalues than target requires",
                            ));
                        }
                        Opcode::NewClosure8 if (ins[off + 1] as u16) < target_upvals => {
                            return Err(VerifyError::new(
                                "inst.upval",
                                "NewClosure8 allocates fewer upvalues than target requires",
                            ));
                        }
                        Opcode::NewClosure0 | Opcode::NewClosure0_8 if target_upvals > 0 => {
                            return Err(VerifyError::new(
                                "inst.upval",
                                "NewClosure0 target requires upvalues",
                            ));
                        }
                        Opcode::NewClosure1 | Opcode::NewClosure1_8 if target_upvals > 1 => {
                            return Err(VerifyError::new(
                                "inst.upval",
                                "NewClosure1 target requires more than 1 upvalue",
                            ));
                        }
                        _ => {}
                    }
                    if target_upvals > 0 {
                        closure_targets.push(target_fn);
                    }
                }
                OperandKind::IcU8 => {
                    if (ins[off] as u16) >= meta.num_ics {
                        return Err(VerifyError::new("inst.ic", "IC slot out of bounds"));
                    }
                }
                OperandKind::UpvalU8 => {
                    if (ins[off] as u16) >= meta.num_upvalues {
                        return Err(VerifyError::new(
                            "inst.upval",
                            "upvalue index out of bounds",
                        ));
                    }
                }
                OperandKind::Rel8 => {
                    let rel = (ins[off] as i8) as isize;
                    jumps.push((pc, rel));
                }
                OperandKind::Rel16 => {
                    let rel = i16::from_le_bytes([ins[off], ins[off + 1]]) as isize;
                    jumps.push((pc, rel));
                }
                OperandKind::Rel32 => {
                    let rel =
                        i32::from_le_bytes([ins[off], ins[off + 1], ins[off + 2], ins[off + 3]])
                            as isize;
                    jumps.push((pc, rel));
                }
                OperandKind::U8
                | OperandKind::I8
                | OperandKind::U16
                | OperandKind::I16
                | OperandKind::I32 => {}
            }
        }
        // @ref LLP 0007.011#23-sound-bytecode-verifier-fast-path--flat-dataflow-storage-cratesibex-bcsrcverifyrs — skip dataflow on pure leaf functions
        if (spec.flags & SPEC_NEEDS_TYPES) != 0 {
            needs_type_analysis = true;
        }
        // Extra immediate / range validation for fused opcodes and CallBuiltin allowlist.
        if (spec.flags & SPEC_EXTRA_CHECK) != 0 {
            match op {
                Opcode::GetUpvals => {
                    let dst = ins[1] as usize;
                    let start = ins[2] as usize;
                    let count = ins[3] as usize;
                    if count == 0 || dst + count > nr {
                        return Err(VerifyError::new(
                            "inst.reg",
                            format!("fn {func_id} pc {pc}: GetUpvals dst range overflows num_regs {nr}"),
                        ));
                    }
                    if start + count > 255 || start + count > meta.num_upvalues as usize {
                        return Err(VerifyError::new(
                            "inst.upval",
                            format!("fn {func_id} pc {pc}: GetUpvals overflows num_upvalues"),
                        ));
                    }
                }
                Opcode::JTypeOf | Opcode::JTypeOf8 => {
                    let tag = ins[2] & !TYPEOF_TAG_NEGATE;
                    if tag > TYPEOF_TAG_IS_OBJECT {
                        return Err(VerifyError::new(
                            "inst.imm",
                            format!("fn {func_id} pc {pc}: invalid JTypeOf tag {}", ins[2]),
                        ));
                    }
                }
                Opcode::ThrowError | Opcode::ThrowError8 => {
                    if ins[1] >= ERROR_KIND_COUNT {
                        return Err(VerifyError::new(
                            "inst.imm",
                            format!("fn {func_id} pc {pc}: invalid ThrowError kind {}", ins[1]),
                        ));
                    }
                }
                Opcode::IterClose => {
                    if ins[2] > 1 {
                        return Err(VerifyError::new(
                            "inst.imm",
                            format!("fn {func_id} pc {pc}: invalid IterClose flags {}", ins[2]),
                        ));
                    }
                }
                Opcode::DefineOwn => {
                    let flags = ins[4];
                    if flags >= DEFINE_FLAGS_END || (flags & DEFINE_KIND_MASK) == 3 {
                        return Err(VerifyError::new(
                            "inst.imm",
                            format!("fn {func_id} pc {pc}: invalid DefineOwn flags {flags}"),
                        ));
                    }
                }
                // @ref LLP 0015#6-phased-execution-plan — Pass-1 CallBuiltin (bid, argc) allowlist across all decoded instructions
                Opcode::CallBuiltin => {
                    let bid = rd_u16(ins, 2);
                    let argc = ins[5];
                    if !is_allowed_call_builtin(bid, argc) {
                        return Err(VerifyError::new(
                            "inst.forbidden_builtin",
                            format!("fn {func_id} pc {pc}: forbidden CallBuiltin id {bid} argc {argc}"),
                        ));
                    }
                    if bid == 405 {
                        needs_type_analysis = true;
                    }
                }
                _ => {}
            }
        }
        last_op = op;
        pc += len;
    }

    // Check function ends in a terminating instruction so dispatch cannot fall off end.
    if !last_op.is_terminator() {
        return Err(VerifyError::new(
            "func.fallthrough",
            format!("fn {func_id} falls off end without terminator"),
        ));
    }

    let has_jumps = !jumps.is_empty();
    // Always consult the module's exc directory directly when the module contains any
    // exception handlers: runtime unwinding ignores the per-function `has_exc` flag bit,
    // so Stage 2 must not skip handler validation when a crafted module clears that bit.
    if module.header.num_exc != 0 {
        module
            .function_handlers_into(func_id, &mut scratch.raw_handlers)
            .ok_or_else(|| VerifyError::new("func.exc", "missing handler"))?;
    }
    let has_exc = !scratch.raw_handlers.is_empty();

    // Fast path: when Pass 4 type analysis is not needed, validate jump targets and exception
    // handlers in place using scratch buffers without cloning `DecodedFunction`.
    if !needs_type_analysis {
        validate_jumps(func_id, code.len(), &scratch.jumps, &scratch.boundaries, |_| {})?;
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
    validate_jumps(
        func_id,
        code.len(),
        &scratch.jumps,
        &scratch.boundaries,
        |target_idx| {
            mark_leader(target_idx);
        },
    )?;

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
        has_jumps,
        num_leaders,
        single_block,
        code_off: meta.code_off,
        code_len: meta.code_len,
        package_str: meta.package_str,
    })
}


#[path = "verify_types.rs"]
mod verify_types;

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
