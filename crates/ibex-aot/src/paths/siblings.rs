//! @ref LLP 0037.000#177 — reach small methods without a training
//! edge. A name proposes an inline body, never a closure or a slot.
use super::*;

impl Builder<'_> {
    pub(super) fn sibling(&self, edge: &Edge) -> Option<u32> {
        let layout = self.layout.as_ref()?;
        if self.chain.len() != 1 || !layout.siblings || edge.hits != 0 || edge.site.args.len() > 2 {
            return None;
        }
        let (atom, _) = edge.site.lookup?;
        let name = self.ctx.view.string_entry(atom.into())?;
        if name.is_two_byte || name.raw.is_empty() {
            return None;
        }
        let mut matches = self.graph.bodies.iter().filter(|f| {
            self.ctx
                .view
                .string_entry(f.meta.name_str)
                .is_some_and(|key| !key.is_two_byte && key.raw == name.raw)
        });
        let f = matches.next()?;
        if matches.next().is_some()
            || self.ctx.hints.compiled_fns.contains(&f.fn_id)
            || f.has_loops
            || f.insts.len() > 20
            || f.insts.len() < 3
            || !crate::emit::loop_fast::distinct_sites(f)
            || self.graph.functions[f.fn_id as usize].calls.len() > 1
            || !f.insts.iter().any(|inst| {
                matches!(inst.op,Op::GetById{atom,..}
                if layout.fields.iter().any(|k|k.atom==atom))
            })
        {
            return None;
        }
        Some(f.fn_id)
    }
}

impl layout::Layout {
    // Either reuse the exact live permission of a bound site or leave
    // the operation to the existing lowering. Stores must independently
    // have a write binding and every mutable alias must see the new word.
    pub(super) fn sibling_field(&self, flow: &Flow<'_>, i: usize) -> Option<String> {
        let (obj, val, atom, write) = match flow.body().insts[i].op {
            Op::GetById { obj, dst, atom, .. } if !self.facts.load => (obj, dst, atom, false),
            Op::PutById { obj, val, atom, .. } => (obj, val, atom, true),
            _ => return None,
        };
        if !self.predicts_this(flow, i, obj) {
            return None;
        }
        let role = self.owner?;
        let slot = self
            .fields
            .iter()
            .position(|f| f.role == role && f.atom == atom && f.write == write)?;
        let key = self.group(slot);
        let narrow = self.integer_key(key);
        let owner = layout::member(role);
        let check = if self.verify {
            format!("if (!ib4_matches(c,v{obj},{owner},place)) __builtin_trap(); ")
        } else {
            String::new()
        };
        let action = if write {
            let sync = self.sync(Some(key), true, true, val);
            format!(
                "int32_t next; if (({owner}->header&(FLAG_FROZEN|FLAG_IMMUTABLE_PROTO|FLAG_NON_EXTENSIBLE)) || !ib4_narrow(v{val},&next)) MISS; ib4_smi_store(c+place.storage+place.offset,next); if({narrow}) layout->numbers[{key}]=next; else {{ {sync} }}"
            )
        } else {
            let audit = if self.verify {
                format!(
                    "if(v{val}!=unpack_sv(c,rd_u32(c+place.storage+place.offset))) __builtin_trap();"
                )
            } else {
                String::new()
            };
            format!(
                "v{val}={narrow}?ib4_box_i(layout->numbers[{key}]):layout->full[{key}]; {audit}"
            )
        };
        Some(format!(
            "{{ Ib4Slot place=layout->slots[{slot}]; if (v{obj}!={owner}->owner || !place.storage) MISS; {check}{action} }}"
        ))
    }
}
