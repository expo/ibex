//! @ref LLP 0037.000#132 — every narrowing is checked against the live
//! payload. Decline before committing a destination or barrier.
use super::*;
use crate::pgo_feedback::{IcFeedbackKind as Kind, ValueFeedback as V};

pub(super) fn singleton(k: u16) -> bool {
    matches!(
        k,
        V::SMI | V::OBJECT | V::STRING | V::CELL | V::BOOL | V::UNDEFINED | V::NULL
    )
}

impl layout::Layout {
    pub(super) fn value_op(
        &self,
        ctx: &EmitCtx<'_>,
        flow: &Flow<'_>,
        i: usize,
        bound: bool,
        shadow: Option<usize>,
    ) -> Option<String> {
        let f = flow.body();
        let inst = &f.insts[i];
        let pgo = ctx.feedback?;
        let hints = pgo.values.get(&(f.fn_id, inst.pc as u32))?;
        let verify = u8::from(self.verify);
        let read = |dst, storage: String| {
            if self.facts.load {
                return Some(format!(
                    "if(!ib4_smi_load({storage},&n{dst},{verify},c)) MISS; v{dst}=ib4_box_i(n{dst});"
                ));
            }
            singleton(hints.result).then(|| {
                format!(
                    "if(!ib4_unpack(c,{storage},{}u,{verify},&tmp)) MISS; v{dst}=tmp;",
                    hints.result
                )
            })
        };
        let (obj, ic, r, write) = match inst.op {
            Op::GetUpval { dst, idx } => {
                return read(dst, format!("c+(uint32_t)fn+OFF_CL_UPVALS+4u*{idx}"));
            }
            Op::LoadCell { dst, cell } => {
                return read(dst, format!("c+(uint32_t)v{cell}+OFF_UPVAL_VALUE"));
            }
            Op::GetById { obj, ic, dst, .. } => (obj, ic, dst, false),
            Op::PutById { obj, ic, val, .. } => (obj, ic, val, true),
            _ => return None,
        };
        let action = if write {
            let kind = hints.second;
            if !singleton(kind) {
                return None;
            }
            if kind == V::SMI && self.facts.inputs.contains(r) {
                format!("ib4_smi_store(c+place.storage+place.offset,n{r});")
            } else {
                format!("if(!ib4_pack(vm,c,place,v{r},{kind}u,{verify})) MISS;")
            }
        } else {
            let source = shadow.map_or_else(
                || "c+place.storage+place.offset".into(),
                |k| format!("(const uint8_t *)(layout->raw+{k})"),
            );
            read(r, source)?
        };
        if bound {
            return Some(action);
        }
        if hints.first != V::PLAIN
            || !crate::emit::loop_fast::distinct_sites(f)
            || pgo.ic_kind(f.fn_id, ic) != Some(Kind::MonoOwnInline)
        {
            return None;
        }
        let store = u8::from(write);
        // Only existing own slots. This store cannot change the owner's layout.
        Some(format!(
            "{{ Ib4Slot place; if(!ib4_inline(c,v{obj},ics+{ic},{store},&place)) MISS; {action} }}"
        ))
    }
}

impl Builder<'_> {
    pub(super) fn predicted_native(&self, pc: usize) -> u32 {
        let Some(&id) = self.chain.last() else {
            return 0;
        };
        let f = &self.graph.bodies[id as usize];
        let end = pc + f.insts[f.pc_to_idx[&pc]].len - 1;
        if (self.layout.is_some() || self.restart)
            && let Some(hint) = self
                .ctx
                .feedback
                .and_then(|p| p.values.get(&(id, end as u32)))
        {
            hint.native
        } else {
            0
        }
    }
}

impl layout::Layout {
    /// @ref LLP 0037.000.000#3 — a live fixed view can expose immutable
    /// metadata during a run with no callback, detachment or collection.
    pub fn extent(&mut self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        let f = flow.body();
        let inst = &f.insts[i];
        let Op::GetById { obj, dst, atom, ic } = inst.op else {
            return None;
        };
        let hints = ctx.feedback?.values.get(&(f.fn_id, inst.pc as u32))?;
        if hints.first != V::TYPED
            || self.extents.len() >= 24
            || !crate::emit::loop_fast::distinct_sites(f)
        {
            return None;
        }
        let role = self.predict(ctx, flow, i, obj)?;
        let index = self.extents.len();
        self.extents.push((role, f.fn_id, ic, atom));
        let audit = if self.verify {
            format!(
                "if (!ib4_read(vm,v{obj},{atom},ics+{ic},&tmp) || ib4_box_i(x)!=tmp) __builtin_trap();"
            )
        } else {
            String::new()
        };
        Some(format!(
            "{{ int32_t x=layout->extents[{index}]; if(x<0 || v{obj}!=layout[{role}].owner || vm->proto_epoch!=layout->epoch) MISS; {audit} n{dst}=x; v{dst}=ib4_box_i(x); }}"
        ))
    }
}

