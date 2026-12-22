//! @ref LLP 0037.000#18 — predict a verified leaf at an ordinary call.
//! Keep the Call itself, including its operands, roots and continuation on a miss.
use super::*;

#[cfg(feature = "jit")]
pub(crate) type Leaf = NumBinOp;

#[cfg(not(feature = "jit"))]
#[derive(Clone, Copy, Debug)]
pub(crate) enum Leaf {
    Arithmetic(NumBinOp),
    Fields(Fields),
    Stores(Stores),
}

/// @ref LLP 0037.000#25 — read one or two fields of the first argument,
/// then combine the numeric result with the second argument in source order.
#[cfg(not(feature = "jit"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fields {
    pub first: crate::regions::Field,
    pub second: Option<(crate::regions::Field, NumBinOp)>,
    pub finish: NumBinOp,
}

/// @ref LLP 0037.000#26 — one indexed assignment and optionally the
/// reverse assignment unless the value equals a constant.
#[cfg(not(feature = "jit"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stores {
    pub ic: u8,
    pub skip_reverse: Option<i8>,
    pub inferred: bool,
}

#[cfg(not(feature = "jit"))]
fn stores(code: &[ibex_bc::decode::DecodedInst], ics: u16) -> Option<Stores> {
    use DecodedOp::*;
    let [load, read, first, tail @ .., ret] = code else {
        return None;
    };
    let LoadThis(receiver) = load.op else {
        return None;
    };
    let GetById { obj, dst, ic, atom } = read.op else {
        return None;
    };
    if receiver < 2
        || dst < 2
        || obj != receiver
        || u16::from(ic) >= ics
        || first.op
            != (PutByVal {
                obj: dst,
                key: 0,
                val: 1,
            })
        || ret.op != RetUndef
    {
        return None;
    }
    let skip_reverse = match tail {
        [] => None,
        [branch, next, second] => {
            let JStrictEqI8 { a: 1, imm, target } = branch.op else {
                return None;
            };
            let GetById {
                obj,
                dst: other,
                ic: other_ic,
                atom: key,
            } = next.op
            else {
                return None;
            };
            if target != ret.pc
                || dst == receiver
                || obj != receiver
                || atom != key
                || u16::from(other_ic) >= ics
                || other < 2
                || second.op
                    != (PutByVal {
                        obj: other,
                        key: 1,
                        val: 0,
                    })
            {
                return None;
            }
            Some(imm)
        }
        _ => return None,
    };
    Some(Stores {
        ic,
        skip_reverse,
        inferred: false,
    })
}

impl HirFunction {
    /// Bytecode call PC and predicted function for each guarded call.
    pub fn profiled_leaf_calls(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        // A later pass can replace a call, e.g. repeated square recognition.
        self.leaf_calls.iter().filter_map(|&(v, id, _)| {
            let inst = self.inst(v);
            (!inst.dead && matches!(inst.op, HirOp::Call { .. } | HirOp::CallProp { .. }))
                .then_some((inst.bc_pc, id))
        })
    }
}

