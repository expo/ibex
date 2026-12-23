//! @ref LLP 0037.000#134 — derive speculative receiver locations from
//! reaching definitions. Each use still checks the actual receiver.
use super::*;
use crate::pgo_feedback::IcFeedbackKind as Kind;
use layout::Layout;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Source {
    pub base: usize,
    pub atom: u16,
    pub function: u32,
    pub site: u8,
}

impl Layout {
    pub fn predict(
        &mut self,
        ctx: &EmitCtx<'_>,
        flow: &Flow<'_>,
        i: usize,
        reg: u8,
    ) -> Option<usize> {
        if self.predicts_this(flow, i, reg) {
            return self.owner;
        }
        if self.level < Level::Derived {
            return None;
        }
        self.follow(ctx, flow, i, reg, 0)
    }

    fn follow(
        &mut self,
        ctx: &EmitCtx<'_>,
        flow: &Flow<'_>,
        i: usize,
        reg: u8,
        depth: usize,
    ) -> Option<usize> {
        if depth > 3 {
            return None;
        }
        let f = flow.body();
        let source = flow.producer(i, reg)?;
        match f.insts[source].op {
            Op::LoadThis(_) => self.owner,
            Op::GetById { obj, ic, atom, .. }
                if crate::emit::loop_fast::distinct_sites(f)
                    && ctx.feedback.map_or(self.level >= Level::Pinned, |p| {
                        matches!(
                            p.ic_kind(f.fn_id, ic),
                            Some(Kind::MonoOwnInline | Kind::MonoOwnOverflow)
                        )
                    }) =>
            {
                let base = self.follow(ctx, flow, source, obj, depth + 1)?;
                let role = Source {
                    base,
                    atom,
                    function: f.fn_id,
                    site: ic,
                };
                if let Some(id) = self.roles.iter().position(|&r| {
                    r == role || (self.level >= Level::Pinned && r.base == base && r.atom == atom)
                }) {
                    return Some(id + 1);
                }
                if self.roles.len() >= 12 {
                    return None;
                }
                self.roles.push(role);
                Some(self.roles.len())
            }
            _ => None,
        }
    }

    pub fn guard_write(&self, obj: u8) -> String {
        if self.level >= Level::Derived {
            format!("if (ib4_aliased(layout,v{obj})) MISS; ")
        } else {
            format!("if (v{obj}==layout->owner) MISS; ")
        }
    }
}

impl Layout {
    // @ref LLP 0037.000.000#3 — a unique LoadThis is invariant even
    // across backedges. A call through a checked method passes precisely
    // the receiver used for the lookup. A predicted call alone does not.
    pub fn known_receiver(&self, flow: &Flow<'_>, i: usize, obj: u8, role: usize) -> bool {
        self.level >= Level::Owners
            && self.checked_this
            && self.owner == Some(role)
            && flow
                .producer(i, obj)
                .is_some_and(|j| matches!(flow.body().insts[j].op, Op::LoadThis(_)))
    }

    pub fn method_read(&self, flow: &Flow<'_>, i: usize, obj: u8, k: usize, out: &str) -> String {
        let m = &self.methods[k];
        let base = layout::member(m.role);
        let watched = u8::from(self.level >= Level::Derived)
            + u8::from(self.level >= Level::Pinned)
            + u8::from(m.hot);
        if self.level < Level::Owners || !m.hot {
            return format!("if (!ib4_method(vm,{base},v{obj},{k}u,&{out},{watched})) MISS;");
        }
        // The preheader matched the holder and live slot. The primitive
        // operations cannot invoke JS or mutate the prototype chain, and
        // every successful write is disjoint from the protected slot.
        let mut code = String::new();
        if self.demand {
            write!(code, "if (!layout->methods[{k}].closure) MISS; ").unwrap();
        }
        if !self.known_receiver(flow, i, obj, m.role) {
            write!(code, "if (v{obj}!={base}->owner) MISS; ").unwrap();
        }
        write!(code, "{out}=PTAG_OBJECT|layout->methods[{k}].closure;").unwrap();
        if self.verify {
            write!(code,"{{ uint64_t live; if (!ib4_method(vm,{base},v{obj},{k}u,&live,0)||{out}!=live) __builtin_trap(); }}").unwrap();
        }
        code
    }
}
