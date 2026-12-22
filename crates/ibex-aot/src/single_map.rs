//! @ref LLP 0037.000#76 — a singleton projection keeps the actual result array.
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use crate::{IcFeedbackKind, PreparedModule};
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Unknown,
    Input,
    Output,
    True,
    False,
    Zero,
    One,
    Row,
    Field,
}

// Follow only the path proved by a dense singleton and IsFastArray.
// Tracking values through every write also rejects destructive aliases.
// Nothing on this path can take a backedge or call a user callback.
fn projection(f: &FuncAnalysis) -> Option<u8> {
    use Value::*;
    if f.meta.num_params != 1
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || !f.handlers.is_empty()
        || !f.has_loops
        || f.insts.len() > 64
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let mut values = [Unknown; 256];
    values[0] = Input;
    let mut guarded = false;
    let mut allocated = false;
    let mut field = None;
    let mut pushed = false;
    let mut i = 0;
    while let Some(inst) = f.insts.get(i) {
        let get = |r: u8| values[r as usize];
        let mut jump = None;
        match inst.op {
            Mov { dst, src } => values[dst as usize] = get(src),
            LoadZero(dst) => values[dst as usize] = Zero,
            LoadTrue(dst) => values[dst as usize] = True,
            LoadFalse(dst) => values[dst as usize] = False,
            CallBuiltin {
                dst,
                bid: 408,
                base,
                argc: 2,
            } if !guarded && get(base) == Input && get(base.checked_add(1)?) == True => {
                guarded = true;
                values[dst as usize] = True;
            }
            GetLength { dst, obj } if guarded && get(obj) == Input => values[dst as usize] = One,
            NewArray { dst, cap: 0 } if guarded && !allocated => {
                allocated = true;
                values[dst as usize] = Output;
            }
            In { dst, obj, key } if guarded && get(obj) == Input && get(key) == Zero => {
                values[dst as usize] = True;
            }
            GetByVal { dst, obj, key } if guarded && get(obj) == Input && get(key) == Zero => {
                values[dst as usize] = Row;
            }
            GetById { dst, obj, ic, .. } if get(obj) == Row && field.is_none() => {
                values[dst as usize] = Field;
                field = Some(ic);
            }
            ArrayPush { arr, val } if !pushed && get(arr) == Output && get(val) == Field => {
                pushed = true;
            }
            IncAndJLessN { ra, rb, .. } if get(ra) == Zero && get(rb) == One => {
                values[ra as usize] = One;
            }
            JLessN { a, b, target } if get(a) == Zero && get(b) == One => jump = Some(target),
            JFalse { cond, target } | JTrue { cond, target } => match get(cond) {
                True | False => {
                    if (get(cond) == True) == matches!(inst.op, JTrue { .. }) {
                        jump = Some(target);
                    }
                }
                _ => return None,
            },
            Jmp { target } | Jmp32 { target } => jump = Some(target),
            Ret(r) if pushed && get(r) == Output => return field,
            _ => return None,
        }
        i = match jump {
            None => i + 1,
            Some(pc) if pc > inst.pc => *f.pc_to_idx.get(&pc)?,
            _ => return None,
        };
    }
    None
}

// The ordinary NewArray(0) reserves four doubles. ArrayPush may allocate
// a second backing store on a nonnumeric first push. Keep both allocations,
// even the discarded storage, to preserve collection boundaries.
const HELPER: &str = r#"
#ifndef IBEX_AOT_SINGLE_MAP
#define IBEX_AOT_SINGLE_MAP
IBEX_ALWAYS_INLINE int ibex_aot_single_map(VmState *vm, CallFrame *fp, uint64_t cv,
    uint64_t input, uint32_t id, uint32_t ic, uint64_t *out) {
    if ((cv & PTAG_MASK) != PTAG_OBJECT || (input & PTAG_MASK) != PTAG_OBJECT ||
        vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH || fp + 1 >= vm->frames_end ||
        vm->fast_array_valid_epoch != vm->proto_epoch) return 0;
    uint8_t *cage = vm->cage_base;
    const uint8_t *cl = cage + (uint32_t)cv;
    const FuncExecMeta *f = vm->funcs + id;
    if (*cl != CELL_CLOSURE || rd_u32(cl + OFF_HDR_EXTRA) != id ||
        rd_u32(cl + OFF_CL_MOD_ID) != vm->cur_module_id || !f->code ||
        vm->reg_stack_end - (fp->regs + fp->num_regs) < f->num_regs) return 0;
    const uint8_t *a = cage + (uint32_t)input;
    uint32_t meta = rd_u32(a);
    if ((meta & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || meta >> 16 != 1u ||
        rd_u32(a + OFF_HDR_EXTRA) != 1u || rd_u32(a + OFF_ARR_PROTO) != vm->array_proto ||
        rd_u32(a + OFF_ARR_PROPS)) return 0;
    uint32_t st = rd_u32(a + OFF_ARR_STORAGE);
    if (!st || cage[st] != CELL_SV_ARRAY || !rd_u32(cage + st + OFF_SVA_LEN)) return 0;
    uint32_t row = rd_u32(cage + st + OFF_SVA_SLOTS);
    uint64_t value;
    if (!row || (row & STAG_MASK) != STAG_OBJECT || cage[row] != CELL_OBJECT ||
        !rd_u32(cage + row + OFF_HDR_EXTRA) ||
        !inline_pic_get_own_props(cage, row, f->ics + ic, &value)) return 0;
    uint32_t mark = vm->nursery_ptr;
    if ((uint64_t)mark + SIZE_ARRAY_CELL + 48u + 32u > vm->nursery_end ||
        !ibex_aot_try_new_array(vm, cage, 4u, out)) return 0;
    if (!ibex_aot_try_array_push(vm, cage, *out, value)) {
        vm->nursery_ptr = mark;
        return 0;
    }
    return 1;
}
#endif
"#;

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    module: &PreparedModule<'_>,
    index: usize,
) -> Option<usize> {
    let f = ctx.fa;
    let call = &f.insts[index];
    let Call1 { dst, callee, a0 } = call.op else {
        return None;
    };
    let next = f.insts.get(index + 1)?.pc;
    if ctx.frame_backed || f.start != Start::Entry {
        return None;
    }
    let feedback = ctx.feedback?;
    let &(id, hits) = feedback
        .mono_calls
        .get(&(f.fn_id, (call.pc + call.len - 1) as u32))?;
    if hits == 0 || !module.compiled_fns.contains(&id) {
        return None;
    }
    let ic = projection(module.analyses.get(id as usize)?.as_ref()?)?;
    if !matches!(
        feedback.ic_kind(id, ic)?,
        IcFeedbackKind::MonoOwnInline | IcFeedbackKind::MonoOwnOverflow
    ) {
        return None;
    }
    if !helpers.contains("#define IBEX_AOT_SINGLE_MAP") {
        helpers.push_str(HELPER);
    }
    let prefix = ctx.prefix;
    writeln!(
        out,
        "    {{ uint64_t result;
    if (budget > 1u && vm->funcs[{id}u].aot_fn == {prefix}_fn_{id} &&
        ibex_aot_single_map(vm, fp, r{callee}, r{a0}, {id}u, {ic}u, &result)) {{
        r{dst} = result; --budget;"
    )
    .unwrap();
    ctx.reset_after_region(out);
    writeln!(out, "        goto literal_end_{next};\n    }} }}").unwrap();
    Some(index + 1)
}
