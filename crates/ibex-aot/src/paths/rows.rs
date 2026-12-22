//! @ref LLP 0037.000#140 — group dynamic receivers by the SSA
//! instruction that produced them. Unlike a loop-invariant receiver,
//! a new value can come from that instruction on every iteration.
use super::*;
use crate::pgo_feedback::{IcFeedbackKind, ValueFeedback};
use layout::Layout;

pub(super) struct Field {
    function: u32,
    producer: usize,
    ic: u8,
    first: usize,
    write: bool,
}

impl Layout {
    pub fn declare_rows(&self, out: &mut String) {
        if self.rows.is_empty() {
            return;
        }
        let n = self.rows.len();
        writeln!(out, "    static const Ib4Member members[{n}]={{").unwrap();
        for f in &self.rows {
            writeln!(out, "        {{{}u,{}u,{}u}},", f.function, f.ic, f.first).unwrap();
        }
        writeln!(
            out,
            "    }}; Ib4Group rows[{n}]={{0}}; ib4_rows(vm,data,rows,members,{n});"
        )
        .unwrap();
    }

    pub fn protect_rows(&self, out: &mut String) {
        if self.level < Level::Disjoint {
            return;
        }
        for group in self
            .rows
            .iter()
            .filter(|r| r.write)
            .map(|r| r.first)
            .collect::<BTreeSet<_>>()
        {
            writeln!(out, "    ib4_disjoint(c,data,rows+{group});").unwrap();
        }
    }

    pub fn row(&mut self, ctx: &EmitCtx<'_>, flow: &Flow<'_>, i: usize) -> Option<String> {
        let f = flow.body();
        let inst = &f.insts[i];
        let (obj, ic, write) = match inst.op {
            Op::GetById { obj, ic, .. } => (obj, ic, false),
            Op::PutById { obj, ic, .. } => (obj, ic, true),
            _ => return None,
        };
        let function = f.fn_id;
        let pgo = ctx.feedback?;
        if pgo.ic_kind(function, ic) != Some(IcFeedbackKind::MonoOwnInline)
            || pgo.values.get(&(function, inst.pc as u32))?.first != ValueFeedback::PLAIN
            || !crate::emit::loop_fast::distinct_sites(f)
        {
            return None;
        }
        let op = self.value_op(ctx, flow, i, true, None)?;
        let producer = flow.producer(i, obj)?;
        let slot = if let Some(slot) = self
            .rows
            .iter()
            .position(|m| m.function == function && m.ic == ic)
        {
            slot
        } else {
            let n = self.rows.len();
            if n >= 128 {
                return None;
            }
            let first = self
                .rows
                .iter()
                .position(|m| m.function == function && m.producer == producer)
                .unwrap_or(n);
            self.rows.push(Field {
                function,
                producer,
                ic,
                first,
                write,
            });
            n
        };
        let key = self.rows[slot].first;
        let store = u8::from(write);
        let alias = if write && self.level >= Level::Disjoint {
            if self.verify {
                format!("if(ib4_aliased(layout,v{obj})) __builtin_trap(); ")
            } else {
                String::new()
            }
        } else if write {
            self.guard_write(obj)
        } else {
            String::new()
        };
        let audit = if self.verify {
            format!(
                "Ib4Slot original; if(!ib4_inline(c,v{obj},ics+{ic},{store},&original) || !ib4_same(original,place)) __builtin_trap();"
            )
        } else {
            String::new()
        };
        let full = self.level >= Level::Headers;
        let guard = if full && self.available == Some(key) {
            // Entry bound every offset. The earlier live load checked
            // shape, maximum slot and flags for this same SSA receiver.
            format!(
                "/* reuse row */ Ib4Slot place={{(uint32_t)v{obj},layout->rows[{slot}].offset}};"
            )
        } else {
            let flags = if full { 1 } else { store };
            format!(
                "Ib4Slot place; if(!ib4_row(c,v{obj},layout->rows+{key},layout->rows[{slot}].offset,{flags},&place)) MISS;"
            )
        };
        if full {
            self.proven = Some(key);
        }
        Some(format!("{{ {guard} {alias}{audit} {op} }}"))
    }
}