#[cfg(not(feature = "jit"))]
pub(crate) fn profile_leaf_calls(
    hir: &mut HirFunction,
    view: &ModuleView<'_>,
    snap: &FeedbackSnapshot,
    despec_pcs: &[u32],
) {
    if snap.live_realm
        || (!snap.profile_calls.is_empty() && snap.fn_id != hir.fn_id)
        || hir.has_exc_handlers
        || hir.entry_bc_pc != 0
        || std::env::var_os("IBEX_AOT_NO_ARM_PROFILE_CALLS").is_some()
    {
        return;
    }
    let Some(code) = view
        .function_meta(hir.fn_id)
        .and_then(|meta| view.function_code(&meta))
    else {
        return;
    };
    let calls = std::env::var("IBEX_AOT_ARM_STORE_CALLS");
    let store_calls = calls.as_deref() == Ok("1");
    let inferred = if calls.as_deref() == Ok("0") {
        Vec::new()
    } else {
        repeated_methods(hir, view)
    };
    if snap.profile_calls.is_empty() && inferred.is_empty() {
        return;
    }

    if (!inferred.is_empty() || store_calls)
        && !decode_all(code).is_ok_and(|ins| ibex_bc::decode::distinct_inline_caches(code, &ins))
    {
        return;
    }

    // Bound both added native code and the number of verifications from untrusted hints.
    let candidates = hir.insts.iter().filter_map(|inst| {
        let (args, bc_pc, post_pc, deopt, dst_bc_reg) = match inst.op {
            HirOp::Call {
                ref args,
                bc_pc,
                post_pc,
                deopt,
                dst_bc_reg,
                ..
            }
            | HirOp::CallProp {
                ref args,
                bc_pc,
                post_pc,
                deopt,
                dst_bc_reg,
                ..
            } => (args, bc_pc, post_pc, deopt, dst_bc_reg),
            _ => return None,
        };
        let (id, predict) = if let Some(&(_, id)) = inferred.iter().find(|&&(v, _)| v == inst.val) {
            if let Some(&observed) = snap.profile_calls.get(&post_pc) {
                if observed != id {
                    return None;
                }
                (id, !store_calls)
            } else {
                (id, true)
            }
        } else {
            (*snap.profile_calls.get(&post_pc)?, false)
        };
        if inst.dead
            || args.len() != 2
            || despec_pcs.contains(&bc_pc)
            || id == hir.fn_id
            || id >= view.header.num_functions
            || hir.deopts[deopt as usize].bc_pc != bc_pc
        {
            return None;
        }
        let call = ibex_bc::decode::decode_inst(code, bc_pc as usize).ok()?;
        if call.pc + call.len != post_pc as usize {
            return None;
        }
        let method = match call.op {
            DecodedOp::Call2 { dst, .. } if dst == dst_bc_reg => false,
            DecodedOp::CallProp2 { dst, .. } | DecodedOp::CallThis2 { dst, .. }
                if (store_calls || predict) && dst == dst_bc_reg =>
            {
                true
            }
            _ => return None,
        };
        Some((inst.val, id, method, predict))
    });
    for (val, id, method, predict) in candidates.take(8) {
        if let Some((mut op, regs)) = verified_leaf(view, id, method) {
            if let Leaf::Stores(s) = &mut op {
                s.inferred = predict;
            }
            hir.leaf_calls.push((val, id, op));
            hir.type_frames.push((id, regs));
        }
    }
}

#[cfg(not(feature = "jit"))]
fn verified_leaf(view: &ModuleView<'_>, id: u32, method: bool) -> Option<(Leaf, u16)> {
    let fields = matches!(
        std::env::var("IBEX_AOT_ARM_FIELD_CALLS").as_deref(),
        Ok("1" | "run" | "resume")
    );
    let meta = view.function_meta(id)?;
    let method_flags =
        ibex_bc::format::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::format::FUNC_FLAG_NO_PROTOTYPE;
    let allowed = if method { method_flags } else { 0 };
    if meta.flags & !allowed != 0
        || meta.exc_count != 0
        // A method can capture a home object. The entire accepted body
        // is checked below and cannot read or write an upvalue.
        || (!method && meta.num_upvalues != 0)
        || meta.num_params != 2
        || !(2..=32).contains(&meta.num_regs)
        || id
            .checked_mul(crate::abi::SIZE_FUNC_EXEC_META as u32)
            .is_none()
        || meta.code_len
            > if method {
                32
            } else if fields {
                24
            } else {
                8
            }
    {
        return None;
    }
    let raw = view.function_code(&meta)?;
    let code = decode_all(raw).ok()?;
    if method && !ibex_bc::decode::distinct_inline_caches(raw, &code) {
        return None;
    }
    let op = match code.as_slice() {
        _ if method => Leaf::Stores(stores(&code, meta.num_ics)?),
        [bin, ret] => {
            let (dst, op) = binary(&bin.op, 0, 1)?;
            if ret.op != DecodedOp::Ret(dst) {
                return None;
            }
            Leaf::Arithmetic(op)
        }
        _ if fields => Leaf::Fields(field_expression(&code, meta.num_ics)?),
        _ => return None,
    };
    ibex_bc::verify_function(view, id).ok()?;
    Some((op, meta.num_regs))
}