impl layout::Layout {
    // @ref LLP 0037.000.000#3 — the producer identifies a candidate.
    // The call still compares both the actual function and receiver.
    pub fn fixed_load(
        &mut self,
        flow: &Flow<'_>,
        i: usize,
        site: &CallSite,
        role: usize,
        expected: u32,
    ) -> Option<usize> {
        let f = flow.body();
        let source = flow.producer(i, site.target?)?;
        let Op::GetById { atom, ic, .. } = f.insts[source].op else {
            return None;
        };
        let k = self.methods.iter().rposition(|m| {
            m.hot
                && m.target.is_none()
                && m.role == role
                && ((m.ic == ic && m.function == f.fn_id) || (self.shared && m.atom == atom))
        })?;
        self.fixed.push((k, expected));
        Some(k)
    }
}

impl layout::Layout {
    // @ref LLP 0037.000.000#3 — retain the checked index and obtain
    // the current element directly, with a fresh bounds and hole test.
    pub fn element(&self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        let f = flow.body();
        let inst = &f.insts[i];
        let Op::GetByVal { obj, key, dst } = inst.op else {
            return None;
        };
        let data = ctx.feedback?.values.get(&(f.fn_id, inst.pc as u32))?;
        if data.first != V::ARRAY || data.result != V::OBJECT || !self.facts.inputs.contains(key) {
            return None;
        }
        let audit = if self.verify {
            format!(
                "uint64_t check; if(ibex_aot_compact_get_by_val(vm,c,v{obj},v{key},&check)!=1 || tmp!=check) __builtin_trap();"
            )
        } else {
            String::new()
        };
        let load = if self.level >= Level::Dense {
            "ib4_dense(c,layout->dense,"
        } else {
            "ib4_object_element(c,"
        };
        Some(format!(
            "{{ if(!{load}v{obj},n{key},&tmp)) MISS; {audit} v{dst}=tmp; }}"
        ))
    }
}

impl layout::Layout {
    pub fn store(&self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        if self.level < Level::Stores {
            return None;
        }
        let f = flow.body();
        let inst = &f.insts[i];
        let Op::PutByVal { obj, key, val } = inst.op else {
            return None;
        };
        let site = ctx.feedback?.values.get(&(f.fn_id, inst.pc as u32))?;
        match (site.first, site.second) {
            (V::ARRAY, V::SMI) if self.facts.inputs.contains(key) => Some(format!(
                "if(!ib4_array_put(vm,c,v{obj},n{key},v{val})) MISS;"
            )),
            (V::PLAIN, V::STRING) => Some(format!(
                "if(!ib4_named_put(vm,c,v{obj},v{key},v{val},{})) MISS;",
                u8::from(self.verify)
            )),
            _ => None,
        }
    }
}

// @ref LLP 0037.000.000#3 — stop an untrained loop before an unresolved
// named call unless the emitter can test a matching intrinsic. The name
// only selects a probe. The live function and arguments must pass it.
#[cfg(feature = "linked-regions")]
pub(super) fn loop_native(
    view: &ModuleView<'_>,
    flow: &Flow<'_>,
    index: usize,
    site: &CallSite,
) -> Option<u32> {
    use ibex_vm::builtin_ids::BuiltinId::*;
    let atom = if let Some((atom, _)) = site.lookup {
        atom
    } else if let Some(i) = site.target.and_then(|r| flow.producer(index, r))
        && let Op::GetById { atom, .. } = flow.body().insts[i].op
    {
        atom
    } else {
        // An unnamed function can still be a supported native callback.
        return Some(0);
    };
    let id = match crate::closed_world::name(view, atom.into())? {
        b"getInt8" => DataViewGetInt8,
        b"getUint8" => DataViewGetUint8,
        b"getInt16" => DataViewGetInt16,
        b"getUint16" => DataViewGetUint16,
        b"getInt32" => DataViewGetInt32,
        b"getUint32" => DataViewGetUint32,
        b"getFloat32" => DataViewGetFloat32,
        b"getFloat64" => DataViewGetFloat64,
        b"push" => ArrayPush,
        b"pop" => ArrayPop,
        b"slice" => StringSlice,
        b"indexOf" => StringIndexOf,
        b"startsWith" => StringStartsWith,
        b"charAt" => StringCharAt,
        b"charCodeAt" => StringCharCodeAt,
        b"abs" => MathAbs,
        b"floor" => MathFloor,
        b"ceil" => MathCeil,
        b"round" => MathRound,
        b"trunc" => MathTrunc,
        b"min" => MathMin,
        b"max" => MathMax,
        b"sqrt" => MathSqrt,
        b"pow" => MathPow,
        b"sin" => MathSin,
        b"cos" => MathCos,
        b"log" => MathLog,
        b"exp" => MathExp,
        b"imul" => MathImul,
        b"clz32" => MathClz32,
        _ => return None,
    };
    Some(id as u32)
}