#[cfg(not(feature = "jit"))]
fn binary(op: &DecodedOp, lhs: u8, rhs: u8) -> Option<(u8, NumBinOp)> {
    let (dst, a, b, kind) = match *op {
        DecodedOp::Add { dst, a, b } => (dst, a, b, NumBinOp::Add),
        DecodedOp::Sub { dst, a, b } => (dst, a, b, NumBinOp::Sub),
        DecodedOp::Mul { dst, a, b } => (dst, a, b, NumBinOp::Mul),
        DecodedOp::Div { dst, a, b } => (dst, a, b, NumBinOp::Div),
        _ => return None,
    };
    (a == lhs && b == rhs).then_some((dst, kind))
}

#[cfg(not(feature = "jit"))]
fn field_expression(code: &[ibex_bc::decode::DecodedInst], ics: u16) -> Option<Fields> {
    use crate::regions::Field;
    let read = |inst: &ibex_bc::decode::DecodedInst| {
        let DecodedOp::GetById {
            dst,
            obj: 0,
            atom,
            ic,
        } = inst.op
        else {
            return None;
        };
        (dst > 1 && u16::from(ic) < ics).then_some((
            dst,
            Field {
                receiver: 0,
                atom,
                ic,
                pc: inst.pc as u32,
            },
        ))
    };
    let [first, middle @ .., last, ret] = code else {
        return None;
    };
    let (x, first) = read(first)?;
    let (left, second) = match middle {
        [] => (x, None),
        [next, op] => {
            let (y, field) = read(next)?;
            // Neither a clobbered operand nor a reused IC for a different
            // key can support this expression, even in verified bytecode.
            if x == y || (first.ic == field.ic && first.atom != field.atom) {
                return None;
            }
            let (dst, kind) = binary(&op.op, x, y)?;
            if dst == 1 {
                return None;
            }
            (dst, Some((field, kind)))
        }
        _ => return None,
    };
    let (dst, finish) = binary(&last.op, left, 1)?;
    (ret.op == DecodedOp::Ret(dst)).then_some(Fields {
        first,
        second,
        finish,
    })
}

#[cfg(feature = "jit")]
impl HirFunction {
    pub fn profiled_field_resume(
        &self,
        _: &ibex_bc::ModuleView<'_>,
        _: &crate::lir::LirFunction,
    ) -> Option<(ibex_vm::abi::AotEditRow, u32)> {
        None
    }

    pub fn profiled_leaf_regions(&self, _: &crate::lir::LirFunction) -> Vec<(u32, &'static str)> {
        Vec::new()
    }
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn fields_require_exact_dataflow_and_distinct_keys_per_cache() {
    use ibex_compile::{CompileOptions, compile_source};
    let expression = |body: &str| {
        let bytes = compile_source(
            &format!("function leaf(o,i){{{body}}}"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let meta = view.function_meta(1).unwrap();
        let code = decode_all(view.function_code(&meta).unwrap()).unwrap();
        (code, meta.num_ics)
    };
    for body in [
        "return o.x+i",
        "return o.x+o.y+i",
        "return (o.x-o.y)*i",
        "return (o.x*o.y)/i",
    ] {
        let (code, ics) = expression(body);
        assert!(field_expression(&code, ics).is_some(), "{body}");
        assert!(field_expression(&code, 0).is_none());
    }
    for body in [
        "return i-o.x",
        "return o.x+i.y+i",
        "return o.x%i",
        "o.z=i;return o.x+i",
        "return o.x+(o.y+i)",
        "return (o.x+o.y)+o.x",
    ] {
        let (code, ics) = expression(body);
        assert!(field_expression(&code, ics).is_none(), "{body}");
    }
    let (mut code, ics) = expression("return o.x+o.y+i");
    let DecodedOp::GetById {
        ic: first_ic,
        dst: first_dst,
        ..
    } = code[0].op
    else {
        panic!()
    };
    let DecodedOp::GetById { ref mut ic, .. } = code[1].op else {
        panic!()
    };
    *ic = first_ic;
    assert!(field_expression(&code, ics).is_none());
    let (mut code, ics) = expression("return o.x+o.y+i");
    let DecodedOp::GetById { ref mut dst, .. } = code[1].op else {
        panic!()
    };
    *dst = first_dst;
    let DecodedOp::Add { ref mut b, .. } = code[2].op else {
        panic!()
    };
    *b = first_dst;
    assert!(field_expression(&code, ics).is_none());
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn indexed_method_requires_the_entire_effect_sequence() {
    use ibex_compile::{CompileOptions, compile_source};
    let decode = |body: &str| {
        let bytes = compile_source(
            &format!("function edit(a,b){{{body}}}"),
            &CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let meta = view.function_meta(1).unwrap();
        let code = decode_all(view.function_code(&meta).unwrap()).unwrap();
        (code, meta.num_ics)
    };
    for (src, skip) in [
        ("this.buffer[a]=b", None),
        ("this.buffer[a]=b;if(b!==-1)this.buffer[b]=a", Some(-1)),
        ("this.words[a]=b;if(b!==3)this.words[b]=a", Some(3)),
    ] {
        let (code, ics) = decode(src);
        assert_eq!(stores(&code, ics).unwrap().skip_reverse, skip);
        assert!(stores(&code, 0).is_none());
    }
    for src in [
        "this.buffer[a]=b;return a",
        "this.buffer[a]=b;if(b!==-1)this.other[b]=a",
        "this.buffer[a]=b;if(a!==-1)this.buffer[b]=a",
        "this.buffer[a]=b;if(b!==-1)this.buffer[b]=b",
        "this.buffer[a]=b;this.notify()",
        "this.buffer[b]=a",
    ] {
        let (code, ics) = decode(src);
        assert!(stores(&code, ics).is_none(), "{src}");
    }
    let (mut code, ics) = decode("this.buffer[a]=b;if(b!==-1)this.buffer[b]=a");
    let DecodedOp::JStrictEqI8 { ref mut target, .. } = code[3].op else {
        panic!()
    };
    *target = 0;
    assert!(stores(&code, ics).is_none());
}

// @ref LLP 0037.000#53 — require repeated calls before paying for static
// method speculation. Names rank candidates. Only the live identity check
// and the verified method body can authorize the actual write.
#[cfg(not(feature = "jit"))]
fn repeated_methods(hir: &HirFunction, view: &ModuleView<'_>) -> Vec<(ValId, u32)> {
    let mut out = Vec::new();
    for block in &hir.blocks {
        let mut methods = Vec::new();
        for id in &block.insts {
            let i = &hir.insts[id.0 as usize];
            if i.dead {
                continue;
            }
            let (obj, atom) = match i.op {
                HirOp::CallProp {
                    obj,
                    atom,
                    ref args,
                    ..
                } if args.len() == 2 => (obj, atom),
                HirOp::Call {
                    callee,
                    this_val,
                    ref args,
                    ..
                } if args.len() == 2 => {
                    let HirOp::GetById { obj, atom, .. } = hir.inst(callee).op else {
                        continue;
                    };
                    if obj != this_val {
                        continue;
                    }
                    (obj, atom)
                }
                _ => continue,
            };
            methods.push((obj, atom, i.val));
            if methods.len() > 32 {
                break;
            }
        }
        for &(obj, atom, _) in &methods {
            let mut sites = methods.iter().filter(|&&(o, a, _)| o == obj && a == atom);
            if sites.nth(2).is_none() {
                continue;
            }
            let mut ids = (0..view.header.num_functions).filter(|&id| {
                view.function_meta(id).is_some_and(|m| {
                    m.name_str == u32::from(atom) && m.num_params == 2 && m.code_len <= 32
                })
            });
            if let Some(id) = ids.next()
                && ids.next().is_none()
            {
                out.extend(
                    methods
                        .iter()
                        .filter(|&&(o, a, _)| o == obj && a == atom)
                        .map(|&(_, _, v)| (v, id)),
                );
            }
            return out;
        }
    }
    out
}
